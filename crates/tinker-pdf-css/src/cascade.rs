//! `css-cascade-5` §6.1's sorting order, **whole**, and §7.2's inheritance as
//! one top-down pass.
//!
//! # The order, and the two shortcuts that are both wrong
//!
//! The tempting summary is *"specificity, then order"*. §6.1 has six criteria
//! and the first of them is where real books diverge from that summary:
//!
//! 1. **Origin and importance**, and the `!important` reversal is the half a
//!    first implementation drops. The order, weakest first, is *normal UA,
//!    normal user, normal author, animation, important author, important user,
//!    important UA, transition*. So an `!important` **author** rule loses to an
//!    `!important` **UA** rule — backwards from the normal case, and it is how
//!    a reading system keeps control of what it must. A build that treated
//!    `!important` as "add ten to the weight" gets every ordinary book right
//!    and this one case wrong.
//! 2. **Context** — shadow trees. Not applicable here, and named so its
//!    absence is a decision rather than an omission.
//! 3. **Element-attached styles.** `style=""` beats every selector at the same
//!    origin and importance, whatever its specificity. Real books use it
//!    constantly.
//! 4. **Layers**, and the second reversal. `@layer` orders declarations
//!    *below* specificity, so a layered rule loses to an unlayered one of lower
//!    specificity — unlayered styles are the implicit last layer. And
//!    `!important` turns the layer order round exactly as it turns the origin
//!    order round: an important declaration in the **first** layer beats one in
//!    the last, and an important unlayered declaration loses to every layer.
//! 5. **Specificity**, `selectors-4` §15's tuple.
//! 6. **Order of appearance**, last wins.
//!
//! Animations and transitions have no source in this engine, so criteria at
//! their ranks are unreachable; the ranks are still spelled out in [`rank`] so
//! that adding one later is a new arm rather than a renumbering.
//!
//! # Inheritance is one pass, and the alternative is quadratic
//!
//! §7.2 propagates the parent's **computed** value, so the cascade runs
//! top-down once: the caller hands elements in document order, every parent
//! precedes its children, and a child starts from a copy of its parent's
//! computed style with the non-inherited properties reset.
//!
//! The alternative — resolving an inherited property on demand by walking up
//! until somebody specifies it — gives the **same answer** and is quadratic in
//! tree depth, and giving the same answer is exactly why it is worth deciding
//! here rather than discovering later. `resolve_lazily` is that
//! implementation, written so `a_lazy_resolution_and_the_single_pass_agree` can
//! compare the two; it is not the shipped route and its doc comment says so.

use std::collections::HashMap;
use std::sync::Arc;

use crate::longhand::Longhand;
use crate::parser::{Declared, LayerPart, Report, StyleRule, Stylesheet};
use crate::property::*;
use crate::selector::{self, Index, PseudoElement, Specificity};
use crate::{Budget, Element, Limits, Refusal};

/// Where a declaration came from, `css-cascade-5` §6.2.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Origin {
    /// This engine's own stylesheet.
    UserAgent,
    /// A user's, which nothing in this engine supplies yet and which is here
    /// because the ordering is meaningless without it.
    User,
    /// The book's.
    Author,
}

/// §6.1's first criterion as a number, higher winning.
///
/// The gaps are deliberate and are documented rather than closed up:
/// **4** is animation and **8** is transition, neither of which has a source in
/// this engine. Numbering around them means the day one arrives it is a new
/// arm rather than a renumbering of everything below it — and a renumbering is
/// exactly the edit that would quietly move `!important` back the right way up.
pub fn rank(origin: Origin, important: bool) -> u8 {
    match (origin, important) {
        // 8: transition — absent.
        (Origin::UserAgent, true) => 7,
        (Origin::User, true) => 6,
        (Origin::Author, true) => 5,
        // 4: animation — absent.
        (Origin::Author, false) => 3,
        (Origin::User, false) => 2,
        (Origin::UserAgent, false) => 1,
    }
}

/// The whole sort key of one declaration, in §6.1's order.
///
/// `Ord` is derived and the field order **is** the specification's order, which
/// is why the fields are in this order and not in a tidier one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct CascadeKey {
    /// §6.1 criterion 1.
    rank: u8,
    /// §6.1 criterion 3: an element-attached declaration beats a selector-
    /// matched one at the same origin and importance.
    attached: bool,
    /// §6.1 criterion 4, already turned the right way round for `!important`
    /// by [`Layers::key`] — higher wins, like every field here.
    ///
    /// It sits **between** `attached` and `specificity` and not next to
    /// `specificity` because that is where the specification puts it: a layered
    /// `#id` rule loses to an unlayered `p` rule, and an implementation that
    /// sorted the two the other way round would be right about every book that
    /// uses one layer and wrong about every book that uses two.
    layer: u32,
    /// §6.1 criterion 5.
    specificity: Specificity,
    /// §6.1 criterion 6: later in the document order of the sheets wins.
    order: usize,
}

/// An element's content language: the BCP 47 tag the nearest `xml:lang` or
/// `lang` declares (`selectors-4` §6.5.1), exactly as the document wrote it.
///
/// **One shared, immutable tag behind one pointer.** The tag is allocated
/// once, for the element that declares it, and every element that inherits it
/// holds the same allocation, so a copy is a reference count and
/// `Option<Language>` is eight bytes in every computed style and in every
/// `tinker_pdf_layout::style::Consumed` (`docs/design/hyphenation.md`).
///
/// It is kept as written: RFC 5646 §2.1.1 makes a tag case-insensitive, so a
/// consumer that matches one compares it ASCII-case-insensitively — the
/// hyphenation tables' lookup does — rather than this type folding it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Language(Arc<String>);

impl Language {
    /// The language a declaration of `tag` gives, or `None` for the empty
    /// tag: `lang=""` says the language is **not known**, which is no
    /// language rather than one called the empty string.
    #[must_use]
    pub fn new(tag: &str) -> Option<Language> {
        (!tag.is_empty()).then(|| Language(Arc::new(tag.to_owned())))
    }

    /// The tag, as the document wrote it.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Every property this build computes, resolved.
///
/// A struct of typed fields rather than a map, so that a consumer reads
/// `style.float` and gets a [`Float`] — there is no string anywhere in it, and
/// no way for a layout engine to ask for a property that does not exist.
#[derive(Clone, Debug, PartialEq)]
pub struct ComputedStyle {
    /// `color`
    pub color: Color,
    /// `font-family`
    pub font_family: Vec<FontFamily>,
    /// `font-size`, in CSS pixels.
    pub font_size: f64,
    /// `font-style`
    pub font_style: FontStyle,
    /// `font-variant`
    pub font_variant: FontVariant,
    /// `font-weight`, 1 to 1000.
    pub font_weight: u16,
    /// `line-height`
    pub line_height: LineHeight,
    /// `letter-spacing`
    pub letter_spacing: Spacing,
    /// `word-spacing`
    pub word_spacing: Spacing,
    /// `text-align`
    pub text_align: TextAlign,
    /// `text-indent`
    pub text_indent: LengthPercentage,
    /// `white-space`
    pub white_space: WhiteSpace,
    /// `list-style-type`
    pub list_style_type: ListStyleType,
    /// `list-style-position`
    pub list_style_position: ListStylePosition,
    /// `counter-reset`, `css-lists-3` §4.2. Read by [`crate::counter`], which
    /// walks the counter tree after the cascade; nothing downstream lays it
    /// out.
    pub counter_reset: Vec<CounterChange>,
    /// `counter-increment`, §4.3.
    pub counter_increment: Vec<CounterChange>,
    /// `counter-set`, §4.4.
    pub counter_set: Vec<CounterChange>,
    /// `quotes`, `css-content-3` §3.2. Read by [`crate::counter`], which
    /// resolves the quote keywords where it resolves `counter()`.
    pub quotes: Quotes,
    /// `opacity`, `css-color-4` §15.1, clamped to `[0, 1]`.
    pub opacity: f64,
    /// `transform`, `css-transforms-1` §5: the list, leftmost outermost; empty
    /// for `none`.
    pub transform: Vec<Transform>,
    /// `transform-origin`, §6.
    pub transform_origin: TransformOrigin,
    /// `border-*-*-radius`, `css-backgrounds-3` §5.1, in [`Corner::ALL`]'s
    /// order.
    pub border_radius: [Radius; 4],
    /// `outline-width`, `css-ui-4` §5.2, in CSS pixels.
    pub outline_width: f64,
    /// `outline-style`, §5.3.
    pub outline_style: OutlineStyle,
    /// `outline-color`, §5.4; `None` is `currentColor`, which is `color`.
    pub outline_color: Option<Color>,
    /// `outline-offset`, §5.5, in CSS pixels.
    pub outline_offset: f64,
    /// `overflow-x`, `css-overflow-3` §3.1, **computed**: §3.1's rule that
    /// `visible` and `clip` become `auto` and `hidden` beside a scrolling
    /// axis has been applied (see [`computed_overflow`]).
    pub overflow_x: Overflow,
    /// `overflow-y`, likewise.
    pub overflow_y: Overflow,
    /// `visibility`
    pub visibility: Visibility,
    /// `text-decoration`
    pub text_decoration: TextDecoration,
    /// `text-shadow`, `css-text-decor-3` §4, first on top.
    pub text_shadow: Vec<Shadow>,
    /// `box-shadow`, `css-backgrounds-3` §7.1, first on top.
    pub box_shadow: Vec<Shadow>,
    /// `text-transform`, `css-text-3` §2.1.
    pub text_transform: TextTransform,
    /// `text-justify`, `css-text-3` §6.4.
    pub text_justify: TextJustify,
    /// `color-scheme`, `css-color-adjust-1` §2.1: what a printed page reads
    /// of it, which is whether the scheme is the light one (see
    /// [`ColorScheme`]).
    pub color_scheme: ColorScheme,
    /// `font-kerning`, `css-fonts-4` §6.4.
    pub font_kerning: FontKerning,
    /// `math-style`, MathML Core 4.3.
    pub math_style: MathStyle,
    /// `math-shift`, 4.4.
    pub math_shift: MathShift,
    /// `math-depth`, 4.5, computed: how deep in scripts the element is.
    pub math_depth: i32,
    /// What `font-size: math` scales a step of depth by, 4.5. **Not a
    /// property**: it is a fact of the face the document's mathematics is set
    /// in, which no declaration states and this crate cannot read, so a caller
    /// that knows the face says it in the initial style and every element
    /// inherits it.
    pub math_scale: MathScale,
    /// `font-feature-settings`, §6.12, in the order written; empty for
    /// `normal`.
    pub font_feature_settings: Vec<FeatureSetting>,
    /// `font-variation-settings`, §8.2: each axis once, at its last value;
    /// empty for `normal`.
    pub font_variation_settings: Vec<VariationSetting>,
    /// `font-optical-sizing`, §8.1.
    pub font_optical_sizing: FontOpticalSizing,
    /// `direction`, `css-writing-modes-3` §2.1.
    pub direction: Direction,
    /// `unicode-bidi`, §2.2.
    pub unicode_bidi: UnicodeBidi,
    /// `hyphens`, `css-text-3` §5.3.
    pub hyphens: Hyphens,
    /// `image-orientation`, `css-images-3` §5.1.
    pub image_orientation: ImageOrientation,
    /// The element's **content language** (`selectors-4` §6.5.1): the tag
    /// the nearest element that declares one declares, or `None` where none
    /// up to the root does or the nearest declares the empty string.
    ///
    /// Not a property: no declaration sets it, and `inherit`, `initial`,
    /// `unset` and `all` leave it alone. The cascade assigns it from the
    /// element tree after the memo has given an element its style, since two
    /// elements the memo gives one style may speak two languages, and
    /// [`ComputedStyle::inherit_from`] copies it, so an anonymous box speaks
    /// its parent's. `hyphens: auto` keys its dictionary on it.
    pub language: Option<Language>,
    /// `display`
    pub display: Display,
    /// `float`
    pub float: Float,
    /// `clear`
    pub clear: Clear,
    /// `box-sizing`
    pub box_sizing: BoxSizing,
    /// `width`
    pub width: Size,
    /// `height`
    pub height: Size,
    /// `margin-*`
    pub margin: Sides<MarginValue>,
    /// `padding-*`
    pub padding: Sides<LengthPercentage>,
    /// `border-*-width`, in CSS pixels.
    pub border_width: Sides<f64>,
    /// `border-*-style`
    pub border_style: Sides<BorderStyle>,
    /// `border-*-color`
    pub border_color: Sides<Color>,
    /// `background-color`
    pub background_color: Color,
    /// `background-image`, `css-backgrounds-3` §2.2: the one layer this build
    /// draws — a URL unresolved (see [`ImageRef`]), or a gradient with `em`
    /// resolved.
    pub background_image: Option<Image>,
    /// `background-repeat`, §2.3.
    pub background_repeat: BackgroundRepeat,
    /// `background-position`, §2.6, `em` resolved.
    pub background_position: BackgroundPosition,
    /// `background-size`, §2.4, `em` resolved.
    pub background_size: BackgroundSize,
    /// `page-break-before`
    pub page_break_before: PageBreak,
    /// `page-break-after`
    pub page_break_after: PageBreak,
    /// `page-break-inside`
    pub page_break_inside: PageBreakInside,
    /// `orphans`
    pub orphans: u16,
    /// `widows`
    pub widows: u16,
    /// `overflow-wrap`
    pub overflow_wrap: OverflowWrap,
    /// `line-break`
    pub line_break: LineBreakStrictness,
    /// `word-break`
    pub word_break: WordBreak,
    /// `border-collapse`
    pub border_collapse: BorderCollapse,
    /// `border-spacing`, resolved to two lengths in CSS pixels.
    pub border_spacing: BorderSpacing,
    /// `table-layout`
    pub table_layout: TableLayout,
    /// `flex-direction`, `css-flexbox-1` §5.1.
    pub flex_direction: FlexDirection,
    /// `flex-wrap`, §5.2.
    pub flex_wrap: FlexWrap,
    /// `flex-grow`, §7.1.
    pub flex_grow: f64,
    /// `flex-shrink`, §7.1.
    pub flex_shrink: f64,
    /// `flex-basis`, §7.2.3, as a computed size.
    pub flex_basis: Size,
    /// `justify-content`, §8.2.
    pub justify_content: JustifyContent,
    /// `align-items`, §8.3.
    pub align_items: AlignItems,
    /// `align-self`, §8.3, **unresolved**: `auto` is still `auto` here,
    /// because resolving it needs the parent's `align-items` and this struct
    /// does not know its parent.
    pub align_self: AlignSelf,
    /// `align-content`, §8.4.
    pub align_content: AlignContent,
    /// `order`, §5.4.
    pub order: i32,
    /// `min-width`, CSS 2.2 §10.4.
    pub min_width: MinSize,
    /// `max-width`, §10.4.
    pub max_width: MaxSize,
    /// `min-height`, §10.7.
    pub min_height: MinSize,
    /// `max-height`, §10.7.
    pub max_height: MaxSize,
    /// `vertical-align`, §10.8.1 and §17.5.4. A percentage is still a
    /// percentage: it is a percentage of the element's **own** used
    /// `line-height`, which is not a number until `line-height: normal` has met
    /// a face.
    pub vertical_align: VerticalAlign,
    /// `position`, §9.3.1.
    pub position: Position,
    /// `top`, `right`, `bottom` and `left`, §9.3.2.
    pub inset: Sides<Inset>,
    /// `z-index`, §9.9.1.
    pub z_index: ZIndex,
    /// `column-count`, `css-multicol-1` §3.2.
    pub column_count: ColumnCount,
    /// `column-width`, §3.1, in CSS pixels.
    pub column_width: ColumnWidth,
    /// `column-gap`, `css-align-3` §8.1.
    pub column_gap: Gap,
    /// `row-gap`, §8.1.
    pub row_gap: Gap,
    /// `column-rule-width`, `css-multicol-1` §5.1, in CSS pixels.
    pub column_rule_width: f64,
    /// `column-rule-style`, §5.2.
    pub column_rule_style: BorderStyle,
    /// `column-rule-color`, §5.3.
    pub column_rule_color: Color,
    /// `column-span`, §6.
    pub column_span: ColumnSpan,
    /// `column-fill`, §4.
    pub column_fill: ColumnFill,
    // <<< the layout proof injects a field directly above this line >>>
}

/// The initial font size, `css-fonts-4`'s `medium`.
pub const INITIAL_FONT_SIZE: f64 = 16.0;

impl ComputedStyle {
    /// Every property at its initial value, which is what the root inherits
    /// from.
    pub fn initial() -> Self {
        Self {
            color: Color::BLACK,
            font_family: vec![FontFamily::Serif],
            font_size: INITIAL_FONT_SIZE,
            font_style: FontStyle::Normal,
            font_variant: FontVariant::Normal,
            font_weight: 400,
            line_height: LineHeight::Normal,
            letter_spacing: Spacing::Normal,
            word_spacing: Spacing::Normal,
            text_align: TextAlign::Start,
            text_indent: LengthPercentage::ZERO,
            white_space: WhiteSpace::Normal,
            list_style_type: ListStyleType::Disc,
            list_style_position: ListStylePosition::Outside,
            counter_reset: Vec::new(),
            counter_increment: Vec::new(),
            counter_set: Vec::new(),
            quotes: Quotes::Auto,
            opacity: 1.0,
            transform: Vec::new(),
            transform_origin: TransformOrigin::INITIAL,
            border_radius: [Radius::ZERO; 4],
            // §5.2's `medium`, which is `border-width`'s three pixels.
            outline_width: 3.0,
            outline_style: OutlineStyle::Border(BorderStyle::None),
            outline_color: None,
            outline_offset: 0.0,
            overflow_x: Overflow::Visible,
            overflow_y: Overflow::Visible,
            visibility: Visibility::Visible,
            text_decoration: TextDecoration::None,
            text_shadow: Vec::new(),
            box_shadow: Vec::new(),
            text_transform: TextTransform::None,
            text_justify: TextJustify::Auto,
            color_scheme: ColorScheme::Normal,
            font_kerning: FontKerning::Auto,
            math_style: MathStyle::Normal,
            math_shift: MathShift::Normal,
            math_depth: 0,
            math_scale: MathScale::FALLBACK,
            font_feature_settings: Vec::new(),
            font_variation_settings: Vec::new(),
            font_optical_sizing: FontOpticalSizing::Auto,
            direction: Direction::Ltr,
            unicode_bidi: UnicodeBidi::Normal,
            hyphens: Hyphens::Manual,
            image_orientation: ImageOrientation::FromImage,
            language: None,
            display: Display::Inline,
            float: Float::None,
            clear: Clear::None,
            box_sizing: BoxSizing::ContentBox,
            width: Size::Auto,
            height: Size::Auto,
            margin: Sides::all(MarginValue::Length(LengthPercentage::ZERO)),
            padding: Sides::all(LengthPercentage::ZERO),
            border_width: Sides::all(0.0),
            border_style: Sides::all(BorderStyle::None),
            border_color: Sides::all(Color::BLACK),
            background_color: Color::TRANSPARENT,
            background_image: None,
            background_repeat: BackgroundRepeat::REPEAT,
            background_position: BackgroundPosition::INITIAL,
            background_size: BackgroundSize::AUTO,
            page_break_before: PageBreak::Auto,
            page_break_after: PageBreak::Auto,
            page_break_inside: PageBreakInside::Auto,
            // CSS 2.2 §13.3.2's own initial value for both, and the pair is
            // what makes them interact: a fragment must leave at least
            // `orphans` lines behind and carry at least `widows` lines
            // forward, so a two-line paragraph cannot be broken at all.
            orphans: 2,
            widows: 2,
            overflow_wrap: OverflowWrap::Normal,
            line_break: LineBreakStrictness::Auto,
            word_break: WordBreak::Normal,
            border_collapse: BorderCollapse::Separate,
            border_spacing: BorderSpacing::ZERO,
            table_layout: TableLayout::Auto,
            flex_direction: FlexDirection::Row,
            flex_wrap: FlexWrap::NoWrap,
            // §7.1's own initial values, and the pair is what makes the
            // default behaviour "do not grow, do shrink": an item with no
            // `flex` declaration on it keeps its content size when there is
            // room and gives some back when there is not.
            flex_grow: 0.0,
            flex_shrink: 1.0,
            flex_basis: Size::Auto,
            justify_content: JustifyContent::FlexStart,
            align_items: AlignItems::Stretch,
            align_self: AlignSelf::Auto,
            align_content: AlignContent::Stretch,
            order: 0,
            // CSS 2.2 §10.4 gives `min-width` the initial value `0` and
            // `css-sizing-3` §5.1 replaced it with `auto`, which is the value
            // taken here: the two agree everywhere but on a flex item, where
            // `auto` is §4.5's automatic minimum and `0` is not. Taking the
            // older number would let every flex item in every book shrink below
            // its own longest word.
            min_width: MinSize::Auto,
            max_width: MaxSize::None,
            min_height: MinSize::Auto,
            max_height: MaxSize::None,
            vertical_align: VerticalAlign::Baseline,
            position: Position::Static,
            inset: Sides::all(Inset::Auto),
            z_index: ZIndex::Auto,
            column_count: ColumnCount::Auto,
            column_width: ColumnWidth::Auto,
            column_gap: Gap::Normal,
            row_gap: Gap::Normal,
            // §5.1's initial value is `medium`, which is `border-width`'s
            // `medium` and therefore the same three pixels — §5.1 defines the
            // property *"as for `border-width`"* and a second number here would
            // be a second answer to one question.
            column_rule_width: 3.0,
            column_rule_style: BorderStyle::None,
            column_rule_color: Color::BLACK,
            column_span: ColumnSpan::None,
            column_fill: ColumnFill::Balance,
            // <<< the layout proof's initial value goes here >>>
        }
    }

