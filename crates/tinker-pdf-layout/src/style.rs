//! The one place a computed style is read, and the compile-time device that
//! keeps it that way.
//!
//! # A property that cascades and is never laid out
//!
//! Gap 31's decision 5 makes a property a parser variant only when a consumer
//! exists, and `tinker-pdf-css` enforces it with three exhaustive `match`es:
//! adding a variant to `Property` without an arm in `cascade::apply` is
//! `error[E0004]`. That guard stops one milestone short of the page. A property
//! can be parsed, cascaded, written into `ComputedStyle` — and then read by
//! nobody, which produces exactly the failure the whole plan is organised
//! around: a book that is laid out slightly differently and looks entirely
//! fine.
//!
//! [`consume`] closes the second half. It destructures `ComputedStyle` with
//! **no `..`**, so a field added to that struct without a consumer here is
//! `error[E0027]: pattern does not mention field`. The proof is
//! `tests/uncascaded_field_does_not_build.rs`, which adds a field to the real
//! `ComputedStyle`, compiles this real module against it, and asserts the
//! **build** fails — the same shape as milestone 6's proof one crate down, and
//! possible for the same reason: `tinker-pdf-css` has an empty allow-list, so
//! it can be built by a bare `rustc` and this module linked against it.
//!
//! # Naming a field is not the same as honouring it
//!
//! `float` and `clear` were named here and not implemented until milestone 10,
//! and each **warned by name** rather than being quietly discarded or, worse,
//! mapped onto its nearest implemented neighbour. Laying a `float: left` out as
//! an ordinary block is gap 07's solid-black gradient in a stylesheet: the page
//! is plausible, the paragraph is in the wrong place, and nothing anywhere says
//! so. Both are now read by [`crate::floats`] and the two warnings are gone,
//! which is the only honest way for a warning of that kind to end.
//!
//! `font-variant` is still carried rather than honoured: it reaches the painter
//! as a value and no synthesis of small capitals happens anywhere.

use tinker_pdf_css::cascade::{ComputedStyle, Language};
use tinker_pdf_css::property::{
    AlignContent, AlignItems, AlignSelf, BackgroundPosition, BackgroundRepeat, BackgroundSize,
    BorderCollapse, BorderSpacing, BorderStyle, BoxSizing, Clear, Color, ColumnCount, ColumnFill,
    ColumnSpan, ColumnWidth, Direction, Display, FeatureSetting, FlexDirection, FlexWrap, Float,
    FontFamily, FontKerning, FontOpticalSizing, FontStyle, FontVariant, Gap, Hyphens, Image,
    ImageOrientation, Inset, JustifyContent, LengthPercentage, LineHeight, ListStylePosition,
    ListStyleType, MarginValue, MaxSize, MinSize, OutlineStyle, Overflow, OverflowWrap, PageBreak,
    PageBreakInside, Position, Radius, Shadow, Side, Sides, Size, Spacing, TableLayout, TextAlign,
    TextDecoration, TextJustify, TextTransform, UnicodeBidi, VariationSetting, VerticalAlign,
    Visibility, WhiteSpace, ZIndex,
};

use crate::metrics::FontRequest;
use crate::uax14::Tailoring;