    /// §7.2: the inherited properties come from the parent's **computed**
    /// value, the rest go back to their initial one.
    ///
    /// Written as "start from initial, then copy the inherited fields across"
    /// rather than "start from the parent, then reset the rest", because the
    /// second shape leaks a new non-inherited property the day it is added and
    /// the first cannot.
    pub fn inherit_from(parent: &ComputedStyle) -> Self {
        let mut style = ComputedStyle::initial();
        style.color = parent.color;
        style.font_family = parent.font_family.clone();
        style.font_size = parent.font_size;
        style.font_style = parent.font_style;
        style.font_variant = parent.font_variant;
        style.font_weight = parent.font_weight;
        style.line_height = parent.line_height;
        style.letter_spacing = parent.letter_spacing;
        style.word_spacing = parent.word_spacing;
        style.text_align = parent.text_align;
        style.text_indent = parent.text_indent;
        style.white_space = parent.white_space;
        style.text_transform = parent.text_transform;
        style.text_justify = parent.text_justify;
        style.color_scheme = parent.color_scheme;
        style.font_kerning = parent.font_kerning;
        style.math_style = parent.math_style;
        style.math_shift = parent.math_shift;
        style.math_depth = parent.math_depth;
        style.math_scale = parent.math_scale;
        style.font_feature_settings = parent.font_feature_settings.clone();
        style.font_variation_settings = parent.font_variation_settings.clone();
        style.font_optical_sizing = parent.font_optical_sizing;
        style.direction = parent.direction;
        style.hyphens = parent.hyphens;
        style.image_orientation = parent.image_orientation;
        // Not a property, and copied all the same: a box with no element of
        // its own — a text node's inline box, a table's wrapper — speaks the
        // language of the element it was made for (`selectors-4` §6.5.1).
        style.language = parent.language.clone();
        style.list_style_type = parent.list_style_type;
        style.list_style_position = parent.list_style_position;
        style.quotes = parent.quotes.clone();
        style.visibility = parent.visibility;
        style.orphans = parent.orphans;
        style.widows = parent.widows;
        style.overflow_wrap = parent.overflow_wrap;
        style.line_break = parent.line_break;
        style.word_break = parent.word_break;
        style.border_collapse = parent.border_collapse;
        style.border_spacing = parent.border_spacing;
        style.text_shadow = parent.text_shadow.clone();
        style
    }
}

/// Writes one property into a computed style.
///
/// **The consumer decision 5 is about.** The `match` below is exhaustive with
/// no `_` arm, so a variant added to [`Property`] without an arm here is
/// `error[E0004]` — a property that is parsed and then ignored **does not
/// compile**. `tests/unimplemented_property_does_not_build.rs` injects that
/// defect and asserts the build fails.
///
/// `root_font_size` is the root element's computed `font-size`, for `rem`.
/// `style.font_size` is the element's own by the time anything relative to it
/// is applied, which is why [`cascade`] applies the `font-size` winner in a
/// pass of its own before this is called for anything else.
pub fn apply(property: &Property, style: &mut ComputedStyle, root_font_size: f64) {
    let font_size = style.font_size;
    match property {
        Property::Color(value) => style.color = *value,
        Property::FontFamily(value) => style.font_family = value.clone(),
        Property::FontSize(value) => {
            style.font_size = match value {
                SpecifiedFontSize::Absolute(px) => *px,
                // Relative to the parent's, which is what `style.font_size`
                // still holds: `inherit_from` has run and nothing has
                // overwritten it.
                SpecifiedFontSize::Relative(factor) => font_size * factor,
                SpecifiedFontSize::Root(factor) => root_font_size * factor,
                // CSS 2.1 §15.7's relative keywords, at the 1.2 ratio the
                // specification's own note gives.
                SpecifiedFontSize::Larger => font_size * 1.2,
                SpecifiedFontSize::Smaller => font_size / 1.2,
                // MathML Core 4.5 scales it by the two depths, and the
                // parent's is not in reach here: [`apply_winner`] writes it.
                SpecifiedFontSize::Math => font_size,
            }
        }
        Property::FontStyle(value) => style.font_style = *value,
        Property::FontVariant(value) => style.font_variant = *value,
        Property::FontWeight(value) => {
            style.font_weight = match value {
                SpecifiedWeight::Absolute(weight) => *weight,
                // `css-fonts-4` §2.2's table, which is not "add 100": from 400
                // `bolder` is 700, and from 700 it is 900.
                SpecifiedWeight::Bolder => match style.font_weight {
                    w if w < 350 => 400,
                    w if w < 550 => 700,
                    w if w < 900 => 900,
                    w => w,
                },
                SpecifiedWeight::Lighter => match style.font_weight {
                    w if w < 550 => 100,
                    w if w < 750 => 400,
                    w if w < 900 => 700,
                    _ => 700,
                },
            }
        }
        Property::LineHeight(value) => style.line_height = *value,
        Property::LetterSpacing(value) => {
            style.letter_spacing = spacing(value, font_size, root_font_size)
        }
        Property::WordSpacing(value) => {
            style.word_spacing = spacing(value, font_size, root_font_size)
        }
        Property::TextAlign(value) => style.text_align = *value,
        Property::TextIndent(value) => style.text_indent = value.compute(font_size, root_font_size),
        Property::TextDecoration(value) => style.text_decoration = *value,
        Property::TextShadow(list) => {
            style.text_shadow = computed_shadows(list, font_size, root_font_size);
        }
        Property::BoxShadow(list) => {
            style.box_shadow = computed_shadows(list, font_size, root_font_size);
        }
        Property::TextTransform(value) => style.text_transform = *value,
        Property::TextJustify(value) => style.text_justify = *value,
        Property::ColorScheme(value) => style.color_scheme = *value,
        Property::FontKerning(value) => style.font_kerning = *value,
        Property::MathStyle(value) => style.math_style = *value,
        Property::MathShift(value) => style.math_shift = *value,
        // Against what the element inherits, which is what both fields hold
        // until this has run: [`apply_winners`] runs it before the rest.
        Property::MathDepth(value) => {
            style.math_depth = value.compute(style.math_depth, style.math_style);
        }
        Property::FontFeatureSettings(value) => style.font_feature_settings = value.clone(),
        Property::FontVariationSettings(value) => style.font_variation_settings = value.clone(),
        Property::FontOpticalSizing(value) => style.font_optical_sizing = *value,
        Property::Direction(value) => style.direction = *value,
        Property::UnicodeBidi(value) => style.unicode_bidi = *value,
        Property::Hyphens(value) => style.hyphens = *value,
        Property::ImageOrientation(value) => style.image_orientation = *value,
        Property::WhiteSpace(value) => style.white_space = *value,
        Property::ListStyleType(value) => style.list_style_type = *value,
        Property::ListStylePosition(value) => style.list_style_position = *value,
        Property::CounterReset(value) => style.counter_reset = value.clone(),
        Property::CounterIncrement(value) => style.counter_increment = value.clone(),
        Property::CounterSet(value) => style.counter_set = value.clone(),
        Property::Quotes(value) => style.quotes = value.clone(),
        // §15.1: *"any values outside the range 0.0 to 1.0 are clamped"*, at
        // computed-value time — so `opacity: 2` is valid CSS and is one.
        Property::Opacity(value) => style.opacity = value.clamp(0.0, 1.0),
        Property::Transform(list) => {
            style.transform = list
                .iter()
                .map(|function| match *function {
                    SpecifiedTransform::Matrix(m) => Transform::Matrix(m),
                    SpecifiedTransform::Translate(x, y) => Transform::Translate(
                        x.compute(font_size, root_font_size),
                        y.compute(font_size, root_font_size),
                    ),
                    SpecifiedTransform::Scale(x, y) => Transform::Scale(x, y),
                    SpecifiedTransform::Rotate(degrees) => Transform::Rotate(degrees),
                    SpecifiedTransform::Skew(x, y) => Transform::Skew(x, y),
                })
                .collect();
        }
        Property::TransformOrigin(origin) => {
            style.transform_origin = TransformOrigin {
                x: origin.x.compute(font_size, root_font_size),
                y: origin.y.compute(font_size, root_font_size),
            };
        }
        Property::BorderRadius(corner, value) => {
            style.border_radius[corner.index()] = Radius {
                horizontal: value.horizontal.compute(font_size, root_font_size),
                vertical: value.vertical.compute(font_size, root_font_size),
            };
        }
        Property::OutlineWidth(value) => {
            style.outline_width = px(*value, font_size, root_font_size).max(0.0);
        }
        Property::OutlineStyle(value) => style.outline_style = *value,
        Property::OutlineColor(value) => style.outline_color = *value,
        Property::OutlineOffset(value) => {
            style.outline_offset = px(*value, font_size, root_font_size);
        }
        Property::OverflowX(value) => style.overflow_x = *value,
        Property::OverflowY(value) => style.overflow_y = *value,
        Property::Visibility(value) => style.visibility = *value,
        Property::Display(value) => style.display = *value,
        Property::Float(value) => style.float = *value,
        Property::Clear(value) => style.clear = *value,
        Property::BoxSizing(value) => style.box_sizing = *value,
        Property::Width(value) => {
            style.width = match value {
                SpecifiedSize::Auto => Size::Auto,
                SpecifiedSize::Length(len) => Size::Length(len.compute(font_size, root_font_size)),
            }
        }
        Property::Height(value) => {
            style.height = match value {
                SpecifiedSize::Auto => Size::Auto,
                SpecifiedSize::Length(len) => Size::Length(len.compute(font_size, root_font_size)),
            }
        }
        Property::Margin(side, value) => {
            let computed = match value {
                SpecifiedMargin::Auto => MarginValue::Auto,
                SpecifiedMargin::Length(len) => {
                    MarginValue::Length(len.compute(font_size, root_font_size))
                }
            };
            style.margin.set(*side, computed);
        }
        Property::Padding(side, value) => {
            style
                .padding
                .set(*side, value.compute(font_size, root_font_size));
        }
        Property::BorderWidth(side, value) => {
            // A percentage is not a valid border width and the parser refuses
            // one, so anything arriving here resolves to pixels.
            let px = match value.compute(font_size, root_font_size) {
                LengthPercentage::Px(px) => px,
                LengthPercentage::Percent(_) => 0.0,
            };
            style.border_width.set(*side, px);
        }
        Property::BorderStyle(side, value) => style.border_style.set(*side, *value),
        Property::BorderColor(side, value) => style.border_color.set(*side, *value),
        Property::BackgroundColor(value) => style.background_color = *value,
        Property::BackgroundImage(value) => {
            style.background_image = value
                .as_ref()
                .map(|image| image.compute(font_size, root_font_size));
        }
        Property::BackgroundRepeat(value) => style.background_repeat = *value,
        Property::BackgroundPosition(value) => {
            let axis = |offset: PositionOffset| ComputedOffset {
                from_end: offset.from_end,
                offset: offset.offset.compute(font_size, root_font_size),
            };
            style.background_position = BackgroundPosition {
                x: axis(value.x),
                y: axis(value.y),
            };
        }
        Property::BackgroundSize(value) => {
            let length = |len: Option<Len>| len.map(|len| len.compute(font_size, root_font_size));
            style.background_size = match value {
                SpecifiedBackgroundSize::Cover => BackgroundSize::Cover,
                SpecifiedBackgroundSize::Contain => BackgroundSize::Contain,
                SpecifiedBackgroundSize::Explicit(width, height) => {
                    BackgroundSize::Explicit(length(*width), length(*height))
                }
            };
        }
        Property::PageBreakBefore(value) => style.page_break_before = *value,
        Property::PageBreakAfter(value) => style.page_break_after = *value,
        Property::PageBreakInside(value) => style.page_break_inside = *value,
        Property::Orphans(value) => style.orphans = *value,
        Property::Widows(value) => style.widows = *value,
        Property::OverflowWrap(value) => style.overflow_wrap = *value,
        Property::LineBreak(value) => style.line_break = *value,
        Property::WordBreak(value) => style.word_break = *value,
        Property::BorderCollapse(value) => style.border_collapse = *value,
        // A negative `border-spacing` is not a length CSS 2.2 §17.6.1 permits
        // -- its grammar is `<length> <length>?` with a *"Value: non-negative"*
        // note -- and clamping here rather than at the parser is the same
        // choice `padding` already makes two properties up: the parser reports
        // what the author wrote and the computed value is the used one.
        Property::BorderSpacing(horizontal, vertical) => {
            style.border_spacing = BorderSpacing {
                horizontal: px(*horizontal, font_size, root_font_size).max(0.0),
                vertical: px(*vertical, font_size, root_font_size).max(0.0),
            };
        }
        Property::TableLayout(value) => style.table_layout = *value,
        Property::FlexDirection(value) => style.flex_direction = *value,
        Property::FlexWrap(value) => style.flex_wrap = *value,
        // The parser already refuses a negative factor as malformed, so this
        // clamp is unreachable from CSS and is here for the reason
        // `border-spacing`'s is: a computed style is not the place to discover
        // that a grammar changed.
        Property::FlexGrow(value) => style.flex_grow = value.max(0.0),
        Property::FlexShrink(value) => style.flex_shrink = value.max(0.0),
        // §7.2.3: *"a negative value is invalid"*, and a percentage stays a
        // percentage — it is resolved against the containing block's **main
        // size**, which the cascade does not know and layout does.
        Property::FlexBasis(value) => {
            style.flex_basis = match value {
                SpecifiedSize::Auto => Size::Auto,
                SpecifiedSize::Length(len) => match len.compute(font_size, root_font_size) {
                    LengthPercentage::Px(px) => Size::Length(LengthPercentage::Px(px.max(0.0))),
                    LengthPercentage::Percent(percent) => {
                        Size::Length(LengthPercentage::Percent(percent.max(0.0)))
                    }
                },
            }
        }
        Property::JustifyContent(value) => style.justify_content = *value,
        Property::AlignItems(value) => style.align_items = *value,
        Property::AlignSelf(value) => style.align_self = *value,
        Property::AlignContent(value) => style.align_content = *value,
        // CSS 2.2 §10.4 and §10.7. The parser already refuses a negative one,
        // so the clamp is `border-spacing`'s: a computed style is not the place
        // to discover that a grammar changed.
        Property::MinWidth(value) => {
            style.min_width = min_size(value, font_size, root_font_size);
        }
        Property::MinHeight(value) => {
            style.min_height = min_size(value, font_size, root_font_size);
        }
        Property::MaxWidth(value) => {
            style.max_width = max_size(value, font_size, root_font_size);
        }
        Property::MaxHeight(value) => {
            style.max_height = max_size(value, font_size, root_font_size);
        }
        // §10.8.1: *"percentages refer to the `line-height` of the element
        // itself"*, which is the one length in this function that cannot be
        // resolved here — `line-height: normal` is a face's answer and this
        // crate has no face. So a percentage survives computation, and
        // `tinker_pdf_layout::style::consume` resolves it where the used
        // `line-height` already is.
        Property::VerticalAlign(value) => {
            style.vertical_align = match value {
                SpecifiedVerticalAlign::Baseline => VerticalAlign::Baseline,
                SpecifiedVerticalAlign::Sub => VerticalAlign::Sub,
                SpecifiedVerticalAlign::Super => VerticalAlign::Super,
                SpecifiedVerticalAlign::Top => VerticalAlign::Top,
                SpecifiedVerticalAlign::Middle => VerticalAlign::Middle,
                SpecifiedVerticalAlign::Bottom => VerticalAlign::Bottom,
                SpecifiedVerticalAlign::TextTop => VerticalAlign::TextTop,
                SpecifiedVerticalAlign::TextBottom => VerticalAlign::TextBottom,
                SpecifiedVerticalAlign::Length(len) => {
                    VerticalAlign::Length(len.compute(font_size, root_font_size))
                }
            }
        }
        Property::Position(value) => style.position = *value,
        Property::Inset(side, value) => {
            let computed = match value {
                SpecifiedInset::Auto => Inset::Auto,
                SpecifiedInset::Length(len) => {
                    Inset::Length(len.compute(font_size, root_font_size))
                }
            };
            style.inset.set(*side, computed);
        }
        Property::ZIndex(value) => style.z_index = *value,
        Property::ColumnCount(value) => style.column_count = *value,
        // §3.1's grammar has no percentage in it, so the `Percent` arm is
        // unreachable from the parser and resolves to `auto` rather than
        // panicking — `px`'s reasoning, one property over.
        Property::ColumnWidth(value) => {
            style.column_width = match value {
                SpecifiedColumnWidth::Auto => ColumnWidth::Auto,
                SpecifiedColumnWidth::Length(len) => match len.compute(font_size, root_font_size) {
                    LengthPercentage::Px(px) => ColumnWidth::Px(px.max(0.0)),
                    LengthPercentage::Percent(_) => ColumnWidth::Auto,
                },
            }
        }
        Property::ColumnGap(value) => {
            style.column_gap = gap(value, font_size, root_font_size);
        }
        Property::RowGap(value) => {
            style.row_gap = gap(value, font_size, root_font_size);
        }
        Property::ColumnRuleWidth(value) => {
            style.column_rule_width = px(*value, font_size, root_font_size).max(0.0);
        }
        Property::ColumnRuleStyle(value) => style.column_rule_style = *value,
        Property::ColumnRuleColor(value) => style.column_rule_color = *value,
        Property::ColumnSpan(value) => style.column_span = *value,
        Property::ColumnFill(value) => style.column_fill = *value,
        Property::Order(value) => style.order = *value,
        // <<< the compile-time proof's fourth arm goes here >>>
    }
}

/// A specified length to pixels, with no percentage to worry about.
///
/// `border-spacing` is the only property here whose grammar has no percentage
/// in it at all, so the `Len::Percent` arm is unreachable from the parser and
/// resolves to zero rather than panicking: a computed style is not the place to
/// discover that a grammar changed.
/// A shadow list with its lengths in CSS pixels.
fn computed_shadows(list: &[SpecifiedShadow], font_size: f64, root_font_size: f64) -> Vec<Shadow> {
    list.iter()
        .map(|shadow| Shadow {
            color: shadow.color,
            x: px(shadow.x, font_size, root_font_size),
            y: px(shadow.y, font_size, root_font_size),
            blur: px(shadow.blur, font_size, root_font_size),
            spread: px(shadow.spread, font_size, root_font_size),
            inset: shadow.inset,
        })
        .collect()
}

fn px(len: Len, font_size: f64, root_font_size: f64) -> f64 {
    match len.compute(font_size, root_font_size) {
        LengthPercentage::Px(value) => value,
        LengthPercentage::Percent(_) => 0.0,
    }
}

/// A specified `min-width`/`min-height` to a computed one.
fn min_size(value: &SpecifiedMinSize, font_size: f64, root_font_size: f64) -> MinSize {
    match value {
        SpecifiedMinSize::Auto => MinSize::Auto,
        SpecifiedMinSize::Length(len) => {
            MinSize::Length(clamp_zero(len.compute(font_size, root_font_size)))
        }
    }
}

/// A specified `max-width`/`max-height` to a computed one.
fn max_size(value: &SpecifiedMaxSize, font_size: f64, root_font_size: f64) -> MaxSize {
    match value {
        SpecifiedMaxSize::None => MaxSize::None,
        SpecifiedMaxSize::Length(len) => {
            MaxSize::Length(clamp_zero(len.compute(font_size, root_font_size)))
        }
    }
}

/// A specified `column-gap`/`row-gap` to a computed one.
fn gap(value: &SpecifiedGap, font_size: f64, root_font_size: f64) -> Gap {
    match value {
        SpecifiedGap::Normal => Gap::Normal,
        SpecifiedGap::Length(len) => {
            Gap::Length(clamp_zero(len.compute(font_size, root_font_size)))
        }
    }
}

/// A computed length floored at zero, for the grammars that have no negative
/// value in them.
fn clamp_zero(value: LengthPercentage) -> LengthPercentage {
    match value {
        LengthPercentage::Px(px) => LengthPercentage::Px(px.max(0.0)),
        LengthPercentage::Percent(percent) => LengthPercentage::Percent(percent.max(0.0)),
    }
}

/// A specified spacing to a computed one.
///
/// A percentage is not a valid `letter-spacing` and the parser refuses one, so
/// anything arriving here resolves to pixels.
fn spacing(value: &SpecifiedSpacing, font_size: f64, root_font_size: f64) -> Spacing {
    match value {
        SpecifiedSpacing::Normal => Spacing::Normal,
        SpecifiedSpacing::Length(len) => match len.compute(font_size, root_font_size) {
            LengthPercentage::Px(px) => Spacing::Px(px),
            LengthPercentage::Percent(_) => Spacing::Normal,
        },
    }
}

/// What a cascade produced.
#[derive(Clone, Debug, PartialEq)]
pub struct StyleTree {
    /// One computed style per element, in the order the elements were given.
    pub styles: Vec<ComputedStyle>,
    /// What could not be honoured, counted **by element** rather than by
    /// declaration: *"`float`, unimplemented, affected 412 elements"* is a
    /// sentence a host can show, and four hundred identical warnings is not.
    pub report: Report,
    /// The generated boxes, one entry per element, parallel to `styles`.
    ///
    /// Parallel rather than sparse because the consumer walks the element tree
    /// and asks about every element it reaches; a map would turn a hot loop
    /// into a lookup for the sake of a book that has none. `Generated::default`
    /// is three `None`s.
    pub generated: Vec<Generated>,
    /// What could not be honoured in each element of a list of a document that is
    /// given in parts ([`crate::part`]), by the element, and in none of the others:
    /// it is told of once, when the element is done, and `report` has it not.
    pub listed: Vec<(usize, Report)>,
}

/// What a cascade could not honour, as it is found.
pub(crate) struct Reports {
    whole: Report,
    /// [`StyleTree::listed`].
    listed: Vec<(usize, Report)>,
    /// Which of those each element is in, where there are any.
    of: Vec<Option<usize>>,
}

impl Reports {
    pub(crate) fn of<E: Element>(elements: &[E]) -> Reports {
        let mut reports = Reports {
            whole: Report::default(),
            listed: Vec::new(),
            of: Vec::new(),
        };
        if !elements.iter().any(|one| one.listed().is_member()) {
            return reports;
        }
        for (at, element) in elements.iter().enumerate() {
            let around = element.parent().and_then(|parent| reports.of.get(parent));
            let mut within = around.copied().flatten();
            if element.listed().is_member() {
                within = Some(reports.listed.len());
                reports.listed.push((at, Report::default()));
            }
            reports.of.push(within);
        }
        reports
    }