/// Everything layout reads from one element's computed style.
///
/// It is a struct rather than a borrowed `&ComputedStyle` for one reason: the
/// borrow would let any code anywhere read any field, and then [`consume`]
/// would be a formality rather than the only door.
#[derive(Clone, Debug)]
pub struct Consumed {
    /// `display`, which decides what box is generated at all.
    pub display: Display,
    /// `visibility`. A hidden box is **laid out** and not painted, which is
    /// not `display: none` — a build that treated them alike would move
    /// everything after it.
    pub visible: bool,
    /// The font, for [`crate::metrics::Metrics`].
    pub families: Vec<FontFamily>,
    /// `font-size`, in CSS pixels, as the cascade computes it.
    pub font_size: f64,
    /// `font-style`.
    pub font_style: FontStyle,
    /// `font-weight`.
    pub font_weight: u16,
    /// `font-variant`, carried to the painter.
    pub font_variant: FontVariant,
    /// `font-kerning`, for the shaper.
    pub font_kerning: FontKerning,
    /// `font-feature-settings`, for the shaper; empty for `normal`.
    pub font_features: Vec<FeatureSetting>,
    /// `font-variation-settings`, for the provider's instance of a variable
    /// face; empty for `normal`.
    pub font_variations: Vec<VariationSetting>,
    /// `font-optical-sizing`, for the same instance.
    pub font_optical_sizing: FontOpticalSizing,
    /// `direction`: a block container's paragraphs' base direction, which
    /// side `start` aligns to and where an outside marker stands; an inline
    /// box's embedding direction.
    pub direction: Direction,
    /// `unicode-bidi`: an inline box's embedding, or a block container's
    /// `plaintext`.
    pub unicode_bidi: UnicodeBidi,
    /// `hyphens`: whether a soft hyphen is a break, and a hyphen where the
    /// line breaks at it.
    pub hyphens: Hyphens,
    /// The element's content language (`selectors-4` §6.5.1), carried by
    /// every piece of an inline formatting context [`crate::flow`] lays out:
    /// what finds a word's hyphenation table under `hyphens: auto`
    /// ([`crate::hyphenate::dictionary`]). One shared tag, eight bytes here.
    pub language: Option<Language>,
    /// `color`.
    pub color: Color,
    /// `text-decoration`.
    pub text_decoration: TextDecoration,
    /// `line-height`, resolved against this element's own font size.
    pub line_height: f64,
    /// `letter-spacing`, in points.
    pub letter_spacing: f64,
    /// `word-spacing`, in points.
    pub word_spacing: f64,
    /// `text-align`.
    pub text_align: TextAlign,
    /// `text-justify`, `css-text-3` §6.4: which of a justified line's
    /// opportunities this element's text offers — its spaces, or, under
    /// `inter-character` in a run that joins, its shaper's elongation first.
    pub text_justify: TextJustify,
    /// `text-indent`, still a percentage if that is what it was.
    pub text_indent: LengthPercentage,
    /// `white-space`.
    pub white_space: WhiteSpace,
    /// `text-transform`, `css-text-3` §2.1. Read by [`crate::case`], after
    /// white-space collapsing and before line breaking, which is §1.3's order
    /// of operations: a transformed run is **measured** as the characters it
    /// becomes, so `ß` set in capitals is two advances wide.
    pub text_transform: TextTransform,
    /// `list-style-type`, for a `display: list-item` marker that its caller
    /// did not supply the text of. See [`crate::BoxNode::marker`].
    pub list_style_type: ListStyleType,
    /// `list-style-position`, CSS 2.2 §12.5.1: whether the marker stands
    /// outside the principal box or is its first inline box.
    pub list_style_position: ListStylePosition,
    /// `box-sizing`.
    pub box_sizing: BoxSizing,
    /// What `height`, `min_height` and `max_height` are of: `box-sizing` as well, until
    /// they are the content box's ([`Consumed::take_content_heights`]).
    pub height_sizing: BoxSizing,
    /// `width`.
    pub width: Size,
    /// `height`.
    pub height: Size,
    /// `margin-*`.
    pub margin: Sides<MarginValue>,
    /// `padding-*`.
    pub padding: Sides<LengthPercentage>,
    /// `border-*-width`, already zero where the style is `none` or `hidden`.
    pub border_width: Sides<f64>,
    /// `border-*-style`.
    pub border_style: Sides<BorderStyle>,
    /// `border-*-color`.
    pub border_color: Sides<Color>,
    /// `background-color`.
    pub background_color: Color,
    /// The box's corners and outline, where it has either: `None` for the
    /// box with square corners and no outline, which is nearly every box.
    ///
    /// **Boxed, and that is a stack measurement rather than a style.** A
    /// `Consumed` lives in the frame of every recursion of
    /// `flow::Builder::block`, and the frame is what the depth cap is sized
    /// against: four radii and an outline unboxed are a hundred and seventy
    /// bytes a level, and `a_tree_of_blocks_past_the_depth_cap_is_refused_by_name`
    /// overflowed its stack the first time they were written that way.
    pub paint: Option<Box<BoxPaint>>,
    /// `overflow-x`, `css-overflow-3` §3.1, computed — so `visible` here means
    /// the other axis does not scroll either.
    pub overflow_x: Overflow,
    /// `overflow-y`.
    pub overflow_y: Overflow,
    /// `page-break-before`, CSS 2.2 §13.3.1.
    pub page_break_before: PageBreak,
    /// `page-break-after`.
    pub page_break_after: PageBreak,
    /// `page-break-inside`.
    pub page_break_inside: PageBreakInside,
    /// `orphans`, §13.3.2.
    pub orphans: u16,
    /// `widows`.
    pub widows: u16,
    /// `overflow-wrap`, `css-text-3` §5.4.
    pub overflow_wrap: OverflowWrap,
    /// `line-break` and `word-break` together, §5.1 and §5.2.
    pub tailoring: Tailoring,
    /// `float`, CSS 2.2 §9.5.1. Read by [`crate::floats`].
    pub float: Float,
    /// `clear`, §9.5.2.
    pub clear: Clear,
    /// `border-collapse`, CSS 2.2 §17.6. Read by [`crate::table`].
    pub border_collapse: BorderCollapse,
    /// `border-spacing`, §17.6.1, **already zeroed under `collapse`**.
    ///
    /// §17.6.2's first sentence is *"in this model ... the `border-spacing`
    /// property is ignored"*, and doing it here rather than at each of the four
    /// readers is `border-width`'s precedent eight fields up: the used value is
    /// resolved once, at the one door, so no reader can forget. A build that
    /// left it to the readers spaces a collapsed table exactly like a separated
    /// one everywhere it forgot, which is a table that looks fine.
    pub border_spacing: BorderSpacing,
    /// `table-layout`, §17.5.2.
    pub table_layout: TableLayout,
    /// `flex-direction`, `css-flexbox-1` §5.1. Read by [`crate::flex`].
    pub flex_direction: FlexDirection,
    /// `flex-wrap`, §5.2.
    pub flex_wrap: FlexWrap,
    /// `flex-grow`, §7.1.
    pub flex_grow: f64,
    /// `flex-shrink`, §7.1.
    pub flex_shrink: f64,
    /// `flex-basis`, §7.2.3.
    pub flex_basis: Size,
    /// `justify-content`, §8.2.
    pub justify_content: JustifyContent,
    /// `align-items`, §8.3.
    pub align_items: AlignItems,
    /// `align-self`, §8.3, still `auto` where the author wrote nothing.
    ///
    /// **Unresolved here and not there.** §8.3 makes `auto` mean *"the value of
    /// the parent's `align-items`"*, and this struct is one element's style
    /// with no parent in it -- so resolving it would mean either reading a
    /// style that is not this one or picking a default, and the default is
    /// `stretch`, which is a visible answer rather than a missing one.
    /// [`crate::flex::self_alignment`] is where the two meet.
    pub align_self: AlignSelf,
    /// `align-content`, §8.4.
    pub align_content: AlignContent,
    /// `order`, §5.4.
    pub order: i32,
    /// `min-width`, CSS 2.2 §10.4. Read by [`crate::flow`] and by
    /// [`crate::flex`], which are the two places §10.4's clamp and
    /// `css-flexbox-1` §4.5's automatic minimum meet.
    pub min_width: MinSize,
    /// `max-width`, §10.4.
    pub max_width: MaxSize,
    /// `min-height`, §10.7.
    pub min_height: MinSize,
    /// `max-height`, §10.7.
    pub max_height: MaxSize,
    /// `vertical-align`, §10.8.1 for an inline box and §17.5.4 for a table
    /// cell, **with any percentage already resolved to points**.
    ///
    /// §10.8.1 makes a percentage a percentage of *"the `line-height` of the
    /// element itself"*, and the used `line-height` is resolved eleven fields
    /// up rather than in the cascade — because `normal` is a face's answer. So
    /// the resolution belongs here, at the one door, on `border-width`'s and
    /// `border-spacing`'s precedent: no reader can forget it, and no reader
    /// needs to know that the value ever was a percentage.
    pub vertical_align: VerticalAlign,
    /// `position`, §9.3.1. Read by [`crate::flow`], which lays every box out in
    /// the normal flow and says so by name.
    pub position: Position,
    /// `top`, `right`, `bottom` and `left`, §9.3.2.
    pub inset: Sides<Inset>,
    /// `z-index`, §9.9.1.
    pub z_index: ZIndex,
    /// `column-count`, `css-multicol-1` §3.2.
    pub column_count: ColumnCount,
    /// `column-width`, §3.1.
    pub column_width: ColumnWidth,
    /// `column-gap`, `css-align-3` §8.1, **unresolved**, for
    /// [`Consumed::align_self`]'s reason two fields up.
    ///
    /// §8.1 makes `normal` mean `1em` in a multi-column container and `0`
    /// everywhere else, and a percentage a percentage of the container's own
    /// content-box size in that axis — so both halves of the value need
    /// something this struct is not: the formatting context the box turns out
    /// to establish, and a measure. [`Consumed::gap_px`] is where the two meet.
    pub column_gap: Gap,
    /// `row-gap`, §8.1, unresolved for the same reason.
    pub row_gap: Gap,
    /// `column-rule-width`, `css-multicol-1` §5.1, already zero where the style
    /// is `none` or `hidden` — §5.1's own rule and `border-width`'s twenty
    /// fields up.
    pub column_rule_width: f64,
    /// `column-rule-style`, §5.2.
    pub column_rule_style: BorderStyle,
    /// `column-rule-color`, §5.3.
    pub column_rule_color: Color,
    /// `column-span`, §6.
    pub column_span: ColumnSpan,
    /// `column-fill`, §4.
    pub column_fill: ColumnFill,
}

/// Reads a computed style, exhaustively.
///
/// **Do not add a `..` to the pattern below.** It is the whole device: without
/// it, a `ComputedStyle` field with no consumer here is a compile error, and
/// with it a property can be parsed, cascaded and silently never used.
#[must_use]
pub fn consume(style: &ComputedStyle) -> Consumed {
    let ComputedStyle {
        color,
        font_family,
        font_size,
        font_style,
        font_variant,
        font_weight,
        line_height,
        letter_spacing,
        word_spacing,
        text_align,
        text_indent,
        white_space,
        list_style_type,
        list_style_position,
        // `css-lists-3` §4's three, read by `tinker_pdf_css::counter` over the
        // whole element tree before a box tree exists — the walk a counter
        // needs is the document's and not one box's — and arriving here as
        // [`crate::BoxNode::marker`] and as `::before`/`::after` text. Named so
        // that the pattern stays exhaustive and a fourth counter property still
        // fails to build here.
        counter_reset: _,
        counter_increment: _,
        counter_set: _,
        // `css-content-3`'s `quotes`, the same walk's: the marks arrive as
        // `::before`/`::after` text.
        quotes: _,
        // `css-color-4`'s `opacity` is paint and not layout: it moves no box
        // and the painter reads it, per element, from the cascade's own tree
        // (`tinker_pdf::epub::paint::Effects`), where an element's ancestors
        // are — an inline box has no fragment of its own to carry it on.
        opacity: _,
        // `css-transforms-1` §5: a transform moves ink and no box, so the list
        // and its origin are the painter's, read from the cascade's tree with
        // the fragment the box left on each page. Layout takes the one thing
        // §2 makes it layout's: a transformed box is a containing block.
        transform,
        transform_origin: _,
        visibility,
        text_decoration,
        // `css-text-decor-3`'s `text-shadow` is paint, inherited, and drawn
        // per run: the painter reads it from the cascade's tree by each run's
        // element (`tinker_pdf::epub::paint::Effects`), as it reads `opacity`.
        text_shadow: _,
        box_shadow,
        text_transform,
        text_justify,
        // `css-color-adjust-1`'s `color-scheme` chooses a scheme for the
        // canvas and the system colours, and a printed page's is the light one
        // (`mediaqueries-5` §12.5): every value that reaches a computed style
        // is a scheme this build already draws, the dark-only lists having
        // been refused by value. It moves no box and paints nothing
        // differently, which is the whole of what it means on paper.
        color_scheme: _,
        // `css-fonts-4` §6.4 and §6.12 change which features the shaper
        // applies, so they reach the provider in the run's `FontRequest` —
        // measured with them, and drawn with them, by one shaper.
        font_kerning,
        font_feature_settings,
        // `css-fonts-4` §8.1 and §8.2 ask for an instance of a variable
        // face, so they reach the provider in the run's `FontRequest` too: a
        // run is measured, and drawn, at the instance they ask for.
        font_variation_settings,
        font_optical_sizing,
        // `css-writing-modes-3` §2: a block container's base direction and an
        // inline box's embedding, carried to the runs for the painter's
        // UAX #9, and `start` and `end` resolved against the first here.
        direction,
        unicode_bidi,
        hyphens,
        // `css-images-3` §5.1 turns a picture before anything is laid out, so a
        // replaced box arrives with its size worked out; a background's picture
        // is the painter's to fetch, and its layer says how it is shown.
        image_orientation,
        // The content language: not a property, and read all the same, so
        // that every piece of an inline formatting context carries it.
        language,
        display,
        float,
        clear,
        box_sizing,
        width,
        height,
        margin,
        padding,
        border_width,
        border_style,
        border_color,
        background_color,
        background_image,
        background_repeat,
        background_position,
        background_size,
        border_radius,
        outline_width,
        outline_style,
        outline_color,
        outline_offset,
        overflow_x,
        overflow_y,
        page_break_before,
        page_break_after,
        page_break_inside,
        orphans,
        widows,
        overflow_wrap,
        line_break,
        word_break,
        border_collapse,
        border_spacing,
        table_layout,
        flex_direction,
        flex_wrap,
        flex_grow,
        flex_shrink,
        flex_basis,
        justify_content,
        align_items,
        align_self,
        align_content,
        order,
        min_width,
        max_width,
        min_height,
        max_height,
        vertical_align,
        position,
        inset,
        z_index,
        column_count,
        column_width,
        column_gap,
        row_gap,
        column_rule_width,
        column_rule_style,
        column_rule_color,
        column_span,
        column_fill,
        // MathML Core 4.3 to 4.5. The first two are read of a formula's
        // elements, by [`crate::math`]; the depth and the scale have been
        // spent by the cascade, on `font-size: math`.
        math_style: _,
        math_shift: _,
        math_depth: _,
        math_scale: _,
        // <<< the layout proof's binding goes here >>>
    } = style;

    // `line-height: normal` is not a number the cascade could have computed:
    // `css-inline-3` leaves it to the UA, and 1.2 is the figure every browser
    // and every specification example uses. A **number** is re-multiplied by
    // this element's own font size and a **length** is already resolved, which
    // is the distinction `tinker-pdf-css` keeps in `LineHeight` and the reason
    // it is resolved here rather than there.
    let line_height = match line_height {
        LineHeight::Normal => font_size * 1.2,
        LineHeight::Number(factor) => font_size * factor,
        LineHeight::Px(px) => *px,
    };
    let spacing = |value: &Spacing| match value {
        Spacing::Normal => 0.0,
        Spacing::Px(px) => *px,
    };
    // A border whose style is `none` or `hidden` has a used width of zero
    // whatever `border-width` says (CSS 2.2 §8.5.3), and resolving it here
    // rather than at every reader is what stops `border: 4px` with no style
    // from moving the whole page four points.
    let mut used_border = Sides::all(0.0);
    for side in [Side::Top, Side::Right, Side::Bottom, Side::Left] {
        let width = match border_style.get(side) {
            BorderStyle::None | BorderStyle::Hidden => 0.0,
            _ => border_width.get(side).max(0.0),
        };
        used_border.set(side, width);
    }
    // §10.8.1: *"percentages refer to the `line-height` of the element
    // itself"*, and `line_height` above is that number. The cascade could not
    // do it — `line-height: normal` is 1.2 of a font size no CSS crate has a
    // face for — so it is done here, once, and no reader of `vertical_align`
    // has to know the value ever was a percentage.
    let vertical_align = match vertical_align {
        VerticalAlign::Length(LengthPercentage::Percent(percent)) => {
            VerticalAlign::Length(LengthPercentage::Px(line_height * percent / 100.0))
        }
        other => *other,
    };

    Consumed {
        display: *display,
        visible: *visibility == Visibility::Visible,
        families: font_family.clone(),
        font_size: *font_size,
        font_style: *font_style,
        font_weight: *font_weight,
        font_variant: *font_variant,
        font_kerning: *font_kerning,
        font_features: font_feature_settings.clone(),
        font_variations: font_variation_settings.clone(),
        font_optical_sizing: *font_optical_sizing,
        direction: *direction,
        unicode_bidi: *unicode_bidi,
        hyphens: *hyphens,
        language: language.clone(),
        color: *color,
        text_decoration: *text_decoration,
        line_height,
        letter_spacing: spacing(letter_spacing),
        word_spacing: spacing(word_spacing),
        text_align: *text_align,
        text_justify: *text_justify,
        text_indent: *text_indent,
        white_space: *white_space,
        text_transform: *text_transform,
        list_style_type: *list_style_type,
        list_style_position: *list_style_position,
        box_sizing: *box_sizing,
        height_sizing: *box_sizing,
        width: *width,
        height: *height,
        margin: *margin,
        padding: *padding,
        border_width: used_border,
        border_style: *border_style,
        border_color: *border_color,
        background_color: *background_color,
        paint: box_paint(
            border_radius,
            (outline_width, outline_style, outline_color, outline_offset),
            color,
            background_image.as_ref().map(|image| BackgroundLayer {
                image: image.clone(),
                repeat: *background_repeat,
                position: *background_position,
                area: None,
                size: *background_size,
                orientation: *image_orientation,
            }),
            box_shadow,
            !transform.is_empty(),
        ),
        overflow_x: *overflow_x,
        overflow_y: *overflow_y,
        page_break_before: *page_break_before,
        page_break_after: *page_break_after,
        page_break_inside: *page_break_inside,
        // CSS 2.2 §13.3.2 makes both *"a positive integer"*; a zero would let
        // a fragment keep no lines at all, which is not what the property
        // means, and the parser already refuses it.
        orphans: (*orphans).max(1),
        widows: (*widows).max(1),
        overflow_wrap: *overflow_wrap,
        tailoring: tailoring(*line_break, *word_break),
        float: *float,
        clear: *clear,
        border_collapse: *border_collapse,
        border_spacing: match border_collapse {
            BorderCollapse::Separate => *border_spacing,
            BorderCollapse::Collapse => BorderSpacing::ZERO,
        },
        table_layout: *table_layout,
        flex_direction: *flex_direction,
        flex_wrap: *flex_wrap,
        flex_grow: *flex_grow,
        flex_shrink: *flex_shrink,
        flex_basis: *flex_basis,
        justify_content: *justify_content,
        align_items: *align_items,
        align_self: *align_self,
        align_content: *align_content,
        order: *order,
        min_width: *min_width,
        max_width: *max_width,
        min_height: *min_height,
        max_height: *max_height,
        vertical_align,
        position: *position,
        inset: *inset,
        z_index: *z_index,
        column_count: *column_count,
        column_width: *column_width,
        column_gap: *column_gap,
        row_gap: *row_gap,
        // §5.1 defines `column-rule-width` *"as for `border-width`"*, and
        // §5.2's `column-rule-style: none` forces the used width to zero
        // exactly as CSS 2.2 §8.5.3 does for a border. Resolved at the door for
        // the same reason: a rule declared `4px` with no style would otherwise
        // move a column boundary four points in every reader that forgot.
        column_rule_width: match column_rule_style {
            BorderStyle::None | BorderStyle::Hidden => 0.0,
            _ => column_rule_width.max(0.0),
        },
        column_rule_style: *column_rule_style,
        column_rule_color: *column_rule_color,
        column_span: *column_span,
        column_fill: *column_fill,
    }
}