    /// Where what is found in an element is told.
    pub(crate) fn at(&mut self, element: usize) -> &mut Report {
        let within = self.of.get(element).copied().flatten();
        match within.and_then(|within| self.listed.get_mut(within)) {
            Some((_, report)) => report,
            None => &mut self.whole,
        }
    }
}

impl StyleTree {
    /// A list item's marker text, or `None` for an element that is not one.
    ///
    /// The second door, beside [`StyleTree::pseudo`], and for the same reason:
    /// the marker's number is the `list-item` counter, a counter is a walk of
    /// the whole tree in document order, and `tinker-pdf-layout` sees one box
    /// at a time.
    #[must_use]
    pub fn marker(&self, element: usize) -> Option<&str> {
        self.generated.get(element)?.marker.as_deref()
    }

    /// The box `which` generated for `element`, if any rule generated one.
    ///
    /// **This and [`StyleTree::marker`] are the whole door between the
    /// cascade and box generation.** `tinker-pdf-layout` has no selector
    /// engine and is never going to have one -- it takes a box tree and lays it
    /// out -- so the box has to exist before layout sees anything, which means
    /// `epub::read::build` has to be able to ask this question while it walks
    /// the DOM. Everything a generated box needs is on the far side of this
    /// call: the style, already inherited from the originating element, and the
    /// text, with `attr()` and `counter()` already resolved.
    ///
    /// Returns `None` for `::first-line`, which generates nothing here and is
    /// counted by [`crate::Warning::PseudoElementUnsupported`].
    /// `::first-letter`'s box has a style and no text of its own: the text is
    /// the originating element's first letter, which `epub::read` finds in the
    /// box tree it builds.
    #[must_use]
    pub fn pseudo(&self, element: usize, which: PseudoElement) -> Option<&PseudoBox> {
        let generated = self.generated.get(element)?;
        match which {
            PseudoElement::Before => generated.before.as_ref(),
            PseudoElement::After => generated.after.as_ref(),
            PseudoElement::FirstLetter => generated.first_letter.as_ref(),
            PseudoElement::FirstLine => None,
        }
    }
}

/// What a generated box is computed against.
///
/// Three references that always travel together, bundled because they do: the
/// originating element's computed style (§12.1 inherits from it *and* resolves
/// `inherit` against it), the initial style `initial` reads, and the root font
/// size `rem` needs.
struct Generating<'a> {
    origin_style: &'a ComputedStyle,
    /// The originating element's computed style's number in the memo.
    origin_number: u32,
    initial: &'a ComputedStyle,
    root_font_size: f64,
}

/// A box `::before` or `::after` generated, and everything needed to lay it
/// out.
///
/// Only ever produced when `content` cascaded to something other than `none`.
/// CSS 2.1 §12.2 makes that the condition for the box existing at all, so an
/// `Option<PseudoBox>` and "does this element have a `::before`" are the same
/// question, and there is no state where a box exists with nothing in it.
#[derive(Clone, Debug, PartialEq)]
pub struct PseudoBox {
    /// The generated box's own computed style. Inherited from the
    /// **originating element**, per §12.1, and not from its parent.
    pub style: ComputedStyle,
    /// The text to lay out, with every `attr()`, `counter()` and
    /// `counters()` already resolved.
    ///
    /// A `String` and not a value tree: `attr()` needs the originating element
    /// and `counter()` the counter tree, the cascade is the last place that has
    /// either, and resolving them here is what keeps `epub::read` from needing
    /// a DOM lookup it has no business doing.
    pub text: String,
    /// The pictures among it, in order, each with how many bytes of the text
    /// are before it.
    pub pictures: Vec<(usize, ImageRef)>,
    /// The `content` items the text was made from, kept because a counter's
    /// value is not known until [`crate::counter`] has walked the whole tree
    /// up to this box.
    pub content: Vec<ContentItem>,
}

/// The two pseudo-elements an element can generate a box for.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Generated {
    /// `::before`, laid out ahead of the element's own children.
    pub before: Option<PseudoBox>,
    /// `::after`, laid out behind them.
    pub after: Option<PseudoBox>,
    /// `::first-letter`, `css-pseudo-4` §2.2: a style for the element's first
    /// typographic letter unit, where any rule names one. Its `text` and
    /// `content` are empty: the letter is the document's, and it is found in
    /// the box tree rather than generated.
    pub first_letter: Option<PseudoBox>,
    /// A `display: list-item`'s marker text, `css-lists-3` §3: its
    /// `list-item` counter in its `list-style-type`, with the style's `.`
    /// suffix and without its space. `None` on anything that is not a list
    /// item or generates no box.
    pub marker: Option<String>,
}

/// One sheet and where in the cascade it sits.
pub type Sheet<'a> = (Origin, &'a Stylesheet);