impl Consumed {
    /// The font this element's text is measured and drawn with.
    #[must_use]
    pub fn font(&self) -> FontRequest<'_> {
        FontRequest {
            families: &self.families,
            weight: self.font_weight,
            style: self.font_style,
            size: self.font_size,
            kerning: self.font_kerning,
            features: &self.font_features,
            variations: &self.font_variations,
            optical_sizing: self.font_optical_sizing,
            language: self.language.as_ref().map(Language::as_str),
        }
    }

    /// Whether this element generates a block-level box.
    ///
    /// A `display: table` is block-level (CSS 2.2 §9.2.1) and an *internal*
    /// table box is **not**: it is neither block-level nor inline-level, it may
    /// only appear inside a table, and it is [`crate::table`]'s to place. The
    /// two halves are separate predicates for that reason — a build that folded
    /// the internal values in here would put a stray `<td>` on a line of its
    /// own as a block, which is a page that looks entirely reasonable.
    /// **`inline-flex` is not here**: `css-flexbox-1` §3 makes it
    /// inline-level, and since October 2026 it is an atomic inline-level box
    /// as `inline-block` is — a flex container on the outside of which the
    /// line is set. It was block-level here before, laid out as a flex
    /// container on a line of its own and named `InlineFlexAsBlock`, because
    /// this build had no inline-level box that was not text.
    #[must_use]
    pub fn is_block_level(&self) -> bool {
        matches!(
            self.display,
            Display::Block | Display::ListItem | Display::Table | Display::Flex | Display::Math
        )
    }

    /// Whether this element establishes a flex formatting context,
    /// `css-flexbox-1` §3.
    #[must_use]
    pub fn is_flex(&self) -> bool {
        self.display.is_flex_container()
    }

    /// Whether this element generates a table box, CSS 2.2 §17.2.
    #[must_use]
    pub fn is_table(&self) -> bool {
        self.display == Display::Table
    }

    /// Whether this element generates one of §17.2's internal table boxes —
    /// the ones that may only appear inside a table, and that §17.2.1's rule 9
    /// wraps in an anonymous one when they do not.
    #[must_use]
    pub fn is_internal_table(&self) -> bool {
        self.display.is_internal_table()
    }

    /// Whether `transform` is anything but `none` ([`BoxPaint::transformed`]).
    #[must_use]
    pub fn transformed(&self) -> bool {
        self.paint.as_ref().is_some_and(|paint| paint.transformed)
    }

    /// Whether this box is a **scroll container**, `css-overflow-3` §3: one
    /// whose `overflow` is `hidden`, `scroll` or `auto` in either axis, and
    /// which therefore establishes a block formatting context of its own (CSS
    /// 2.2 §9.4.1) — its margins do not collapse with its children's, it
    /// contains its floats, and the floats outside it do not reach in.
    ///
    /// Not `clip`, which §3.1 says *"does not cause the element to establish a
    /// new formatting context"*: `overflow: clip` cuts the ink and nothing
    /// else.
    #[must_use]
    pub fn is_scroll_container(&self) -> bool {
        self.overflow_x.scrolls() || self.overflow_y.scrolls()
    }

    /// Whether this element generates no box at all.
    #[must_use]
    pub fn is_none(&self) -> bool {
        self.display == Display::None
    }

    /// Resolves one of the four margins against a containing-block width.
    ///
    /// A percentage margin is a percentage of the containing block's
    /// **width**, on all four sides — CSS 2.2 §8.3, and it is the rule that
    /// surprises: a `margin-top: 5%` on a wide short block is five per cent of
    /// its width, not of its height.
    #[must_use]
    pub fn margin_px(&self, side: tinker_pdf_css::property::Side, containing: f64) -> f64 {
        match self.margin.get(side) {
            MarginValue::Auto => 0.0,
            MarginValue::Length(LengthPercentage::Px(px)) => px,
            MarginValue::Length(LengthPercentage::Percent(percent)) => containing * percent / 100.0,
        }
    }

    /// `height`, `min-height` and `max-height` of the content box: less the padding and
    /// the border over and under it, where `box-sizing: border-box` states them with
    /// those (`css-sizing-3` §3.3). A padding is a percentage of `containing`.
    #[must_use]
    pub fn content_heights(&self, containing: f64) -> (Size, MinSize, MaxSize) {
        let (mut height, mut least, mut most) = (self.height, self.min_height, self.max_height);
        if self.height_sizing == BoxSizing::BorderBox {
            let edges = self.padding_px(Side::Top, containing)
                + self.padding_px(Side::Bottom, containing)
                + self.border_width.top
                + self.border_width.bottom;
            let inside = |length: &mut LengthPercentage| {
                if let LengthPercentage::Px(px) = length {
                    *px = (*px - edges).max(0.0);
                }
            };
            if let Size::Length(length) = &mut height {
                inside(length);
            }
            if let MinSize::Length(length) = &mut least {
                inside(length);
            }
            if let MaxSize::Length(length) = &mut most {
                inside(length);
            }
        }
        (height, least, most)
    }

    /// Has it state [`Consumed::content_heights`], as what lays a box out takes them.
    pub fn take_content_heights(&mut self, containing: f64) {
        (self.height, self.min_height, self.max_height) = self.content_heights(containing);
        self.height_sizing = BoxSizing::ContentBox;
    }

    /// Works out what of it is a percentage of its containing block's width, for a
    /// box that is not laid out in that width: `containing`, which the four
    /// margins and paddings are of too, the upper and lower ones among them (§8.3).
    pub fn percentages_of(&mut self, containing: f64) {
        let of = |length: &mut LengthPercentage| {
            if let LengthPercentage::Percent(percent) = *length {
                *length = LengthPercentage::Px(containing * percent / 100.0);
            }
        };
        let Sides {
            top,
            right,
            bottom,
            left,
        } = &mut self.margin;
        for margin in [top, right, bottom, left] {
            if let MarginValue::Length(length) = margin {
                of(length);
            }
        }
        let Sides {
            top,
            right,
            bottom,
            left,
        } = &mut self.padding;
        [top, right, bottom, left].into_iter().for_each(of);
        for inset in [&mut self.inset.left, &mut self.inset.right] {
            if let Inset::Length(length) = inset {
                of(length);
            }
        }
        if let Size::Length(length) = &mut self.width {
            of(length);
        }
        if let MinSize::Length(length) = &mut self.min_width {
            of(length);
        }
        if let MaxSize::Length(length) = &mut self.max_width {
            of(length);
        }
    }

    /// The same for a containing block that is as wide as what is in it asks for,
    /// `css-sizing-3` §5.2.1: a percentage of its width is nothing as a margin, a
    /// padding or a least width, and as a width or a greatest one is not stated.
    pub fn percentages_unknown(&mut self) {
        if matches!(&self.width, Size::Length(length) if is_percentage(length)) {
            self.width = Size::Auto;
        }
        if matches!(&self.max_width, MaxSize::Length(length) if is_percentage(length)) {
            self.max_width = MaxSize::None;
        }
        self.percentages_of(0.0);
    }

    /// Has it count only for how wide the flow that it is in needs to be, where that
    /// is what the flow is laid out to find: as wide as its content would be with
    /// `widest`, and as narrow as it can be without.
    ///
    /// No percentage of that width is known, one of what is in the box neither
    /// ([`Consumed::percentages_unknown`]), but that a picture is as narrow as it
    /// lets it be. An `auto` margin is nothing (§5.2), text and floats stand at the
    /// start of a line that has no end, and a word that `overflow-wrap: break-word`
    /// would break is whole (`css-text-3` §5.4).
    pub fn measured(&mut self, widest: bool, replaced: bool) {
        match replaced && !widest {
            true => self.percentages_of(0.0),
            false => self.percentages_unknown(),
        }
        if matches!(&self.flex_basis, Size::Length(length) if is_percentage(length)) {
            self.flex_basis = Size::Auto;
        }
        for gap in [&mut self.column_gap, &mut self.row_gap] {
            if matches!(gap, Gap::Length(length) if is_percentage(length)) {
                *gap = Gap::Length(LengthPercentage::ZERO);
            }
        }
        if is_percentage(&self.text_indent) {
            self.text_indent = LengthPercentage::ZERO;
        }
        for margin in [&mut self.margin.left, &mut self.margin.right] {
            if *margin == MarginValue::Auto {
                *margin = MarginValue::Length(LengthPercentage::ZERO);
            }
        }
        self.text_align = TextAlign::Left;
        if self.float != Float::None {
            self.float = Float::Left;
        }
        if self.clear != Clear::None {
            self.clear = Clear::Both;
        }
        if self.overflow_wrap == OverflowWrap::BreakWord {
            self.overflow_wrap = OverflowWrap::Normal;
        }
    }

    /// Whether this box establishes a **multi-column formatting context**,
    /// `css-multicol-1` §3.
    ///
    /// §3's own condition, which is neither property alone: a container is
    /// multi-column when `column-count` or `column-width` is anything but
    /// `auto`. `column-gap`, `column-rule-*`, `column-span` and `column-fill`
    /// declared on a box that is not one of these do nothing, which is why they
    /// are not part of the test — a book that writes `column-gap: 2em` on every
    /// `<div>` has no multi-column container in it.
    #[must_use]
    pub fn is_multicol(&self) -> bool {
        self.column_count != ColumnCount::Auto || self.column_width != ColumnWidth::Auto
    }

    /// `css-align-3` §8.1's used gap in one axis, in points.
    ///
    /// `normal` is `1em` in a multi-column container and zero everywhere else,
    /// which is §8.1's own answer and the reason [`Consumed::column_gap`] is
    /// carried unresolved: the same declaration is two different numbers
    /// depending on what the box turned out to be.
    #[must_use]
    pub fn gap_px(&self, gap: Gap, containing: f64) -> f64 {
        match gap {
            Gap::Normal => {
                if self.is_multicol() {
                    self.font_size
                } else {
                    0.0
                }
            }
            Gap::Length(LengthPercentage::Px(px)) => px.max(0.0),
            Gap::Length(LengthPercentage::Percent(percent)) => {
                (containing * percent / 100.0).max(0.0)
            }
        }
    }

    /// Resolves one of the four paddings, which cannot be negative (§8.4).
    #[must_use]
    pub fn padding_px(&self, side: tinker_pdf_css::property::Side, containing: f64) -> f64 {
        match self.padding.get(side) {
            LengthPercentage::Px(px) => px.max(0.0),
            LengthPercentage::Percent(percent) => (containing * percent / 100.0).max(0.0),
        }
    }
}