/// The whole cascade: match, sort, apply, inherit — one pass, in document
/// order.
///
/// `elements` **must** be in document order, parents before children. That is
/// not a convenience: §7.2 says a computed value inherits from the parent's
/// computed value, so the one-pass form is only correct if the parent is
/// already done. [`Element::parent`] returns an index into this same slice,
/// and an index that is not less than the child's is a caller error this
/// refuses by name rather than silently reading an uninitialised style.
///
/// **A style is computed once for each thing it is a function of.** An
/// element's computed style is its parent's inherited and its winning
/// declarations applied, so two elements whose parents' styles came out of
/// one computation and whose winners are the same declarations of the same
/// sheets have one computed style, and the second takes the first's rather
/// than cloning its parent's twice and applying its winners again; a
/// generated box shares the same way over its originating element's style.
/// Matching, the report, counters and languages still run for every element,
/// and an element carrying declarations of its own — a `style=""`, a
/// presentational hint — is never shared.
pub fn cascade<E: Element>(
    sheets: &[Sheet<'_>],
    elements: &[E],
    limits: &Limits,
    budget: &mut Budget,
) -> Result<StyleTree, Refusal> {
    cascade_from(sheets, elements, limits, budget, &ComputedStyle::initial())
}

/// The same cascade, from a caller's own initial values.
///
/// **`css-cascade-5` §7.1's initial value is not a constant of the
/// specification: it is the user's.** `css-fonts-4` says `font-size: medium`,
/// and what `medium` *is* is a reading system's preference — which is why a
/// percentage on the root element resolves against it and why `html
/// { font-size: 100% }`, which one of gap 31's two measured producers writes
/// on every book, means *"whatever the reader chose"* rather than *"sixteen
/// pixels"*.
///
/// A build with no way to say so reads that rule as a reset to 16 and a host's
/// base font size stops mattering. So the initial style is a parameter, and
/// [`cascade`] is this function at [`ComputedStyle::initial`].
///
/// Only the **inherited** properties of `initial` can be observed: a
/// non-inherited one is reset by [`ComputedStyle::inherit_from`] for every
/// element below the root, and would be a value the root alone carried.
///
/// # Errors
/// Any [`Refusal`]: a cap, or a slice that is not in document order.
pub fn cascade_from<E: Element>(
    sheets: &[Sheet<'_>],
    elements: &[E],
    limits: &Limits,
    budget: &mut Budget,
    initial: &ComputedStyle,
) -> Result<StyleTree, Refusal> {
    cascade_with(sheets, elements, limits, budget, initial, true)
}

/// [`cascade_from`] with every style computed afresh, none taken from the
/// memo: the cascade the memo is held to (`memoised_and_fresh_cascades_agree`).
#[cfg(test)]
pub(crate) fn cascade_fresh<E: Element>(
    sheets: &[Sheet<'_>],
    elements: &[E],
    limits: &Limits,
    budget: &mut Budget,
    initial: &ComputedStyle,
) -> Result<StyleTree, Refusal> {
    cascade_with(sheets, elements, limits, budget, initial, false)
}

#[cfg(test)]
thread_local! {
    /// Styles [`cascade_with`] computed — an element's or a generated box's
    /// inherited from its parent and its winners applied — on this thread.
    pub(crate) static STYLES_COMPUTED: core::cell::Cell<u64> = const { core::cell::Cell::new(0) };
}

/// One style computed, for the `cfg(test)` count.
fn computed() {
    #[cfg(test)]
    STYLES_COMPUTED.with(|n| n.set(n.get() + 1));
}

/// What an element's computed style is a function of, and so what the
/// memo keys it by (`css-cascade-5` §7.2): its parent's computed style, by
/// the number the memo gave it, or `None` for the initial one; the winning
/// declarations, each by what decided it ([`WinnerKey`]); and the root's
/// font size, which `rem` reads.
type StyleKey = (Option<u32>, Vec<WinnerKey>, u64);

/// What a generated box's computed style is a function of: which box, its
/// originating element's computed style by number, its winners, and the
/// root's font size.
type PseudoKey = (u8, u32, Vec<WinnerKey>, u64);

/// The computed styles a cascade has made, by what they are a function of.
///
/// **The key is exact.** Two elements whose parents' computed styles came
/// out of one computation, and whose winning declarations are the same
/// declarations of the same sheets, have the same computed style; every
/// value an element carries itself — a `style=""`, a presentational hint —
/// makes its declarations its own, and such an element is never shared. A
/// style shared is a style its element would have computed, which
/// `memoised_and_fresh_cascades_agree` holds over every fixture.
#[derive(Default)]
struct Memo {
    /// An element's computed style: the number it was given and an element
    /// holding it.
    styles: HashMap<StyleKey, (u32, usize)>,
    /// A generated box's computed style.
    pseudos: HashMap<PseudoKey, ComputedStyle>,
    /// The numbers given out so far.
    numbers: u32,
}

impl Memo {
    /// A number no computed style has yet.
    fn next(&mut self) -> u32 {
        self.numbers = self.numbers.saturating_add(1);
        self.numbers
    }
}

fn cascade_with<E: Element>(
    sheets: &[Sheet<'_>],
    elements: &[E],
    limits: &Limits,
    budget: &mut Budget,
    initial: &ComputedStyle,
    memoise: bool,
) -> Result<StyleTree, Refusal> {
    if elements.len() > limits.max_elements {
        return Err(Refusal::TooManyElements {
            elements: elements.len(),
        });
    }
    for (index, element) in elements.iter().enumerate() {
        if let Some(parent) = element.parent() {
            if parent >= index {
                return Err(Refusal::NotInDocumentOrder { element: index });
            }
        }
    }

    let matcher = Matcher::build(sheets);
    let mut reports = Reports::of(elements);
    let attached = Attached::of(elements, &mut reports.whole, budget)?;
    let mut styles: Vec<ComputedStyle> = Vec::with_capacity(elements.len());
    let mut generated: Vec<Generated> = Vec::with_capacity(elements.len());
    let mut root_font_size = initial.font_size;
    // Each element's computed style's number in the memo, so that a child
    // can say which style it inherits from without comparing styles.
    let mut numbers: Vec<u32> = Vec::with_capacity(elements.len());
    let mut memo = Memo::default();

    for index in 0..elements.len() {
        // Matched and reported for every element: the winners are the key,
        // and what they reach on this element is this element's to report.
        let report = reports.at(index);
        let (winners, keys) = matcher.winners(elements, index, &attached, report, budget)?;
        let parent_number = elements[index]
            .parent()
            .map(|parent| numbers.get(parent).copied().unwrap_or(0));
        let key = keys
            .filter(|_| memoise)
            .map(|keys| (parent_number, keys, root_font_size.to_bits()));
        let shared = key
            .as_ref()
            .and_then(|key| memo.styles.get(key))
            .and_then(|&(number, at)| styles.get(at).map(|style| (number, style.clone())));
        let (number, mut style) = match shared {
            Some(found) => found,
            None => {
                computed();
                let mut style = match elements[index].parent() {
                    Some(parent) => ComputedStyle::inherit_from(&styles[parent]),
                    None => initial.clone(),
                };
                // The parent for §7.1's `inherit`. The root has none, and
                // §7.2 gives it the initial values -- which is the same style
                // `initial` reads, so an `inherit` on the root element and an
                // `initial` on it agree, as they must.
                let parent = match elements[index].parent() {
                    Some(parent) => styles[parent].clone(),
                    None => initial.clone(),
                };
                apply_winners(&winners, &mut style, &parent, initial, root_font_size);
                let number = memo.next();
                if let Some(key) = key {
                    memo.styles.insert(key, (number, index));
                }
                (number, style)
            }
        };
        numbers.push(number);
        if elements[index].parent().is_none() {
            root_font_size = style.font_size;
        }
        // `selectors-4` §6.5.1's content language: the element's own
        // declaration, or its parent's computed one, so it is one copy per
        // element rather than a walk per element. Assigned whatever the memo
        // answered, because the memo's key does not hold it: two elements of
        // one style number may speak two languages, and so may their children.
        style.language = match elements[index].language() {
            Some(tag) => Language::new(tag),
            None => elements[index]
                .parent()
                .and_then(|parent| styles.get(parent))
                .and_then(|parent| parent.language.clone()),
        };
        // After the element's own style and not before: §12.1 inherits the
        // generated box from the originating element's **computed** style, so
        // there is nothing to inherit from until this line has run.
        let generating = Generating {
            origin_style: &style,
            origin_number: number,
            initial,
            root_font_size,
        };
        let mut pseudo = |which| {
            matcher.pseudo_winners(
                elements,
                index,
                which,
                &generating,
                reports.at(index),
                budget,
                memoise.then_some(&mut memo.pseudos),
            )
        };
        let mut before = pseudo(PseudoElement::Before)?;
        let mut after = pseudo(PseudoElement::After)?;
        let mut first_letter = pseudo(PseudoElement::FirstLetter)?;
        // A generated box speaks its originating element's language. The
        // pseudo memo is keyed by the originating style's number, which two
        // elements in two languages can share, so the language is assigned
        // here rather than trusted to the style the memo handed back.
        for generated_box in [&mut before, &mut after, &mut first_letter]
            .into_iter()
            .flatten()
        {
            generated_box.style.language = style.language.clone();
        }
        generated.push(Generated {
            marker: None,
            before,
            after,
            first_letter,
        });
        if !matches!(
            style.text_transform,
            TextTransform::None | TextTransform::MathAuto
        ) {
            let language = style.language.as_ref().map_or("", Language::as_str);
            if casing_needs_language(language) {
                reports.at(index).note_unsupported("text-transform");
            }
        }
        styles.push(style);
    }

    // `css-lists-3` §4.5, over the finished styles. See [`crate::counter`]
    // for why it is a walk of its own.
    crate::counter::resolve(elements, &styles, &mut generated, &mut reports, budget)?;
    note_flattened_opacity(elements, &styles, &mut reports);
    note_unturned_direction(elements, &styles, &mut reports);
    note_fixed_under_transform(elements, &styles, &mut reports);

    Ok(StyleTree {
        styles,
        report: reports.whole,
        generated,
        listed: reports.listed,
    })
}

/// Whether a language is one whose casing `SpecialCasing.txt` conditions on
/// it: Lithuanian, Turkish and Azeri, by primary subtag.
///
/// **`text-transform` is honoured everywhere else and not here**, and this is
/// what makes the difference a number rather than a silence. `css-text-3` §2.1
/// requires the language-specific mappings *"if (and only if) the content
/// language of the element is ... known"*. The layout crate that applies the
/// transform is told each run's language ([`ComputedStyle::language`]) and
/// does not apply those mappings, so an element in one of these three with a
/// casing transform is counted as `text-transform`
/// unimplemented: a Turkish heading set in capitals with an English `I` is
/// the plausible wrong page this exists to name.
fn casing_needs_language(language: &str) -> bool {
    let primary = language.split('-').next().unwrap_or("");
    ["lt", "tr", "az"]
        .iter()
        .any(|named| primary.eq_ignore_ascii_case(named))
}

/// Counts every element whose layout a right-to-left `direction` turns where
/// this build sets it left to right.
///
/// `direction` is honoured where it decides a paragraph — the base level of
/// its lines, which side `start` aligns to and `text-indent` is taken from,
/// and the side an outside list marker stands on — and through
/// `unicode-bidi`'s embeddings. CSS 2.2 §9.10 gives it more jobs this layout
/// does not do, and each is counted against `direction` by element, so a
/// table read mirror-wise is not read as honoured:
///
/// - **an element's own direction** runs a table's columns from the right
///   (§17.5), a flex row's main axis (`css-flexbox-1` §2) and a multi-column
///   container's columns (`css-multicol-1` §3);
/// - **its containing block's direction** decides which margin of an
///   over-constrained block-level box in normal flow gives way — a block, a
///   list item, a table or a flex container, with a definite `width` and
///   neither margin `auto` — the right one under `ltr` and the left one
///   under `rtl` (§10.3.3; a table's margins are its wrapper box's, §17.4).
///   A width is definite when it is stated; when §10.4 runs §10.3.3 again
///   with a `max-width` that narrows the box or a `min-width` that widens it
///   as its `width`, which depends on the containing block's width and is
///   counted wherever it may ([`may_narrow`], [`may_widen`]); and when the
///   box is replaced — a block-level `<img>`, whose used width §10.3.4 takes
///   from the picture and never leaves `auto` (review of lane 8C).
///   The box's own `direction` is not asked: a right-to-left
///   `<div style="width: 50%">` in a left-to-right body gives up its right
///   margin, which is what this layout does, and a left-to-right one inside
///   a right-to-left block gives up its left, which it does not (review of
///   lane 8C). Without a `width` — or a `min-width` or `max-width` that may
///   clamp one — a flex container fills its line, and so does a table in
///   this layout, so neither gives up a margin. A box with an `auto` margin
///   whose width and other margin are wider than its containing block is
///   over-constrained as well, the `auto` taken as zero, and is not counted:
///   whether it is wider is the containing block's width to say, and
///   counting every `auto` margin beside a width would count every centred
///   block; the layout's `ContentOverflowedPage` names it where the box
///   itself is wider than its containing block;
/// - the same direction decides which inset of a relatively positioned box
///   wins when `left` and `right` are both stated — `left` under `ltr`,
///   `right` under `rtl` (§9.4.3) — and this layout applies `left`, so a box
///   it offsets (any but an inline box, which it does not offset at all;
///   `sticky` is offset as `relative`) is counted in a right-to-left
///   containing block (review of lane 8C);
/// - and the same for an absolutely positioned or fixed box (§10.3.7):
///   placed by `left` with `left`, `width` and `right` all stated in a
///   right-to-left containing block, and at its static position's left edge
///   with both insets `auto` in a right-to-left block, where the section puts
///   `right` there.
///
/// The containing block of a box in normal flow — relatively positioned or
/// not — is its nearest block container ancestor's content box, of an
/// absolutely positioned one its nearest positioned — or transformed —
/// ancestor's, and of a fixed one, as of the root, the initial containing
/// block, whose direction is the root's (§10.1).
fn note_unturned_direction<E: Element>(
    elements: &[E],
    styles: &[ComputedStyle],
    reports: &mut Reports,
) {
    // Per element, whether the containing block it gives an in-flow block
    // descendant reads right to left, and the same for an absolutely
    // positioned one. Parents first: every parent's index is below its
    // child's, so both are final before a child reads them.
    let mut flow_rtl = vec![false; elements.len()];
    let mut positioned_rtl = vec![false; elements.len()];
    let mut root_rtl = false;
    for (at, element) in elements.iter().enumerate() {
        let Some(style) = styles.get(at) else {
            continue;
        };
        let rtl = style.direction == Direction::Rtl;
        let parent = element.parent();
        if parent.is_none() {
            root_rtl = rtl;
        }
        let (flow_cb, positioned_cb) = parent.map_or((rtl, rtl), |parent| {
            (
                flow_rtl.get(parent).copied().unwrap_or(root_rtl),
                positioned_rtl.get(parent).copied().unwrap_or(root_rtl),
            )
        });
        flow_rtl[at] = if style.display == Display::Inline {
            flow_cb
        } else {
            rtl
        };
        positioned_rtl[at] = if style.position != Position::Static || !style.transform.is_empty() {
            rtl
        } else {
            positioned_cb
        };
        if style.display == Display::None {
            continue;
        }
        let laid_left_to_right = rtl
            && (matches!(
                style.display,
                Display::Table | Display::Flex | Display::InlineFlex
            ) || style.column_count != ColumnCount::Auto
                || style.column_width != ColumnWidth::Auto);
        let placed_from_the_left = match style.position {
            Position::Absolute | Position::Fixed => {
                let containing = if style.position == Position::Fixed {
                    root_rtl
                } else {
                    positioned_cb
                };
                match (style.inset.get(Side::Left), style.inset.get(Side::Right)) {
                    (Inset::Auto, Inset::Auto) => flow_cb,
                    (Inset::Length(_), Inset::Length(_)) => containing && style.width != Size::Auto,
                    _ => false,
                }
            }
            _ => {
                // §10.3.4: a block-level replaced box's used width is never
                // `auto`. The cascade cannot see whether an `<img>`'s picture
                // resolves, so an unresolved one — an empty box, not a
                // replaced one — is counted too.
                let replaced = element.local_name() == "img";
                let definite =
                    style.width != Size::Auto || replaced || may_narrow(style) || may_widen(style);
                let over_constrained = style.float == Float::None
                    && matches!(
                        style.display,
                        Display::Block | Display::ListItem | Display::Table | Display::Flex
                    )
                    && definite
                    && style.margin.left != MarginValue::Auto
                    && style.margin.right != MarginValue::Auto;
                let both_offsets = matches!(style.position, Position::Relative | Position::Sticky)
                    && style.display != Display::Inline
                    && matches!(style.inset.get(Side::Left), Inset::Length(_))
                    && matches!(style.inset.get(Side::Right), Inset::Length(_));
                flow_cb && (over_constrained || both_offsets)
            }
        };
        if laid_left_to_right || placed_from_the_left {
            reports.at(at).note_unsupported("direction");
        }
    }
}

/// Whether §10.4 may run §10.3.3 again with `max-width` as a box's `width`:
/// whether its `max-width` may be below the width it would otherwise fill.
///
/// The containing block's width decides, and it is not known before layout,
/// so every `max-width` but `none` may — except a percentage of 100% or more
/// over margins neither of which is negative: the room an `auto` width fills
/// is the containing block less the margins, padding and border, and such a
/// maximum is never below it, measured as content or as border box.
fn may_narrow(style: &ComputedStyle) -> bool {
    let not_negative = |margin: MarginValue| match margin {
        MarginValue::Auto => true,
        MarginValue::Length(LengthPercentage::Px(v) | LengthPercentage::Percent(v)) => v >= 0.0,
    };
    match style.max_width {
        MaxSize::None => false,
        MaxSize::Length(LengthPercentage::Percent(p)) => {
            !(p >= 100.0 && not_negative(style.margin.left) && not_negative(style.margin.right))
        }
        MaxSize::Length(LengthPercentage::Px(_)) => true,
    }
}

/// Whether §10.4 may run §10.3.3 again with `min-width` as a box's `width`:
/// whether its `min-width` may be above the width it would otherwise fill —
/// which any `min-width` above zero may, against a narrow enough containing
/// block.
fn may_widen(style: &ComputedStyle) -> bool {
    match style.min_width {
        MinSize::Auto => false,
        MinSize::Length(LengthPercentage::Px(v) | LengthPercentage::Percent(v)) => v > 0.0,
    }
}

/// Counts every element whose `opacity` the painter applies **per fragment**
/// where `css-color-4` §15.1 composites a **group**.
///
/// The two are the same picture wherever nothing inside the element paints
/// over anything else inside it — a paragraph's glyphs at half alpha are a
/// paragraph at half alpha — and different wherever something does: text over
/// its own box's background, at half alpha each, shows the background through
/// the text, where the group would not. The painter writes `/ca` per fragment
/// because the alternative, a transparency-group form XObject, would carry the
/// element's tagged text into a form the structure writer does not reach. So
/// the elements where the two differ are counted against `opacity`, by
/// element, and the rest are exact: an element with `opacity` below one whose
/// subtree holds a box that paints a background or a border **and** has
/// content inside it.
fn note_flattened_opacity<E: Element>(
    elements: &[E],
    styles: &[ComputedStyle],
    reports: &mut Reports,
) {
    // Reverse document order: every child has an index greater than its
    // parent's, so a child's answer is final before its parent reads it.
    let mut covered = vec![false; elements.len()];
    for at in (0..elements.len()).rev() {
        let Some(style) = styles.get(at) else {
            continue;
        };
        let here = covered[at] || is_painted_under(&elements[at], style);
        covered[at] = here;
        let gone = elements[at].passed().is_some_and(|gone| gone.is_painted);
        if let Some(parent) = elements[at].parent() {
            if let Some(slot) = covered.get_mut(parent) {
                *slot |= here || gone;
            }
        }
    }
    for (at, style) in styles.iter().enumerate() {
        if style.opacity < 1.0 && style.display != Display::None && covered[at] {
            reports.at(at).note_unsupported("opacity");
        }
    }
}

/// Whether an element paints a background or a border with content over it.
fn is_painted_under<E: Element>(element: &E, style: &ComputedStyle) -> bool {
    let is_drawn = |side: &Side| {
        style.border_width.get(*side) > 0.0
            && !matches!(
                style.border_style.get(*side),
                BorderStyle::None | BorderStyle::Hidden
            )
    };
    let sides = [Side::Top, Side::Right, Side::Bottom, Side::Left];
    style.display != Display::None
        && (style.background_color.a != 0 || sides.iter().any(is_drawn))
        && !element.is_empty()
}

/// Whether the element at `index` or something in it does.
pub(crate) fn is_painted_in<E: Element>(
    elements: &[E],
    styles: &[ComputedStyle],
    index: usize,
) -> bool {
    let mut is_in = vec![false; elements.len().saturating_sub(index)];
    for (at, element) in elements.iter().enumerate().skip(index) {
        let parent = element
            .parent()
            .and_then(|parent| parent.checked_sub(index));
        if at != index && !parent.is_some_and(|parent| is_in[parent]) {
            // In document order, so nothing after it is either.
            return false;
        }
        is_in[at - index] = true;
        if styles
            .get(at)
            .is_some_and(|style| is_painted_under(element, style))
        {
            return true;
        }
    }
    false
}

/// Counts every `position: fixed` element with a transformed ancestor against
/// `transform`.
///
/// `css-transforms-1` §2: a transformed element *"establishes a containing
/// block for all descendants"*, fixed ones included — so a fixed box inside a
/// rotated figure is positioned against the figure and turns with it. The
/// layout this build hands it places a fixed box against the page box and
/// repeats it on every page (CSS 2.2 §9.6.1's paged answer), which is a
/// different picture; the painter still turns it with its ancestor. The
/// ancestor's absolutely positioned descendants are exact: the layout makes a
/// transformed box their containing block, as it does a positioned one.
fn note_fixed_under_transform<E: Element>(
    elements: &[E],
    styles: &[ComputedStyle],
    reports: &mut Reports,
) {
    // Parents first: every parent's index is below its child's.
    let mut under = vec![false; elements.len()];
    for (at, element) in elements.iter().enumerate() {
        let inherited = element
            .parent()
            .and_then(|parent| {
                let transformed = styles
                    .get(parent)
                    .is_some_and(|style| !style.transform.is_empty());
                under.get(parent).map(|above| *above || transformed)
            })
            .unwrap_or(false);
        under[at] = inherited;
        let Some(style) = styles.get(at) else {
            continue;
        };
        if inherited && style.position == Position::Fixed && style.display != Display::None {
            reports.at(at).note_unsupported("transform");
        }
    }
}

/// What the cascade decided for one property, before it is written down.
///
/// Two shapes because §7.1's defaulting keywords carry no value: a declaration
/// that won with `inherit` names a property and a *place to read it from*, and
/// the reading needs the parent's computed style, which the matcher does not
/// have.
///
/// `revert` and `revert-layer` never reach here. They are resolved inside
/// [`Matcher::winners`], where the losing declarations are still in hand --
/// rolling back to a previous origin means *taking that origin's winner*, and
/// there is nowhere else the loser is still known.
#[derive(Clone, Debug)]
enum Winner {
    /// A declaration with a value.
    Value(Property),
    /// One of §7.1's first three keywords, on a named property.
    Default(Longhand, Defaulting),
}

impl Winner {
    /// Whether this is `math-depth`, which [`apply_winners`] applies before
    /// anything: a `font-size: math` is computed from it.
    fn is_math_depth(&self) -> bool {
        match self {
            Winner::Value(property) => matches!(property, Property::MathDepth(_)),
            Winner::Default(longhand, _) => *longhand == Longhand::MathDepth,
        }
    }

    /// Whether this is `font-size`, which [`apply_winners`] applies next.
    fn is_font_size(&self) -> bool {
        match self {
            Winner::Value(property) => matches!(property, Property::FontSize(_)),
            Winner::Default(longhand, _) => *longhand == Longhand::FontSize,
        }
    }
}

/// Applies the winning declarations, `math-depth` and then `font-size` first.
///
/// The order is load-bearing and is not a tidiness choice: `text-indent: 2em`
/// is two of **this element's** ems, and this element's em is whatever
/// `font-size` won. A single pass in cascade order resolves the em against
/// whatever the parent had whenever `font-size` happens to sort later, which is
/// right about half the time and wrong silently the rest. `math-depth` comes
/// before it for the same reason one step back: `font-size: math` is computed
/// from the element's depth (MathML Core 4.5), and the depth from nothing but
/// what the element inherits.
fn apply_winners(
    winners: &[Winner],
    style: &mut ComputedStyle,
    parent: &ComputedStyle,
    initial: &ComputedStyle,
    root_font_size: f64,
) {
    for winner in winners {
        if winner.is_math_depth() {
            apply_winner(winner, style, parent, initial, root_font_size);
        }
    }
    for winner in winners {
        if winner.is_font_size() {
            apply_winner(winner, style, parent, initial, root_font_size);
        }
    }
    for winner in winners {
        if !winner.is_font_size() && !winner.is_math_depth() {
            apply_winner(winner, style, parent, initial, root_font_size);
        }
    }
    computed_overflow(style);
}

/// `css-overflow-3` §3.1's computed value: *"as specified, except with
/// `visible`/`clip` computing to `auto`/`hidden` (respectively) if one of
/// `overflow-x` or `overflow-y` is neither `visible` nor `clip`"*.
///
/// So `overflow-x: auto` alone makes a box that clips in **both** axes — the
/// one a book writes on a wide table — because a scroll container cannot
/// scroll one axis and spill the other. Applied once per element, after every
/// winner, so the order the two longhands were declared in cannot matter.
fn computed_overflow(style: &mut ComputedStyle) {
    let open = |value: Overflow| matches!(value, Overflow::Visible | Overflow::Clip);
    if open(style.overflow_x) && open(style.overflow_y) {
        return;
    }
    let scrolling = |value: Overflow| match value {
        Overflow::Visible => Overflow::Auto,
        Overflow::Clip => Overflow::Hidden,
        other => other,
    };
    style.overflow_x = scrolling(style.overflow_x);
    style.overflow_y = scrolling(style.overflow_y);
}

/// One winner, written into the style.
///
/// The three keywords that reach here read a **computed** value out of another
/// style, so there is no `root_font_size` in that path and there cannot be: the
/// value was resolved on the element it is being taken from.
///
/// `unset` looks like a no-op through this code and very nearly is one:
/// [`ComputedStyle::inherit_from`] has already started this element from the
/// parent's inherited properties and the initial values of the rest, which is
/// exactly what §7.1 defines `unset` to mean. It is written out anyway rather
/// than skipped, because "it happens to be what the starting state already is"
/// is a fact about `inherit_from`, and a build that relied on it silently would
/// be wrong the day that function changes.
fn apply_winner(
    winner: &Winner,
    style: &mut ComputedStyle,
    parent: &ComputedStyle,
    initial: &ComputedStyle,
    root_font_size: f64,
) {
    match winner {
        // MathML Core 4.5: the parent's size, by the scale between the
        // parent's depth and the element's, which [`apply_winners`] has
        // already computed.
        Winner::Value(Property::FontSize(SpecifiedFontSize::Math)) => {
            style.font_size = parent.font_size
                * parent
                    .math_scale
                    .between(parent.math_depth, style.math_depth);
        }
        Winner::Value(property) => apply(property, style, root_font_size),
        Winner::Default(longhand, keyword) => {
            let from = match keyword {
                Defaulting::Inherit => parent,
                Defaulting::Initial => initial,
                // §7.1: `unset` is `inherit` for an inherited property and
                // `initial` for the rest. The one keyword whose answer depends
                // on the property it is written on.
                Defaulting::Unset => {
                    if longhand.inherited() {
                        parent
                    } else {
                        initial
                    }
                }
                // Resolved in `winners`; see [`Winner`].
                Defaulting::Revert | Defaulting::RevertLayer => initial,
            };
            copy_computed(*longhand, from, style);
        }
    }
}

/// One node of an origin's layer tree.
struct LayerNode {
    key: LayerKey,
    /// Sub-layers, in the order their names were first seen — which is
    /// §6.4.2's order, and the reason the parser records first mention rather
    /// than every mention.
    children: Vec<usize>,
}

/// What makes two layer parts the same layer.
#[derive(PartialEq, Eq)]
enum LayerKey {
    /// The origin itself: the implicit outer layer that unlayered styles are
    /// in, and the parent of every named one.
    Root,
    /// A name, which two sheets of the same origin share — that is the whole
    /// point of `@layer a` appearing in two files.
    Named(String),
    /// `@layer { … }`, keyed by the sheet that wrote it as well as by its
    /// ordinal, because an anonymous layer in one sheet is **not** the
    /// anonymous layer in the next: nothing can name either, so nothing can
    /// put a rule in both.
    Anonymous { sheet: usize, ordinal: usize },
}

/// One origin's layer tree, flattened into §6.4.2's order.
#[derive(Default)]
struct LayerTree {
    nodes: Vec<LayerNode>,
    /// A node's position in the order, **higher winning**, which is the shape
    /// every field of [`CascadeKey`] is in.
    position: Vec<u32>,
    /// The root's position, which is the largest of them. Subtracting from it
    /// is §6.1's `!important` layer reversal, and it is one subtraction rather
    /// than a second sort because reversing an order is what it is.
    top: u32,
}

impl LayerTree {
    /// The node one layer name resolves to, creating what is not there yet.
    fn insert(&mut self, sheet: usize, name: &[LayerPart]) -> usize {
        let mut at = 0;
        for part in name {
            let key = match part {
                LayerPart::Named(name) => LayerKey::Named(name.clone()),
                LayerPart::Anonymous(ordinal) => LayerKey::Anonymous {
                    sheet,
                    ordinal: *ordinal,
                },
            };
            let mut found = None;
            for &child in &self.nodes[at].children {
                if self.nodes[child].key == key {
                    found = Some(child);
                    break;
                }
            }
            at = match found {
                Some(child) => child,
                None => {
                    let child = self.nodes.len();
                    self.nodes.push(LayerNode {
                        key,
                        children: Vec::new(),
                    });
                    self.nodes[at].children.push(child);
                    child
                }
            };
        }
        at
    }

    /// §6.4.2's order, as a number per node: **sub-layers first, then the layer
    /// itself**, and the root last of all.
    ///
    /// A layer's own rules are the implicit last sub-layer of it, exactly as
    /// unlayered rules are the implicit last layer of the origin — the same
    /// clause one level down, which is why one post-order walk produces both
    /// and why the root's position is the unlayered one.
    ///
    /// The walk carries its own stack rather than recursing.
    /// [`Stylesheet::layers`] is a public field, so a caller can hand this a
    /// tree deeper than the parser would ever build, and a leaf crate does not
    /// get to overflow the stack over it (ruling 1).
    fn flatten(&mut self) {
        self.position = vec![0; self.nodes.len()];
        let mut next = 0u32;
        let mut stack = vec![(0usize, 0usize)];
        while let Some((at, child)) = stack.pop() {
            match self.nodes[at].children.get(child) {
                Some(&descend) => {
                    stack.push((at, child + 1));
                    stack.push((descend, 0));
                }
                None => {
                    self.position[at] = next;
                    next = next.saturating_add(1);
                }
            }
        }
        self.top = next.saturating_sub(1);
    }
}

/// Every origin's layer tree, and the map from a sheet's own layer list into
/// the tree of the origin that sheet belongs to.
///
/// **Per origin**, because that is what §6.4.2 says a layer name is scoped to:
/// the author's `@layer a` and the user-agent sheet's `@layer a` are two
/// different layers, and a build with one global table would let a book's
/// stylesheet reorder this engine's own.
#[derive(Default)]
struct Layers {
    trees: [LayerTree; 3],
    /// `[sheet][the sheet's own layer index]` — the node it resolves to.
    placed: Vec<Vec<usize>>,
}

/// Which tree an origin's layers live in. Not [`Origin`]'s cascade weight —
/// [`rank`] is that — but a slot, and the two are different numbers on purpose.
fn slot(origin: Origin) -> usize {
    match origin {
        Origin::UserAgent => 0,
        Origin::User => 1,
        Origin::Author => 2,
    }
}

impl Layers {
    fn build(sheets: &[Sheet<'_>]) -> Self {
        let mut layers = Layers::default();
        for tree in &mut layers.trees {
            tree.nodes.push(LayerNode {
                key: LayerKey::Root,
                children: Vec::new(),
            });
        }
        for (at, (origin, sheet)) in sheets.iter().enumerate() {
            let tree = &mut layers.trees[slot(*origin)];
            let mut placed = Vec::with_capacity(sheet.layers.len());
            for name in &sheet.layers {
                placed.push(tree.insert(at, name));
            }
            layers.placed.push(placed);
        }
        for tree in &mut layers.trees {
            tree.flatten();
        }
        layers
    }

    /// The node a rule's layer resolves to; the root, which is the unlayered
    /// position, for a rule in no layer.
    ///
    /// An index a caller-built sheet does not have resolves to the root rather
    /// than panicking, which is the same answer as *unlayered* — the honest
    /// reading of a sheet that names a layer it did not declare.
    fn node(&self, sheet: usize, layer: Option<usize>) -> usize {
        let Some(layer) = layer else { return 0 };
        self.placed
            .get(sheet)
            .and_then(|placed| placed.get(layer))
            .copied()
            .unwrap_or(0)
    }

    /// §6.1's fourth criterion for one declaration, higher winning.
    ///
    /// **The `!important` half is the mirror image and not a special case.**
    /// The root — unlayered — is the highest position, so a normal unlayered
    /// declaration beats every layer and an important one loses to every layer,
    /// which is the answer a build that reversed only the origins gets exactly
    /// backwards.
    fn key(&self, origin: Origin, node: usize, important: bool) -> u32 {
        let tree = &self.trees[slot(origin)];
        let position = tree.position.get(node).copied().unwrap_or(0);
        if important {
            tree.top.saturating_sub(position)
        } else {
            position
        }
    }
}

/// One rule with everything §6.1 sorts it by that does not depend on the
/// element: its origin, its layer both ways round, and its source order.
struct Placed<'a> {
    origin: Origin,
    /// §6.1 criterion 4, for a normal declaration.
    layer: u32,
    /// §6.1 criterion 4, for an `!important` one.
    layer_important: u32,
    /// §6.1 criterion 6: counts up across every sheet in the order the caller
    /// gave them.
    order: usize,
    rule: &'a StyleRule,
}

/// The rules of every sheet, bucketed, with their origin, layer and order.
struct Matcher<'a> {
    rules: Vec<Placed<'a>>,
    /// `handle` is an index into a flattened `(rule index, selector index)`
    /// list, so one bucket entry names one selector.
    selectors: Vec<(usize, usize)>,
    index: Index,
    layers: Layers,
}

impl<'a> Matcher<'a> {
    fn build(sheets: &[Sheet<'a>]) -> Self {
        let layers = Layers::build(sheets);
        let mut rules = Vec::new();
        let mut selectors = Vec::new();
        let mut index = Index::default();
        let mut order = 0usize;
        for (at, (origin, sheet)) in sheets.iter().enumerate() {
            for rule in &sheet.rules {
                let rule_at = rules.len();
                let node = layers.node(at, rule.layer);
                rules.push(Placed {
                    origin: *origin,
                    layer: layers.key(*origin, node, false),
                    layer_important: layers.key(*origin, node, true),
                    order,
                    rule,
                });
                order += 1;
                for (selector_at, selector) in rule.selectors.iter().enumerate() {
                    let handle = selectors.len();
                    selectors.push((rule_at, selector_at));
                    index.insert(selector, handle);
                }
            }
        }
        Self {
            rules,
            selectors,
            index,
            layers,
        }
    }

    /// The declarations that win for one element, one per property name.
    ///
    /// The winners come back **cloned** rather than borrowed, and that is not
    /// laziness: a `style=""` attribute is parsed inside this function and its
    /// declarations do not outlive it, so a borrowed return would tie every
    /// element's style to a vector that dies at the end of the call.
    /// The declarations that reach `element`'s `which` box, cascaded.
    ///
    /// The same sort as [`Matcher::winners`] over a different candidate set:
    /// selectors whose trailing pseudo-element is `which` and whose subject is
    /// this element. `selector::matches` says no to every one of those --
    /// deliberately, so `p::before { color: red }` does not colour the
    /// paragraph -- so this asks `selector::matches_originating` instead, which
    /// is the same matching with a different subject.
    ///
    /// Inline `style=""` is not consulted. There is no syntax for a
    /// pseudo-element in an attribute, so a `style=""` declaration cannot
    /// address one; including them would give every generated box the
    /// element's own inline styles, which is §6.1 criterion 3 applied to
    /// something it was not written about.
    ///
    /// Returns `None` unless `content` cascaded to something. §12.2 makes that
    /// the condition for the box existing, and the style of a box that does not
    /// exist is not a thing worth computing.
    #[allow(clippy::too_many_arguments)]
    fn pseudo_winners<E: Element>(
        &self,
        elements: &[E],
        at: usize,
        which: PseudoElement,
        from: &Generating<'_>,
        report: &mut Report,
        budget: &mut Budget,
        memo: Option<&mut HashMap<PseudoKey, ComputedStyle>>,
    ) -> Result<Option<PseudoBox>, Refusal> {
        let mut matched: Vec<(CascadeKey, Origin, &Declared)> = Vec::new();
        for handle in self.index.candidates(&elements[at]) {
            let (rule_at, selector_at) = self.selectors[handle];
            let placed = &self.rules[rule_at];
            let selector = &placed.rule.selectors[selector_at];
            if selector.pseudo_element != Some(which) {
                continue;
            }
            if !selector::matches_originating(selector, elements, at, budget)? {
                continue;
            }
            for declared in &placed.rule.declarations {
                matched.push((
                    CascadeKey {
                        rank: rank(placed.origin, declared.important),
                        attached: false,
                        layer: if declared.important {
                            placed.layer_important
                        } else {
                            placed.layer
                        },
                        specificity: selector.specificity,
                        order: placed.order,
                    },
                    placed.origin,
                    declared,
                ));
            }
        }
        if matched.is_empty() {
            return Ok(None);
        }
        crate::sort::by_key(&mut matched, |(key, _, _)| *key);

        // The gaps are counted **before** the early return below, and that
        // ordering is the whole of it. `Matcher::winners` walks the same rules
        // but reaches them through `selector::matches`, which says no to every
        // pseudo-element selector — so a `content: url(a.png)` or a
        // `float: left` inside `p::before` is a gap no other pass can see. And
        // the commonest such rule is one whose `content` this build refused,
        // which is exactly the rule that generates no box: counting after the
        // return reported none of them. This file's own test caught it.
        let mut gaps: Vec<&str> = Vec::new();
        for (_, _, declared) in &matched {
            match &declared.declaration {
                crate::property::Declaration::Unsupported { property, .. } => {
                    if !gaps.contains(property) {
                        gaps.push(property);
                        note(&mut report.unsupported, property);
                    }
                }
                crate::property::Declaration::Unknown { property } => {
                    note_owned(&mut report.unknown, property);
                }
                _ => {}
            }
        }

        // `content` next: a box whose content is `none` is not generated, and
        // computing a style for it would be work with nothing to show for it.
        let mut content: Option<&ContentValue> = None;
        for (_, _, declared) in &matched {
            if let crate::property::Declaration::Content(value) = &declared.declaration {
                content = Some(value);
            }
        }
        // `::first-letter` takes no `content`: its box exists wherever a rule
        // matches, around a letter the document wrote.
        let content = if which == PseudoElement::FirstLetter {
            Vec::new()
        } else {
            match content {
                // The text is written by `crate::counter::resolve`, once the
                // walk has reached this box: a `counter()` in it has no value
                // before then.
                Some(ContentValue::Items(items)) => items.clone(),
                // No `content` at all, or `content: none`. §12.2: no box.
                _ => return Ok(None),
            }
        };

        let shown_through = is_clipped_to_text(&matched);
        let mut winners: Vec<(Longhand, usize)> = Vec::new();
        for (index, (_, _, declared)) in matched.iter().enumerate() {
            match &declared.declaration {
                crate::property::Declaration::Known(property) => {
                    if !(shown_through && is_clear_text(property)) {
                        note_winner(&mut winners, property.longhand(), index);
                    }
                }
                crate::property::Declaration::Defaulted { longhand, .. } => {
                    note_winner(&mut winners, *longhand, index);
                }
                _ => {}
            }
        }
        let (resolved, keys): (Vec<Winner>, Vec<WinnerKey>) = winners
            .into_iter()
            .map(|(longhand, index)| resolve_rollbacks(longhand, index, &matched))
            .unzip();

        // §12.1: a generated box inherits from its **originating element**, not
        // from that element's parent. So the parent for both inheritance and
        // `inherit` is `origin_style`, and `em` resolves against the originating
        // element's font size, which is what `inherit_from` carries over. A
        // box of one kind whose originating style and winners another already
        // had is that box's style: a generated box carries nothing of its own
        // but its content, which is not in its style.
        let fresh = || {
            computed();
            let mut style = ComputedStyle::inherit_from(from.origin_style);
            apply_winners(
                &resolved,
                &mut style,
                from.origin_style,
                from.initial,
                from.root_font_size,
            );
            style
        };
        let style = match memo {
            Some(memo) => {
                let kind = match which {
                    PseudoElement::Before => 0,
                    PseudoElement::After => 1,
                    _ => 2,
                };
                let key = (
                    kind,
                    from.origin_number,
                    keys,
                    from.root_font_size.to_bits(),
                );
                memo.entry(key).or_insert_with(fresh).clone()
            }
            None => fresh(),
        };
        Ok(Some(PseudoBox {
            style,
            text: String::new(),
            pictures: Vec::new(),
            content,
        }))
    }

    /// The winners, and what decided each of them — `None` when the element
    /// carries declarations of its own, a presentational hint or a
    /// `style=""`, whose style is its own and never shared.
    fn winners<E: Element>(
        &self,
        elements: &[E],
        at: usize,
        attached: &Attached,
        report: &mut Report,
        budget: &mut Budget,
    ) -> Result<(Vec<Winner>, Option<Vec<WinnerKey>>), Refusal> {
        // The document language's presentational hints — HTML §15.1: author
        // level, specificity zero, *"at the start of the author style sheet"*.
        // Pushed first and keyed at the weakest layer and the first position,
        // so that every author rule that matches beats them on a tie as well
        // as on specificity: an `<ol start="3">` styled `ol { counter-reset:
        // list-item }` by its book numbers from one, which is what the author's
        // rule says.
        let hint_owned: Vec<Declared> = match elements[at].presentational_hints() {
            Some(source) => parse_attached(&source, report, budget)?,
            None => Vec::new(),
        };
        let mut matched: Vec<(CascadeKey, Origin, &Declared)> = Vec::new();
        // The document language's user agent rules for the element's place
        // ([`Element::user_agent`]): the user agent sheet's own origin, no
        // layer, a type selector's specificity — above a universal rule of
        // that sheet, as a rule that names the element's place is — and the
        // order they are stated in.
        for (order, source) in elements[at].user_agent().iter().enumerate() {
            for declared in attached.of_source(source) {
                matched.push((
                    CascadeKey {
                        rank: rank(Origin::UserAgent, declared.important),
                        attached: false,
                        layer: self.layers.key(Origin::UserAgent, 0, declared.important),
                        specificity: Specificity { a: 0, b: 0, c: 1 },
                        order,
                    },
                    Origin::UserAgent,
                    declared,
                ));
            }
        }
        for declared in &hint_owned {
            matched.push((
                CascadeKey {
                    rank: rank(Origin::Author, declared.important),
                    attached: false,
                    layer: 0,
                    specificity: Specificity::ZERO,
                    order: 0,
                },
                Origin::Author,
                declared,
            ));
        }
        for handle in self.index.candidates(&elements[at]) {
            let (rule_at, selector_at) = self.selectors[handle];
            let placed = &self.rules[rule_at];
            let selector = &placed.rule.selectors[selector_at];
            if !selector::matches(selector, elements, at, budget)? {
                continue;
            }
            for declared in &placed.rule.declarations {
                matched.push((
                    CascadeKey {
                        rank: rank(placed.origin, declared.important),
                        attached: false,
                        layer: if declared.important {
                            placed.layer_important
                        } else {
                            placed.layer
                        },
                        specificity: selector.specificity,
                        order: placed.order,
                    },
                    placed.origin,
                    declared,
                ));
            }
        }

        // §6.1 criterion 3. The inline declarations are parsed here rather than
        // at open, because they belong to the element and not to a sheet, and
        // because a book with no `style=""` should pay nothing for the feature.
        let inline_owned: Vec<Declared> = match elements[at].inline_style() {
            Some(source) => parse_attached(source, report, budget)?,
            None => Vec::new(),
        };
        for declared in &inline_owned {
            matched.push((
                CascadeKey {
                    rank: rank(Origin::Author, declared.important),
                    attached: true,
                    // A `style=""` attribute cannot be in a layer — there is no
                    // syntax for it — so it takes the unlayered position, which
                    // is the root's. Criterion 3 already sorts it above every
                    // layered declaration at the same rank, so this decides
                    // nothing; it is here because a field left at zero would
                    // *look* like the weakest layer to the next reader.
                    layer: self.layers.key(Origin::Author, 0, declared.important),
                    specificity: Specificity::ZERO,
                    order: usize::MAX,
                },
                Origin::Author,
                declared,
            ));
        }

        // A stable sort, so two declarations with an identical key keep the
        // order they were pushed in — which for two declarations of the same
        // property inside one rule is the order the author wrote them.
        crate::sort::by_key(&mut matched, |(key, _, _)| *key);

        let shown_through = is_clipped_to_text(&matched);
        let mut gaps: Vec<&str> = Vec::new();
        let mut winners: Vec<(Longhand, usize)> = Vec::new();
        for (index, (_, _, declared)) in matched.iter().enumerate() {
            match &declared.declaration {
                crate::property::Declaration::Known(property) => {
                    if !(shown_through && is_clear_text(property)) {
                        note_winner(&mut winners, property.longhand(), index);
                    }
                }
                crate::property::Declaration::Defaulted { longhand, .. } => {
                    note_winner(&mut winners, *longhand, index);
                }
                // §12.2 applies `content` to `::before` and `::after` only, so
                // one that reached an ordinary element is a declaration that
                // legitimately does nothing. Not counted, because it is not
                // this build's gap; `pseudo_winners` is where it is read. A
                // picture would be there in place of the element
                // (`css-content-3` §1), and that is one.
                crate::property::Declaration::Content(value) => {
                    if value.has_picture() && !gaps.contains(&"content") {
                        gaps.push("content");
                        note(&mut report.unsupported, "content");
                    }
                }
                // Counted **here**, where it is known to have reached an
                // element, rather than only at parse time. A `float: left` in
                // a rule that matches nothing is not a gap this book noticed.
                // Once for the element, however many of its rules say it.
                crate::property::Declaration::Unsupported { property, .. } => {
                    if !gaps.contains(property) {
                        gaps.push(property);
                        note(&mut report.unsupported, property);
                    }
                }
                crate::property::Declaration::Unknown { property } => {
                    note_owned(&mut report.unknown, property);
                }
            }
        }

        let own = !hint_owned.is_empty() || !inline_owned.is_empty();
        let (resolved, keys): (Vec<Winner>, Vec<WinnerKey>) = winners
            .into_iter()
            .map(|(longhand, index)| resolve_rollbacks(longhand, index, &matched))
            .unzip();
        Ok((resolved, (!own).then_some(keys)))
    }
}

/// The declarations [`Element::user_agent`] states, parsed.
///
/// **Once each, before any element is styled**: a formula's elements state the
/// same few over and over, and the memo keys a winner by the declaration's
/// address, so two elements given one source are two that may share a style.
#[derive(Default)]
struct Attached {
    sources: HashMap<&'static str, Vec<Declared>>,
}

impl Attached {
    fn of<E: Element>(
        elements: &[E],
        report: &mut Report,
        budget: &mut Budget,
    ) -> Result<Attached, Refusal> {
        let mut out = Attached::default();
        for element in elements {
            for source in element.user_agent() {
                if !out.sources.contains_key(source) {
                    let declared = parse_attached(source, report, budget)?;
                    out.sources.insert(source, declared);
                }
            }
        }
        Ok(out)
    }

    fn of_source(&self, source: &str) -> &[Declared] {
        self.sources.get(source).map_or(&[], Vec::as_slice)
    }
}

/// Parses the declarations an element carries itself — its presentational
/// hints and its `style=""` — for [`Matcher::winners`].
///
/// What the parse discards and warns about goes to `report`; what it refuses
/// or does not know does not, because the walk over the element's matched
/// declarations counts each of those where it reached an element, and the
/// element is this one. Parsed straight into `report`, as both used to be,
/// a `style="filter: none"` was charged to the census twice for one element,
/// and so was every `<ol reversed>`.
fn parse_attached(
    source: &str,
    report: &mut Report,
    budget: &mut Budget,
) -> Result<Vec<Declared>, Refusal> {
    let mut parsed = Report::default();
    let declared = crate::parse_inline(source, &mut parsed, budget)?;
    parsed.unsupported.clear();
    parsed.unknown.clear();
    report.absorb(parsed);
    Ok(declared)
}

/// Whether what matched an element, sorted, asks for its background to be
/// clipped to its text: `css-backgrounds-4`'s `background-clip: text`, by
/// itself or in the shorthand, which this build reads and does not do.
///
/// The background is seen through letters whose colour is clear, so that
/// `color: transparent` beside it is the other half of one request. Of a build
/// that honoured the colour alone the text would be gone; both are refused
/// together ([`is_clear_text`]), and the text has the colour it has without
/// them.
fn is_clipped_to_text(matched: &[(CascadeKey, Origin, &Declared)]) -> bool {
    let mut declared = matched.iter().rev().map(|(_, _, d)| &d.declaration);
    let clip = declared.find_map(|declaration| match declaration {
        Declaration::Unsupported {
            property: "background" | "background-clip",
            value,
        } => Some(value),
        _ => None,
    });
    clip.is_some_and(|value| {
        value
            .split(|c: char| c == ',' || c.is_whitespace())
            .any(|word| word.eq_ignore_ascii_case("text"))
    })
}

/// Whether a declaration makes text clear: a `color` with no alpha, as
/// `transparent` has none.
fn is_clear_text(property: &Property) -> bool {
    matches!(property, Property::Color(color) if color.a == 0)
}

/// Records that `index` is the strongest declaration seen so far for
/// `longhand`.
fn note_winner(winners: &mut Vec<(Longhand, usize)>, longhand: Longhand, index: usize) {
    match winners.iter_mut().find(|(l, _)| *l == longhand) {
        Some(slot) => slot.1 = index,
        None => winners.push((longhand, index)),
    }
}

/// §7.1's two rollback keywords, resolved against the declarations that lost.
///
/// A `revert` **is** the cascaded value -- it beat everything else -- and what
/// it means is *compute this property as though a whole cascade origin had said
/// nothing about it*. So the answer is the winner of what is left after that
/// origin is removed, which is why this runs here, over the sorted list, and
/// not in `apply`: by the time a style is being written the losers are gone.
///
/// The two differ in what they remove, and this is the distinction that makes
/// them two keywords:
///
/// * `revert` removes **its own origin and every origin above it**. An author
///   `revert` leaves the user and user-agent declarations, which is §7.1's
///   "as if no author-level rules were specified".
/// * `revert-layer` removes **only what sorts at or above it inside its own
///   cascade level** -- the same origin and importance, at its layer or a later
///   one. Everything in an earlier layer of that level survives, and so does
///   every lower level, which is what makes an unlayered `revert-layer` roll
///   back to the previous origin rather than to nothing.
///
/// Rollbacks chain: the declaration a `revert` lands on may itself be one.
/// Each step strictly shrinks the candidate set, so the loop ends; the bound is
/// the list length and it is written down rather than assumed.
///
/// When nothing is left the property is `unset`, which §7.1 gives as the
/// meaning of a `revert` with no origin beneath it.
fn resolve_rollbacks(
    longhand: Longhand,
    from: usize,
    matched: &[(CascadeKey, Origin, &Declared)],
) -> (Winner, WinnerKey) {
    let default = |keyword: Defaulting| {
        (
            Winner::Default(longhand, keyword),
            WinnerKey::Default(longhand, defaulting_number(keyword)),
        )
    };
    let mut at = from;
    for _ in 0..=matched.len() {
        let (key, origin, declared) = &matched[at];
        let keyword = match &declared.declaration {
            crate::property::Declaration::Known(property) => {
                let address = core::ptr::from_ref::<Declared>(declared) as usize;
                return (
                    Winner::Value(property.clone()),
                    WinnerKey::Declared(address),
                );
            }
            crate::property::Declaration::Defaulted { keyword, .. } => *keyword,
            // Nothing else can be a winner: `note_winner` is only reached from
            // the two arms above.
            _ => return default(Defaulting::Unset),
        };
        let (rank, layer, origin) = (key.rank, key.layer, *origin);
        match keyword {
            Defaulting::Inherit | Defaulting::Initial | Defaulting::Unset => {
                return default(keyword)
            }
            Defaulting::Revert => {
                match strongest_below(longhand, &matched[..at], |_, other, _| other < origin) {
                    Some(next) => at = next,
                    None => return default(Defaulting::Unset),
                }
            }
            Defaulting::RevertLayer => {
                let keep = |key: &CascadeKey, other: Origin, _: &Declared| {
                    if other != origin {
                        return other < origin;
                    }
                    key.rank < rank || (key.rank == rank && key.layer < layer)
                };
                match strongest_below(longhand, &matched[..at], keep) {
                    Some(next) => at = next,
                    None => return default(Defaulting::Unset),
                }
            }
        }
    }
    default(Defaulting::Unset)
}

/// What decided one winner, for the cascade's memo: the declaration whose
/// value won, by its address in its sheet — the sheets are borrowed for the
/// whole cascade, so one address is one declaration — or a defaulting keyword
/// on a longhand, which a declaration anywhere would apply alike.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum WinnerKey {
    /// The declaration's address.
    Declared(usize),
    /// A keyword's number ([`defaulting_number`]), on a longhand.
    Default(Longhand, u8),
}

/// §7.1's keywords, numbered for a [`WinnerKey`].
fn defaulting_number(keyword: Defaulting) -> u8 {
    match keyword {
        Defaulting::Inherit => 0,
        Defaulting::Initial => 1,
        Defaulting::Unset => 2,
        Defaulting::Revert => 3,
        Defaulting::RevertLayer => 4,
    }
}

/// The strongest declaration for `longhand` among `earlier` that `keep` admits.
///
/// `earlier` is the already-sorted prefix, weakest first, so the last match is
/// the strongest one.
fn strongest_below(
    longhand: Longhand,
    earlier: &[(CascadeKey, Origin, &Declared)],
    keep: impl Fn(&CascadeKey, Origin, &Declared) -> bool,
) -> Option<usize> {
    earlier
        .iter()
        .enumerate()
        .rev()
        .find_map(|(i, (key, origin, declared))| {
            let names = match &declared.declaration {
                crate::property::Declaration::Known(property) => property.longhand() == longhand,
                crate::property::Declaration::Defaulted { longhand: l, .. } => *l == longhand,
                _ => false,
            };
            (names && keep(key, *origin, declared)).then_some(i)
        })
}

fn note(counts: &mut Vec<(&'static str, usize)>, name: &'static str) {
    match counts.iter_mut().find(|(n, _)| *n == name) {
        Some(slot) => slot.1 += 1,
        None => counts.push((name, 1)),
    }
}

fn note_owned(counts: &mut Vec<(String, usize)>, name: &str) {
    match counts.iter_mut().find(|(n, _)| n == name) {
        Some(slot) => slot.1 += 1,
        None => counts.push((name.to_string(), 1)),
    }
}

/// The lazy alternative to the single pass, **for comparison only**.
///
/// It computes one element's style by recomputing every ancestor's from
/// scratch, which is what "resolve inheritance on demand" means once relative
/// units are in play: an `em` needs the parent's computed `font-size`, and that
/// needs the grandparent's, and so on to the root. The answer is the same and
/// the cost is **quadratic in tree depth** — a chain of 256 elements does 32 896
/// element-styles instead of 256.
///
/// It exists so `a_lazy_resolution_and_the_single_pass_agree` can assert the
/// two agree, which is what makes the choice between them a performance
/// decision rather than a correctness one. Nothing ships through here.
#[cfg(test)]
pub(crate) fn resolve_lazily<E: Element>(
    sheets: &[Sheet<'_>],
    elements: &[E],
    at: usize,
    budget: &mut Budget,
) -> Result<ComputedStyle, Refusal> {
    let matcher = Matcher::build(sheets);
    let mut report = Report::default();
    lazily(&matcher, elements, at, &mut report, budget)
}

#[cfg(test)]
fn lazily<E: Element>(
    matcher: &Matcher<'_>,
    elements: &[E],
    at: usize,
    report: &mut Report,
    budget: &mut Budget,
) -> Result<ComputedStyle, Refusal> {
    let parent_style = match elements[at].parent() {
        Some(parent) => lazily(matcher, elements, parent, report, budget)?,
        None => ComputedStyle::initial(),
    };
    let mut style = match elements[at].parent() {
        Some(_) => ComputedStyle::inherit_from(&parent_style),
        None => ComputedStyle::initial(),
    };
    let root_font_size = {
        let mut root = at;
        while let Some(parent) = elements[root].parent() {
            root = parent;
        }
        if root == at {
            // The root's own `rem` is relative to its own computed size, which
            // is not known until it is computed — the initial value, which is
            // what a browser uses in the same situation.
            INITIAL_FONT_SIZE
        } else {
            lazily(matcher, elements, root, report, budget)?.font_size
        }
    };
    let attached = Attached::of(elements, report, budget)?;
    let (winners, _) = matcher.winners(elements, at, &attached, report, budget)?;
    let initial = ComputedStyle::initial();
    apply_winners(
        &winners,
        &mut style,
        &parent_style,
        &initial,
        root_font_size,
    );
    // The content language on demand too: the nearest declaration up the
    // tree, walked rather than inherited, which is the same answer.
    let mut speaker = Some(at);
    style.language = None;
    while let Some(element) = speaker {
        if let Some(tag) = elements[element].language() {
            style.language = Language::new(tag);
            break;
        }
        speaker = elements[element].parent();
    }
    Ok(style)
}

/// Copies one property's **computed** value from one style into another.
///
/// This is what §7.1's defaulting keywords do once the cascade has decided
/// which style to take the value from: `inherit` reads the parent's, `initial`
/// reads the initial style's, and `unset` reads whichever of the two
/// [`Longhand::inherited`] names.
///
/// Computed to computed, never specified to computed. `font-size: inherit`
/// takes the parent's **resolved pixels**: turning that back into a
/// `SpecifiedFontSize` would re-resolve `em` against the wrong element, and no
/// specified value can express "whatever the parent computed" at all.
///
/// Exhaustive over [`Longhand`], so a property cannot be added that defaulting
/// silently skips.
fn copy_computed(longhand: Longhand, from: &ComputedStyle, into: &mut ComputedStyle) {
    match longhand {
        Longhand::Color => into.color = from.color,
        // The one field that is not `Copy`, and therefore the one clone.
        Longhand::FontFamily => into.font_family.clone_from(&from.font_family),
        Longhand::FontSize => into.font_size = from.font_size,
        Longhand::FontStyle => into.font_style = from.font_style,
        Longhand::FontVariant => into.font_variant = from.font_variant,
        Longhand::FontWeight => into.font_weight = from.font_weight,
        Longhand::LineHeight => into.line_height = from.line_height,
        Longhand::LetterSpacing => into.letter_spacing = from.letter_spacing,
        Longhand::WordSpacing => into.word_spacing = from.word_spacing,
        Longhand::TextAlign => into.text_align = from.text_align,
        Longhand::TextIndent => into.text_indent = from.text_indent,
        Longhand::TextDecoration => into.text_decoration = from.text_decoration,
        Longhand::TextShadow => into.text_shadow = from.text_shadow.clone(),
        Longhand::BoxShadow => into.box_shadow = from.box_shadow.clone(),
        Longhand::TextTransform => into.text_transform = from.text_transform,
        Longhand::TextJustify => into.text_justify = from.text_justify,
        Longhand::ColorScheme => into.color_scheme = from.color_scheme,
        Longhand::FontKerning => into.font_kerning = from.font_kerning,
        Longhand::MathStyle => into.math_style = from.math_style,
        Longhand::MathShift => into.math_shift = from.math_shift,
        Longhand::MathDepth => into.math_depth = from.math_depth,
        Longhand::FontFeatureSettings => {
            into.font_feature_settings = from.font_feature_settings.clone();
        }
        Longhand::FontVariationSettings => {
            into.font_variation_settings = from.font_variation_settings.clone();
        }
        Longhand::FontOpticalSizing => into.font_optical_sizing = from.font_optical_sizing,
        Longhand::Direction => into.direction = from.direction,
        Longhand::UnicodeBidi => into.unicode_bidi = from.unicode_bidi,
        Longhand::Hyphens => into.hyphens = from.hyphens,
        Longhand::ImageOrientation => into.image_orientation = from.image_orientation,
        Longhand::WhiteSpace => into.white_space = from.white_space,
        Longhand::ListStyleType => into.list_style_type = from.list_style_type,
        Longhand::ListStylePosition => into.list_style_position = from.list_style_position,
        Longhand::CounterReset => into.counter_reset = from.counter_reset.clone(),
        Longhand::CounterIncrement => into.counter_increment = from.counter_increment.clone(),
        Longhand::CounterSet => into.counter_set = from.counter_set.clone(),
        Longhand::Quotes => into.quotes = from.quotes.clone(),
        Longhand::Opacity => into.opacity = from.opacity,
        Longhand::Transform => into.transform = from.transform.clone(),
        Longhand::TransformOrigin => into.transform_origin = from.transform_origin,
        Longhand::BorderTopLeftRadius => into.border_radius[0] = from.border_radius[0],
        Longhand::BorderTopRightRadius => into.border_radius[1] = from.border_radius[1],
        Longhand::BorderBottomRightRadius => into.border_radius[2] = from.border_radius[2],
        Longhand::BorderBottomLeftRadius => into.border_radius[3] = from.border_radius[3],
        Longhand::OutlineWidth => into.outline_width = from.outline_width,
        Longhand::OutlineStyle => into.outline_style = from.outline_style,
        Longhand::OutlineColor => into.outline_color = from.outline_color,
        Longhand::OutlineOffset => into.outline_offset = from.outline_offset,
        Longhand::OverflowX => into.overflow_x = from.overflow_x,
        Longhand::OverflowY => into.overflow_y = from.overflow_y,
        Longhand::Visibility => into.visibility = from.visibility,
        Longhand::Display => into.display = from.display,
        Longhand::Float => into.float = from.float,
        Longhand::Clear => into.clear = from.clear,
        Longhand::BoxSizing => into.box_sizing = from.box_sizing,
        Longhand::Width => into.width = from.width,
        Longhand::Height => into.height = from.height,
        Longhand::MarginTop => into.margin.set(Side::Top, from.margin.get(Side::Top)),
        Longhand::MarginRight => into.margin.set(Side::Right, from.margin.get(Side::Right)),
        Longhand::MarginBottom => into.margin.set(Side::Bottom, from.margin.get(Side::Bottom)),
        Longhand::MarginLeft => into.margin.set(Side::Left, from.margin.get(Side::Left)),
        Longhand::PaddingTop => into.padding.set(Side::Top, from.padding.get(Side::Top)),
        Longhand::PaddingRight => into.padding.set(Side::Right, from.padding.get(Side::Right)),
        Longhand::PaddingBottom => into
            .padding
            .set(Side::Bottom, from.padding.get(Side::Bottom)),
        Longhand::PaddingLeft => into.padding.set(Side::Left, from.padding.get(Side::Left)),
        Longhand::BorderWidthTop => into
            .border_width
            .set(Side::Top, from.border_width.get(Side::Top)),
        Longhand::BorderWidthRight => into
            .border_width
            .set(Side::Right, from.border_width.get(Side::Right)),
        Longhand::BorderWidthBottom => into
            .border_width
            .set(Side::Bottom, from.border_width.get(Side::Bottom)),
        Longhand::BorderWidthLeft => into
            .border_width
            .set(Side::Left, from.border_width.get(Side::Left)),
        Longhand::BorderStyleTop => into
            .border_style
            .set(Side::Top, from.border_style.get(Side::Top)),
        Longhand::BorderStyleRight => into
            .border_style
            .set(Side::Right, from.border_style.get(Side::Right)),
        Longhand::BorderStyleBottom => into
            .border_style
            .set(Side::Bottom, from.border_style.get(Side::Bottom)),
        Longhand::BorderStyleLeft => into
            .border_style
            .set(Side::Left, from.border_style.get(Side::Left)),
        Longhand::BorderColorTop => into
            .border_color
            .set(Side::Top, from.border_color.get(Side::Top)),
        Longhand::BorderColorRight => into
            .border_color
            .set(Side::Right, from.border_color.get(Side::Right)),
        Longhand::BorderColorBottom => into
            .border_color
            .set(Side::Bottom, from.border_color.get(Side::Bottom)),
        Longhand::BorderColorLeft => into
            .border_color
            .set(Side::Left, from.border_color.get(Side::Left)),
        Longhand::BackgroundColor => into.background_color = from.background_color,
        Longhand::BackgroundImage => into.background_image = from.background_image.clone(),
        Longhand::BackgroundRepeat => into.background_repeat = from.background_repeat,
        Longhand::BackgroundPosition => into.background_position = from.background_position,
        Longhand::BackgroundSize => into.background_size = from.background_size,
        Longhand::PageBreakBefore => into.page_break_before = from.page_break_before,
        Longhand::PageBreakAfter => into.page_break_after = from.page_break_after,
        Longhand::PageBreakInside => into.page_break_inside = from.page_break_inside,
        Longhand::Orphans => into.orphans = from.orphans,
        Longhand::Widows => into.widows = from.widows,
        Longhand::OverflowWrap => into.overflow_wrap = from.overflow_wrap,
        Longhand::LineBreak => into.line_break = from.line_break,
        Longhand::WordBreak => into.word_break = from.word_break,
        Longhand::BorderCollapse => into.border_collapse = from.border_collapse,
        Longhand::BorderSpacing => into.border_spacing = from.border_spacing,
        Longhand::TableLayout => into.table_layout = from.table_layout,
        Longhand::FlexDirection => into.flex_direction = from.flex_direction,
        Longhand::FlexWrap => into.flex_wrap = from.flex_wrap,
        Longhand::FlexGrow => into.flex_grow = from.flex_grow,
        Longhand::FlexShrink => into.flex_shrink = from.flex_shrink,
        Longhand::FlexBasis => into.flex_basis = from.flex_basis,
        Longhand::JustifyContent => into.justify_content = from.justify_content,
        Longhand::AlignItems => into.align_items = from.align_items,
        Longhand::AlignSelf => into.align_self = from.align_self,
        Longhand::AlignContent => into.align_content = from.align_content,
        Longhand::Order => into.order = from.order,
        Longhand::MinWidth => into.min_width = from.min_width,
        Longhand::MaxWidth => into.max_width = from.max_width,
        Longhand::MinHeight => into.min_height = from.min_height,
        Longhand::MaxHeight => into.max_height = from.max_height,
        Longhand::VerticalAlign => into.vertical_align = from.vertical_align,
        Longhand::Position => into.position = from.position,
        Longhand::InsetTop => into.inset.set(Side::Top, from.inset.get(Side::Top)),
        Longhand::InsetRight => into.inset.set(Side::Right, from.inset.get(Side::Right)),
        Longhand::InsetBottom => into.inset.set(Side::Bottom, from.inset.get(Side::Bottom)),
        Longhand::InsetLeft => into.inset.set(Side::Left, from.inset.get(Side::Left)),
        Longhand::ZIndex => into.z_index = from.z_index,
        Longhand::ColumnCount => into.column_count = from.column_count,
        Longhand::ColumnWidth => into.column_width = from.column_width,
        Longhand::ColumnGap => into.column_gap = from.column_gap,
        Longhand::RowGap => into.row_gap = from.row_gap,
        Longhand::ColumnRuleWidth => into.column_rule_width = from.column_rule_width,
        Longhand::ColumnRuleStyle => into.column_rule_style = from.column_rule_style,
        Longhand::ColumnRuleColor => into.column_rule_color = from.column_rule_color,
        Longhand::ColumnSpan => into.column_span = from.column_span,
        Longhand::ColumnFill => into.column_fill = from.column_fill,
        // <<< the compile-time proof's eighth arm goes here >>>
    }
}