/// An outline, `css-ui-4` §5, resolved: `currentColor` is a colour by now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Outline {
    /// `outline-width`, CSS pixels.
    pub width: f64,
    /// `outline-offset`, CSS pixels, out from the border edge; negative draws
    /// inside it.
    pub offset: f64,
    /// `outline-color`.
    pub color: Color,
    /// `outline-style`, with `auto` drawn solid.
    pub style: BorderStyle,
}

/// One background image, `css-backgrounds-3` §2, as the painter draws it:
/// a `url()` still a reference, because what it resolves to is the caller's
/// container and not this crate's, or a gradient, which the painter draws
/// into the box it is given — and nothing about either moves a box.
#[derive(Clone, Debug, PartialEq)]
pub struct BackgroundLayer {
    /// `background-image`, a URL unresolved.
    pub image: Image,
    /// `background-repeat`.
    pub repeat: BackgroundRepeat,
    /// `background-position`, percentages unresolved: the positioning area
    /// they are a percentage of is a fragment's.
    pub position: BackgroundPosition,
    /// The positioning area, where it is not the padding box of the fragment
    /// that the image is painted over: what the page has of a table's column,
    /// column group or row group, whose image each cell in it has its part of
    /// (CSS 2.2 §17.5.1).
    pub area: Option<BackgroundArea>,
    /// `background-size`, likewise.
    pub size: BackgroundSize,
    /// `image-orientation`, of a picture a `url()` names.
    pub orientation: ImageOrientation,
}

/// A rectangle on a page that a background image is positioned in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BackgroundArea {
    /// The left edge.
    pub x: f64,
    /// The top edge.
    pub y: f64,
    /// How wide it is.
    pub width: f64,
    /// How high it is.
    pub height: f64,
}

/// A box's paint beyond its background colour and border:
/// `css-backgrounds-3` §2's image, §5's corners, and `css-ui-4` §5's outline.
#[derive(Clone, Debug, PartialEq)]
pub struct BoxPaint {
    /// `border-*-*-radius`, in `Corner::ALL`'s order, percentages unresolved:
    /// the box they are a percentage of is a fragment's, and a fragment is
    /// decided at pagination.
    pub radius: [Radius; 4],
    /// The outline, where one is drawn at all: `None` for `outline-style:
    /// none` or a zero width, which §5.2 makes the same.
    pub outline: Option<Outline>,
    /// The background image, where there is one.
    pub image: Option<BackgroundLayer>,
    /// `box-shadow`, `css-backgrounds-3` §7.1, first on top, each colour
    /// resolved — `currentColor` is the element's `color` by now.
    pub shadows: Vec<Shadow>,
    /// Whether `transform` is anything but `none`, `css-transforms-1` §2: the
    /// box is then the containing block of its absolutely positioned
    /// descendants, as a positioned one is, and it leaves a fragment on every
    /// page it crosses even with nothing of its own to paint, because that
    /// fragment is the reference box the painter turns its content about.
    /// Here and not on [`Consumed`] for [`Consumed::paint`]'s reason: a
    /// `Consumed` is in every recursion's frame.
    pub transformed: bool,
}

impl BoxPaint {
    /// Has nothing but the background image left of it.
    pub fn only_image(&mut self) {
        self.radius = [Radius::ZERO; 4];
        self.outline = None;
        self.shadows = Vec::new();
        self.transformed = false;
    }
}

/// `line-break` and `word-break` as UAX #14 is tailored by them, value for
/// value: the line breaker is a crate below the CSS engine and names the
/// properties' values itself, so the computed ones are converted here, at
/// the one door.
fn tailoring(
    line_break: tinker_pdf_css::property::LineBreakStrictness,
    word_break: tinker_pdf_css::property::WordBreak,
) -> Tailoring {
    use crate::uax14::{LineBreakStrictness, WordBreak};
    use tinker_pdf_css::property::{LineBreakStrictness as Css, WordBreak as CssWords};
    Tailoring {
        strictness: match line_break {
            Css::Auto => LineBreakStrictness::Auto,
            Css::Loose => LineBreakStrictness::Loose,
            Css::Normal => LineBreakStrictness::Normal,
            Css::Strict => LineBreakStrictness::Strict,
            Css::Anywhere => LineBreakStrictness::Anywhere,
        },
        word_break: match word_break {
            CssWords::Normal => WordBreak::Normal,
            CssWords::BreakAll => WordBreak::BreakAll,
            CssWords::KeepAll => WordBreak::KeepAll,
        },
    }
}

/// [`Consumed::paint`], resolved at the one door.
fn box_paint(
    radius: &[Radius; 4],
    (width, style, colour, offset): (&f64, &OutlineStyle, &Option<Color>, &f64),
    current: &Color,
    image: Option<BackgroundLayer>,
    shadows: &[Shadow],
    transformed: bool,
) -> Option<Box<BoxPaint>> {
    // §5.3: `auto` is the user agent's to draw, and a solid line is that
    // drawing here; `none` draws nothing whatever the width says, which is
    // `border-width`'s rule and is resolved at this door for its reason.
    let outline = match style {
        OutlineStyle::Border(BorderStyle::None | BorderStyle::Hidden) => None,
        _ if *width <= 0.0 => None,
        style => Some(Outline {
            width: *width,
            offset: *offset,
            // §5.4's initial `currentColor` is the element's `color`.
            color: colour.unwrap_or(*current),
            style: match style {
                OutlineStyle::Auto => BorderStyle::Solid,
                OutlineStyle::Border(style) => *style,
            },
        }),
    };
    let square = radius.iter().all(|corner| *corner == Radius::ZERO);
    if square && outline.is_none() && image.is_none() && shadows.is_empty() && !transformed {
        return None;
    }
    Some(Box::new(BoxPaint {
        radius: *radius,
        outline,
        image,
        shadows: shadows
            .iter()
            .map(|shadow| Shadow {
                color: Some(shadow.color.unwrap_or(*current)),
                ..*shadow
            })
            .collect(),
        transformed,
    }))
}

fn is_percentage(length: &LengthPercentage) -> bool {
    matches!(length, LengthPercentage::Percent(_))
}

/// CSS 2.2 §10.4's and §10.7's `min-width`/`min-height` as a used length.
///
/// `None` where the value is `auto`, which is not zero and is not the caller's
/// to guess: `css-sizing-3` §5.1 leaves `auto` to the formatting context, and
/// the two contexts in this crate answer differently — a block box's automatic
/// minimum is zero (CSS 2.2 §10.4's own initial value) and a flex item's is
/// `css-flexbox-1` §4.5's min-content size. A helper that returned zero would
/// let every flex item shrink below its longest word, and the page would look
/// like a page.
///
/// `None` also where the value is a percentage and `containing` is `None`,
/// which is §10.5's rule for a percentage against an indefinite size: it
/// behaves as `auto`.
#[must_use]
pub fn min_length(min: MinSize, containing: Option<f64>) -> Option<f64> {
    match min {
        MinSize::Auto => None,
        MinSize::Length(LengthPercentage::Px(px)) => Some(px.max(0.0)),
        MinSize::Length(LengthPercentage::Percent(percent)) => {
            containing.map(|size| (size * percent / 100.0).max(0.0))
        }
    }
}

/// The same for `max-width`/`max-height`, where `None` means `none`.
#[must_use]
pub fn max_length(max: MaxSize, containing: Option<f64>) -> Option<f64> {
    match max {
        MaxSize::None => None,
        MaxSize::Length(LengthPercentage::Px(px)) => Some(px.max(0.0)),
        MaxSize::Length(LengthPercentage::Percent(percent)) => {
            containing.map(|size| (size * percent / 100.0).max(0.0))
        }
    }
}

/// CSS 2.2 §10.4's two extra passes, as one function.
///
/// **The order is the algorithm and it is not a `clamp`.** §10.4 applies
/// `max-width` first and `min-width` second, so a `min-width` larger than the
/// `max-width` **wins** — which `f64::clamp` does not express and which
/// `min(max).max(min)` does. It is also the case `clamp` panics on, so writing
/// it this way is ruling 1 as well as §10.4.
#[must_use]
pub fn clamp_size(tentative: f64, min: Option<f64>, max: Option<f64>) -> f64 {
    let mut used = tentative;
    if let Some(max) = max {
        used = used.min(max);
    }
    if let Some(min) = min {
        used = used.max(min);
    }
    used
}
