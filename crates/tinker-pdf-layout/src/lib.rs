//! Layout: a box tree and a source of metrics in, pages of positioned
//! fragments out.
//!
//! Feature documentation: `docs/features/epub.md`.
//!
//! **The tenth leaf.** Ruling 8's August 2026 amendment makes the test of a
//! leaf the definition rather than the list: *a leaf is any crate that takes
//! bytes and plain parameters and returns bytes and values, whatever the list
//! says.* A tree of plain structs is plain parameters. Nothing below knows what
//! a PDF, a page object, an EPUB, an XHTML element or a font file is: the
//! element tree lives in the facade, and measurement arrives through
//! [`metrics::Metrics`], five methods wide.
//!
//! # The seven things worth knowing before reading further
//!
//! **Margin collapsing has three cases and they are not one rule.** Adjacent
//! siblings is the one everybody implements. Parent-and-first-child and a box
//! whose own margins collapse *through* it are where implementations quietly
//! differ, and every one of the three moves every block on every page after it.
//! [`flow`] implements all three with one accumulator, and each is asserted on
//! its own.
//!
//! **Line breaking is UAX #14 over the vendored UCD, checked against Unicode's
//! own 19 338-case conformance file.** A breaker that splits at spaces passes
//! every English test ever written. See [`uax14`]. And no line breaks inside a
//! typographic character unit, UAX #29's extended grapheme cluster, checked
//! against its own 766-case file: see [`grapheme`]. Both, and the character
//! properties they read, are `tinker-pdf-unicode`'s, re-exported here.
//!
//! **White-space processing is `css-text-3` §4.1.1 *and* §4.1.2**, and the two
//! run at different times over different things. See [`text`].
//!
//! **Where a page break is *permitted* is a different question from where one
//! is *preferred*.** CSS 2.2 §13.3.3's rules A to D say where one may happen at
//! all, and a fragmenter that implements only the second question breaks inside
//! things it must not. See [`fragment`].
//!
//! **A float is not in the column, and reading order stops being emission
//! order the moment one exists.** CSS 2.2 §9.5.1 is nine constraints on where a
//! float goes and they are a set: an implementation that satisfies eight lays
//! most pages out correctly and fails only where the ninth binds. Each is its
//! own step in [`floats`] with its own fixture. And because a float is laid out
//! where it is written and drawn where it was placed — which can be a page
//! later — every [`TextRun`] carries the position in **document order** that
//! text conservation is an ordering of. See [`floats`] and [`TextRun::order`].
//!
//! **A table's box tree is mostly not in the document.** CSS 2.2 §17.2.1
//! generates the boxes a real book leaves out — and a real book leaves out
//! `<tbody>` every time. Each of [`table`]'s nine generation steps is
//! separately omittable and each has a fixture that fails when that step alone
//! is deleted. §17.5.2.2's automatic width algorithm is **two passes** —
//! minimum and maximum content widths first, distribution second — and a
//! one-pass approximation gives a plausible table that differs only where the
//! constraint binds, which is why the two intermediates are asserted as well as
//! the answer. §17.6.2.1's conflict resolution is an *ordered* set of five
//! rules, not a preference.
//!
//! **A flex container's free space is distributed twice, by two different
//! rules, and the second distribution is a loop.** `css-flexbox-1` §9.7 grows
//! in proportion to `flex-grow` and shrinks in proportion to `flex-shrink`
//! **times the flex base size**, which is the whole reason the two are separate
//! properties and not a sign; and it freezes the items that violated a minimum
//! and *redistributes* rather than clamping once. Each of §9's steps that has
//! an answer of its own is a function in [`flex`] with a fixture that fails
//! when that function alone is wrong. `order` moves the boxes and not the
//! words, so the items are laid out in document order and positioned in
//! order-modified order — [`TextRun::order`]'s third customer.
//!
//! **A computed property with no consumer here does not compile.**
//! [`style::consume`] destructures `ComputedStyle` with no `..`, which is gap
//! 31's decision 5 carried one milestone further than the crate that invented
//! it: `tinker-pdf-css` makes a property that is parsed and never *cascaded*
//! fail to build, and this makes one that is cascaded and never *laid out* fail
//! to build.
//!
//! # Using it
//!
//! ```
//! use tinker_pdf_css::cascade::ComputedStyle;
//! use tinker_pdf_css::property::Display;
//! use tinker_pdf_layout::metrics::FixedPitch;
//! use tinker_pdf_layout::{layout, BoxNode, CellSpan, Content, Limits, Options};
//!
//! let mut style = ComputedStyle::initial();
//! style.display = Display::Block;
//! let mut text = ComputedStyle::initial();
//! text.font_size = 12.0;
//!
//! let tree = BoxNode {
//!     style,
//!     content: Content::Children(vec![BoxNode {
//!         style: text,
//!         content: Content::Text("the sea, the sea".into()),
//!         anchor: None,
//!         span: CellSpan::ONE,
//!         marker: None,
//!     }]),
//!     anchor: None,
//!     span: CellSpan::ONE,
//!     marker: None,
//! };
//! let laid = layout(
//!     &tree,
//!     &FixedPitch::COURIER,
//!     &Options::new(432.0, 648.0),
//!     &Limits::DEFAULT,
//! )?;
//! assert_eq!(laid.pages.len(), 1);
//! assert_eq!(laid.text(), "the sea, the sea");
//! # Ok::<(), tinker_pdf_layout::Refusal>(())
//! ```

#![forbid(unsafe_code)]

pub mod case;
pub mod flex;
pub mod floats;
pub mod flow;
pub mod fragment;
pub use tinker_pdf_unicode::grapheme;
pub mod hyphenate;
pub mod limits;
pub mod math;
pub mod metrics;
pub mod part;
mod position;
mod sort;
pub mod style;
pub use style::{BackgroundArea, BackgroundLayer, Outline};
pub mod table;
pub mod text;
pub use tinker_pdf_unicode::{uax14, unicode};

#[cfg(test)]
mod tests;

use std::fmt;
use std::sync::Arc;

use tinker_pdf_css::cascade::{ComputedStyle, Language};
use tinker_pdf_css::property::{
    BorderStyle, Color, FeatureSetting, FontFamily, FontKerning, FontOpticalSizing, FontStyle,
    FontVariant, Sides, TextDecoration, VariationSetting,
};

/// One node of the tree layout is given.
///
/// Plain structs, in document order, owning their children — which is what
/// keeps this crate off the facade's element tree and off `tinker-pdf-xml`.
/// The style is the **computed** one: everything to do with selectors,
/// specificity and inheritance happened in `tinker-pdf-css` and none of it is
/// visible from here.
#[derive(Clone, Debug)]
pub struct BoxNode {
    /// The element's computed style.
    pub style: ComputedStyle,
    /// What is inside it.
    pub content: Content,
    /// An opaque tag the caller chose, carried unchanged to every
    /// [`TextRun`] this node's text produced.
    ///
    /// **It exists because fragmentation destroys the caller's ability to work
    /// this out for itself.** A caller that knows which element an `<a href>`
    /// is cannot find the rectangle it ended up occupying: the text was
    /// collapsed, re-split at UAX #14 opportunities, distributed over line
    /// boxes and then over pages, and the only thing that survives the walk is
    /// what this crate carries. A caller that instead searched the output for
    /// the anchor's text would find the wrong copy the first time a book used
    /// the same words twice.
    ///
    /// This crate never reads it, never compares two of them and never invents
    /// one — a `u32` rather than a type, so nothing here can acquire an
    /// opinion about what a tag means.
    pub anchor: Option<u32>,
    /// How many grid slots this node takes when it is a table cell, CSS 2.2
    /// §17.5.
    ///
    /// **It is not a style and it could not have been.** `colspan` and
    /// `rowspan` are HTML attributes with no CSS property behind them: there is
    /// nothing in any stylesheet that sets them, so the cascade cannot carry
    /// them and [`style::consume`]'s compile-time device — which is about
    /// *computed styles* — has nothing to say about them. A caller that knows
    /// what a `<td colspan>` is puts the number here; a caller that does not
    /// leaves [`CellSpan::ONE`] and gets a grid.
    ///
    /// Ignored on every node that is not a `display: table-cell`, which is what
    /// HTML says of the attributes themselves.
    pub span: CellSpan,
    /// A `display: list-item`'s marker text, where the caller has it.
    ///
    /// **The number is a counter and a counter is not this crate's to keep.**
    /// `css-lists-3` §4 makes a list item's number its `list-item` counter, and
    /// a counter is a walk of the whole document in tree order — reset by an
    /// `<ol start>`, set by an `<li value>`, carried through every element that
    /// generated a box. A caller with a cascade has done that walk
    /// (`tinker_pdf_css::cascade::StyleTree::marker`) and puts the text here,
    /// already in its counter style and with its `.` suffix.
    ///
    /// `None` on a list item is a caller with no counters, and gets CSS 2.2
    /// §12.5's older model: the item's position among its list-item siblings,
    /// counted here, in [`crate::flow::marker_text`]'s style — which is also
    /// what [`BoxNode::text`], [`BoxNode::element`] and [`BoxNode::replaced`]
    /// leave it at. Ignored on a node that is not a list item.
    pub marker: Option<String>,
}

/// How many grid slots a table cell takes, CSS 2.2 §17.5.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellSpan {
    /// `colspan`. Zero is not a span and is read as one, which is what HTML
    /// says of `colspan="0"`.
    pub columns: u32,
    /// `rowspan`. **Zero means *to the end of this row group***, which is
    /// HTML's own reading of `rowspan="0"` and the one case where zero is a
    /// value rather than a mistake — so it survives here rather than being
    /// clamped at the door, where the row group it refers to is not known yet.
    pub rows: u32,
}

impl CellSpan {
    /// One slot, which is every cell that does not say otherwise.
    pub const ONE: Self = Self {
        columns: 1,
        rows: 1,
    };
}

impl Default for CellSpan {
    /// [`CellSpan::ONE`], and **not** `columns: 0, rows: 0`. A `#[derive]`
    /// would have given the second, which is a cell that occupies nothing.
    fn default() -> Self {
        Self::ONE
    }
}

/// What a node holds.
#[derive(Clone, Debug)]
pub enum Content {
    /// Child nodes, in document order.
    Children(Vec<BoxNode>),
    /// A run of text, as the source wrote it — **before** `css-text-3` §4.1.1's
    /// collapsing, which is this crate's to do and not the caller's. A caller
    /// that collapsed first would have thrown away the distinction between a
    /// preserved newline and a collapsible one before `white-space` was
    /// consulted.
    Text(String),
    /// A **replaced** element, CSS 2.2 §3.1: *"an element whose content is
    /// outside the scope of the CSS formatting model"* — a picture, and nothing
    /// else in this build.
    ///
    /// The payload is everything the formatting model is allowed to know about
    /// that content: the size the source itself has. What the picture *is*
    /// stays with the caller, reached through [`BoxNode::anchor`], and that is
    /// ruling 8 rather than a convenience — this crate holds no decoder, no
    /// container and no idea what a JPEG is, and a variant carrying bytes would
    /// have put all three here.
    Replaced(Intrinsic),
    /// A formula: a `<math>` element, or another MathML element that stands in
    /// a box of its own, laid out by [`math`] and set as one thing.
    ///
    /// For a node whose `display` is one of MathML Core's two: on a line of its
    /// own under `Display::Math`, in a line of text under `Display::InlineMath`.
    /// The formula's root repeats the node's style and tag, and the box itself,
    /// its margins, border, padding and width, is the node's.
    ///
    /// **Shared**, so that the copies this crate makes of a node — a table's
    /// anonymous boxes among them — are the same formula, which is laid out
    /// once however many times the box round it is.
    Math(Arc<math::MathNode>),
}

/// What a replaced element's own source says about its size, `css-images-3` §4.
///
/// Three fields and not two, because the specification's sizing cascade
/// distinguishes all three and the distinctions are load-bearing: CSS 2.2
/// §10.3.2 has a case for *"no intrinsic width, but ... an intrinsic height and
/// intrinsic ratio"* that a build deriving the ratio from the dimensions could
/// never reach, and `css-images-3` §4.1 makes an SVG with a `viewBox` and
/// percentage dimensions exactly that shape. This build's only producer is a
/// raster, where [`Intrinsic::raster`] fills all three from one pair of numbers
/// — but the cascade is written against the general case, so the general case
/// is what the type can express.
///
/// Every length is in CSS pixels, which is the unit the whole crate measures in.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Intrinsic {
    /// The intrinsic width, where the source has one.
    pub width: Option<f64>,
    /// The intrinsic height, where the source has one.
    pub height: Option<f64>,
    /// The intrinsic aspect ratio, as width divided by height.
    pub ratio: Option<f64>,
}

impl Intrinsic {
    /// A source that states nothing about its own size.
    ///
    /// CSS 2.2 §10.3.2's and §10.6.2's last cases are written for exactly this
    /// and give it 300 by 150 pixels. **No EPUB `<img>` reaches it**: the
    /// facade makes an element replaced only once it has the picture's
    /// dimensions, because HTML §4.8.4.4 makes an `<img>` a replaced element
    /// *"only when the image is available"*. It is reachable from this crate's
    /// own API, which is what its fixtures use.
    pub const NONE: Self = Self {
        width: None,
        height: None,
        ratio: None,
    };

    /// A raster's dimensions: a width, a height and the ratio between them.
    ///
    /// A degenerate side — zero or not finite — yields [`Intrinsic::NONE`]
    /// rather than a ratio of zero or of infinity, because every one of
    /// §10.3.2's ratio cases multiplies by it.
    #[must_use]
    pub fn raster(width: f64, height: f64) -> Self {
        if !(width.is_finite() && height.is_finite()) || width <= 0.0 || height <= 0.0 {
            return Self::NONE;
        }
        Self {
            width: Some(width),
            height: Some(height),
            ratio: Some(width / height),
        }
    }
}

impl BoxNode {
    /// A text node with a given style, which is what most of a book is.
    #[must_use]
    pub fn text(style: ComputedStyle, text: impl Into<String>) -> Self {
        Self {
            style,
            content: Content::Text(text.into()),
            anchor: None,
            span: CellSpan::ONE,
            marker: None,
        }
    }

    /// A node with children.
    #[must_use]
    pub fn element(style: ComputedStyle, children: Vec<BoxNode>) -> Self {
        Self {
            style,
            content: Content::Children(children),
            anchor: None,
            span: CellSpan::ONE,
            marker: None,
        }
    }

    /// A replaced element — a picture — with whatever its source says about its
    /// own size.
    ///
    /// Tag it with [`BoxNode::with_anchor`]: every [`ReplacedFragment`] this
    /// node produces carries that tag and **nothing else**, so a caller with no
    /// anchor on it gets a box on the page it cannot put a picture in.
    #[must_use]
    pub fn replaced(style: ComputedStyle, intrinsic: Intrinsic) -> Self {
        Self {
            style,
            content: Content::Replaced(intrinsic),
            anchor: None,
            span: CellSpan::ONE,
            marker: None,
        }
    }

    /// A formula, in the box its root's own style describes, under its root's
    /// tag.
    #[must_use]
    pub fn math(formula: math::MathNode) -> Self {
        Self {
            style: formula.style().clone(),
            anchor: formula.anchor(),
            content: Content::Math(Arc::new(formula)),
            span: CellSpan::ONE,
            marker: None,
        }
    }

    /// The same node, tagged. See [`BoxNode::anchor`].
    #[must_use]
    pub fn with_anchor(mut self, anchor: u32) -> Self {
        self.anchor = Some(anchor);
        self
    }

    /// The same node, spanning slots. See [`BoxNode::span`].
    #[must_use]
    pub fn with_span(mut self, columns: u32, rows: u32) -> Self {
        self.span = CellSpan { columns, rows };
        self
    }

    /// Every character of text under this node, in document order.
    ///
    /// The source side of text conservation, and it deliberately includes text
    /// under a `display: none` — the caller compares against the *spine*, and
    /// what this crate did with a subtree is exactly what is being checked.
    #[must_use]
    pub fn source_text(&self) -> String {
        let mut out = String::new();
        self.collect_text(&mut out);
        out
    }

    fn collect_text(&self, out: &mut String) {
        match &self.content {
            Content::Text(text) => out.push_str(text),
            Content::Children(children) => {
                for child in children {
                    child.collect_text(out);
                }
            }
            // A picture contributes no characters to either side of the
            // conservation comparison, which is the whole reason `<img alt>` is
            // not laid out: `alt` is an attribute, the spine's text does not
            // contain it, and setting it would be one page character per image
            // that no source text answers.
            Content::Replaced(_) => {}
            Content::Math(formula) => formula.collect_text(out),
        }
    }
}

/// The page box layout fills, in points.
///
/// This is the **content area** of a page and not the page itself: page
/// margins are the caller's, because a reading system's margins are a
/// presentation choice and this crate has no opinion about them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Options {
    /// The width available to the flow.
    pub width: f64,
    /// The height available to the flow.
    pub height: f64,
    /// Whether the flow is **cut** at [`Options::height`] at all.
    ///
    /// `true` for a book that is paginated, which is the ordinary case and what
    /// [`Options::new`] gives.
    ///
    /// `false` for a flow that is one page however tall its content comes to,
    /// which is not a convenience: EPUB RS 3.3 §8.1 makes a pre-paginated
    /// content document *"exactly one page per spine itemref"* and §8.1.2 makes
    /// the viewport the initial containing block, **clipping** what falls
    /// outside it. Those are two different sentences about the same box, and a
    /// caller that expressed the second by paginating at the viewport and
    /// dropping the pages after the first gets a third thing: content that
    /// overflows by a hair is not clipped, it is moved to a page that then does
    /// not exist. An inline picture in a viewport sized to the picture
    /// overflows by exactly the strut's descender, CSS 2.2 §10.8.1, which is
    /// how this was found.
    ///
    /// [`Options::height`] still means what it means — §10.1's initial
    /// containing block, which a `position: absolute; bottom: 0` box is placed
    /// against — so the two questions stay separate.
    pub paginate: bool,
    /// Whether each page says where its boxes and its lines are
    /// ([`Page::frames`]), whatever of them is painted.
    ///
    /// `false` as [`Options::new`] makes it: a painter needs what is painted.
    /// A caller that asks how far its content reaches, or where on a page an
    /// element of it is, needs the rest.
    pub framed: bool,
    /// How paragraphs are broken into lines.
    pub line_breaking: LineBreaking,
    /// Whether marks at the two ends of a line, and letters whose sides are hollow, are a
    /// little past the edges of their column, which so looks straighter than one whose edges
    /// they are flush with (`docs/design/epub-layout.md` has how much each is); and how far
    /// past the edges of the page's own box they may be, which is the margin beside it.
    ///
    /// `None` as [`Options::new`] makes it: every line is between its edges.
    pub optical_margins: Option<f64>,
}

/// How a paragraph is broken into lines.
///
/// ```
/// use tinker_pdf_css::cascade::ComputedStyle;
/// use tinker_pdf_layout::metrics::FixedPitch;
/// use tinker_pdf_layout::{layout, BoxNode, Limits, LineBreaking, Options};
///
/// // The lines of a paragraph with room for six letters, each of eight pixels.
/// let text = BoxNode::text(ComputedStyle::initial(), "aaa bb cc ddddd");
/// let pitch = FixedPitch { advance: 0.5, ascent: 0.8, descent: 0.2 };
/// let lines = |line_breaking: LineBreaking| {
///     let options = Options { line_breaking, ..Options::new(48.0, 800.0) };
///     let laid = layout(&text, &pitch, &options, &Limits::DEFAULT);
///     laid.map(|laid| Vec::from_iter(laid.pages[0].runs.iter().map(|run| run.text.clone())))
/// };
/// assert_eq!(lines(LineBreaking::Greedy)?, ["aaa bb", "cc", "ddddd"]);
/// assert_eq!(lines(LineBreaking::Optimal)?, ["aaa", "bb cc", "ddddd"]);
/// # Ok::<(), tinker_pdf_layout::Refusal>(())
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum LineBreaking {
    /// Line by line, each with as much as it has room for.
    #[default]
    Greedy,
    /// All of its lines at once, so that they are as evenly filled as they can be: the least
    /// total demerits of all the ways to break it (`docs/design/epub-layout.md`).
    Optimal,
}

impl Options {
    /// A page of the given content size, cut into pages at its height.
    #[must_use]
    pub fn new(width: f64, height: f64) -> Self {
        Self {
            width,
            height,
            paginate: true,
            framed: false,
            line_breaking: LineBreaking::Greedy,
            optical_margins: None,
        }
    }

    /// The same box, as **one** page however tall the content is. See
    /// [`Options::paginate`].
    #[must_use]
    pub fn unpaginated(self) -> Self {
        Self {
            paginate: false,
            ..self
        }
    }

    /// The same box, each page of it saying where its boxes and its lines are.
    /// See [`Options::framed`].
    #[must_use]
    pub fn framed(self) -> Self {
        Self {
            framed: true,
            ..self
        }
    }
}

/// One page of positioned fragments.
///
/// `y` grows **downward** from the top of the page's content area, which is
/// the direction a flow runs. A PDF's user space grows upward, and the flip is
/// the caller's — done once, at synthesis, rather than by every producer here.
#[derive(Clone, Debug, Default)]
pub struct Page {
    /// Backgrounds and borders, in paint order: an ancestor before its
    /// descendants, so a child's background covers its parent's.
    pub boxes: Vec<BoxFragment>,
    /// Replaced elements' **content boxes**, in the same paint order as
    /// [`Page::boxes`] and produced by the same walk.
    ///
    /// A third list rather than a field on [`BoxFragment`], because the two
    /// answer different questions about the same box: a fragment is a border
    /// box that exists for every page a box crosses, and a picture is drawn
    /// once, whole, from the page its box began on. See
    /// [`ReplacedFragment::height`].
    pub replaced: Vec<ReplacedFragment>,
    /// Text, in **reading order**, which is what makes text conservation a
    /// comparison rather than a search; and among it, each a run of no text,
    /// the rules a formula draws ([`MathRun::Rule`]).
    pub runs: Vec<TextRun>,
    /// The overflow clips on this page, `css-overflow-3` §3.1: one per
    /// fragment of a box whose `overflow` clips **and whose content reached
    /// past its padding box** — a clip that would remove nothing is not
    /// written, so a book's `pre { overflow: auto }` around code that fits
    /// costs its page nothing.
    ///
    /// A fourth list rather than a field on what it clips, for
    /// [`Page::replaced`]'s reason: what a clip applies to is every fragment
    /// **descended** from its element, which is an element-tree question —
    /// a float, a positioned box and a table cell inside it are all clipped
    /// by it and none of them is beside it here. The caller has the tree;
    /// [`ClipFragment::anchor`] says whose clip this is.
    pub clips: Vec<ClipFragment>,
    /// The elements that have something on this page which no page has room for, and what
    /// of the page they are drawn on: a picture, a letter or a formula that is higher than a
    /// page is drawn on each that has some of it, whole and as much further up as the pages
    /// before have had of it, and is cut where the page ends.
    pub cuts: Vec<CutFragment>,
    /// The atomic inline-level boxes set on this page's lines, each with its
    /// margin box and the unit its line set for it ([`AtomicFragment`]): an
    /// empty one and one its margins set apart included, since a line places
    /// every atomic box it holds, painted or not.
    pub atomics: Vec<AtomicFragment>,
    /// Every box and every line box of this page, painted or not, and what is
    /// drawn that is neither, where the caller asked for them
    /// ([`Options::framed`]); `None` where it did not.
    pub frames: Option<Vec<FrameFragment>>,
    /// What this page has again of a table that is on more pages than one: the
    /// table's header over the first of its rows here, and its footer under the
    /// last, where those rows are on another page (`css-tables-3` §6.2). And the rest of what
    /// is higher than a page and begins on an earlier one ([`Page::cuts`]).
    ///
    /// Each is a page of its own in this page's coordinates, drawn after it, for
    /// none of it is the document's a second time: its text is not in
    /// [`Layout::text`], and a caller that looks for an element, a link or a
    /// heading finds it where the document has it, on this page's own lists. The
    /// lists here say what is drawn, in the same order as those, and have
    /// neither [`Page::frames`] nor another `repeated`.
    ///
    /// The room is made in the layout, so nothing of the page is under them, and
    /// the box that each is in is round it on this page.
    pub repeated: Vec<Page>,
}

/// Where one box, or one line box, is on a page.
///
/// What an `overflow` above it clips away whole has none, being nowhere on the
/// page, and neither has a box of no height with nothing in it, which the flow
/// has no place for, or a column of a table, whose cells have theirs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameFragment {
    /// The left edge: a box's border edge, or where the first thing on a line
    /// begins.
    pub x: f64,
    /// The top edge: a box's border edge on this page, or the line box's top.
    pub y: f64,
    /// How wide a box's border box is, or how far what is on a line reaches,
    /// which may be past the box whose line it is.
    pub width: f64,
    /// How high it is on this page.
    pub height: f64,
    /// The [`BoxNode::anchor`] of the box, or of the innermost box with one
    /// that the line is in, or of the box that something is drawn for.
    pub anchor: Option<u32>,
    /// What it is.
    pub kind: FrameKind,
}

/// What a [`FrameFragment`] is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameKind {
    /// A box, or the part of it on this page or in one column.
    Box {
        /// The same for each part of one box, and less for a box than for any
        /// that is in it: a box and the box of its `::before` have one
        /// [`BoxNode::anchor`] between them where the caller gives them one.
        order: usize,
    },
    /// A line box.
    Line,
    /// Something drawn for a box that is none itself: a rule between columns, a
    /// column's background in one of its cells, the bar of a fraction.
    Drawing,
}

/// A block box's decoration on one page.
#[derive(Clone, Debug, PartialEq)]
pub struct BoxFragment {
    /// Border-box left edge.
    pub x: f64,
    /// Border-box top edge.
    pub y: f64,
    /// Border-box width.
    pub width: f64,
    /// Border-box height on **this** page. A box that crosses a page boundary
    /// has one fragment per page and they are different heights.
    pub height: f64,
    /// `background-color`.
    pub background: Color,
    /// `border-*-width`, already zero where the style is `none`, and zero on an
    /// edge that is not the box's own but where the page cuts it.
    pub border_width: Sides<f64>,
    /// `border-*-style`.
    pub border_style: Sides<BorderStyle>,
    /// `border-*-color`.
    pub border_color: Sides<Color>,
    /// The four corners' radii in CSS pixels, `css-backgrounds-3` §5, in
    /// `Corner::ALL`'s order — each `(horizontal, vertical)` — resolved
    /// against **this fragment's** border box and scaled by §5.5's factor so
    /// no two curves on a side overlap.
    ///
    /// A fragment cut at a page boundary has **square corners on the cut
    /// edge**: `box-decoration-break: slice`, the initial value, draws the box
    /// as though unbroken and slices it, so the curves are at the box's real
    /// top and bottom and not at the page's. Percentages resolve against the
    /// fragment rather than the whole box, which is where this differs from a
    /// slice: the box's whole height is not known on the page that draws its
    /// top.
    pub radius: [(f64, f64); 4],
    /// The outline, `css-ui-4` §5: drawn outside the border edge, moving no
    /// box.
    pub outline: Option<Outline>,
    /// The background image, `css-backgrounds-3` §2, drawn over
    /// [`BoxFragment::background`] and under the border, positioned against
    /// **this fragment's** padding box for [`BoxFragment::radius`]'s reason, or
    /// in [`BackgroundLayer::area`].
    pub image: Option<BackgroundLayer>,
    /// `box-shadow`, first on top, each colour resolved: the outer ones are
    /// drawn under the background and outside the border box, the `inset`
    /// ones over the background and inside the padding box (§7.1).
    pub shadows: Vec<tinker_pdf_css::property::Shadow>,
    /// The [`BoxNode::anchor`] of the box this decorates, carried unchanged.
    ///
    /// For the painter, which applies what belongs to an **element** rather
    /// than to a box — `opacity` is the first — and needs to know whose
    /// background this is to apply it to the right one. `None` for a box
    /// nobody anchored: an anonymous one, or a column rule.
    pub anchor: Option<u32>,
}

/// One box's overflow clip on one page: its **padding box** there, which
/// `css-overflow-3` §3.1 clips to, with `css-backgrounds-3` §5.3's padding-edge
/// curves where the box has rounded corners.
///
/// An axis the box does not clip — `overflow-x: clip` beside `overflow-y:
/// visible` — is unbounded: `x` is negative infinity and `width` infinity, or
/// `y` and `height` likewise, and the caller cuts that to its page. A fragment
/// cut by a page boundary is unbounded on the cut edge too, as its border is
/// absent there: the page is that edge's clip.
#[derive(Clone, Debug, PartialEq)]
pub struct ClipFragment {
    /// The [`BoxNode::anchor`] of the clipping box. Never `None`: a box no
    /// caller anchored has no descendants the caller could find, so its clip
    /// is not reported.
    pub anchor: u32,
    /// Padding-box left edge.
    pub x: f64,
    /// Padding-box top edge on this page.
    pub y: f64,
    /// Padding-box width.
    pub width: f64,
    /// Padding-box height on this page.
    pub height: f64,
    /// The padding edge's corner radii, `(horizontal, vertical)` in
    /// `Corner::ALL`'s order: the border edge's less the border widths, never
    /// below zero (§5.3). Square on a cut edge, as [`BoxFragment::radius`] is.
    pub radius: [(f64, f64); 4],
}

/// What of a page the fragments of one element are drawn on, where one of them is higher than
/// a page ([`Page::cuts`]): nothing is of them over `y`, nor under `y` and `height`.
#[derive(Clone, Debug, PartialEq)]
pub struct CutFragment {
    /// The [`BoxNode::anchor`] that the fragments have. Never `None`: what no caller
    /// anchored is not cut.
    pub anchor: u32,
    /// The top edge on this page.
    pub y: f64,
    /// How far down that the page has some of it.
    pub height: f64,
}

/// A replaced element's content box on one page.
///
/// **The content box and not the border box**, CSS 2.2 §8.1: a picture is drawn
/// inside its padding and border, and a consumer handed the border box would
/// draw over both.
#[derive(Clone, Debug, PartialEq)]
pub struct ReplacedFragment {
    /// Content-box left edge.
    pub x: f64,
    /// Content-box top edge.
    pub y: f64,
    /// The used `width`, CSS 2.2 §10.3.2.
    pub width: f64,
    /// The used `height`, §10.6.2.
    ///
    /// **Not clipped to the page.** One fragment per picture, on the page that it
    /// is on, which has room for it if any page has: a second one on the next page
    /// would draw the picture twice. One higher than a page overflows it, and is on
    /// the pages after it as well, further up on each and cut where they end
    /// ([`Page::cuts`], [`Page::repeated`]).
    pub height: f64,
    /// The [`BoxNode::anchor`] of the node this box came from, unchanged.
    ///
    /// The only thing that says **which** picture this is. This crate never
    /// reads it; see [`BoxNode::anchor`].
    pub anchor: Option<u32>,
}

/// One atomic inline-level box on a page, CSS 2.2 §9.2.2 — an
/// `inline-block`, an `inline-flex` or a replaced element set inline — where
/// the line it is set on placed it: one unit of that line, which no run of
/// [`Page::runs`] marks.
///
/// A caller that orders a line's runs (UAX #9's L2) orders this unit with
/// them, as the line did, and moves what is set inside it — its own runs and
/// fragments, anchored inside its element — with it.
#[derive(Clone, Debug, PartialEq)]
pub struct AtomicFragment {
    /// Margin-box left edge.
    pub x: f64,
    /// Margin-box top edge.
    pub y: f64,
    /// Margin-box width: what the box takes on its line.
    pub width: f64,
    /// Margin-box height.
    pub height: f64,
    /// The [`BoxNode::anchor`] of the element, unchanged.
    pub anchor: Option<u32>,
    /// The unit its line set for it, as [`Page::runs`] holds a run: no text,
    /// unpainted and generated, at the margin box's `x` and as wide, on the
    /// line's baseline at the box's `vertical-align` shift, in the line's
    /// paragraph ([`TextRun::paragraph`]) and inside the embeddings its
    /// inline ancestors open ([`TextRun::embeddings`]), and stamped with its
    /// place in reading order ([`TextRun::order`]): after the runs set inside
    /// it and before the text that follows it.
    pub unit: TextRun,
}

/// What a justified line's shaper took of the slack offered to one run, in
/// points ([`TextRun::justified`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Justified {
    /// What the line offered this run, which the painter offers it again:
    /// the slack it had left when it did, and the share its elastic glyphs
    /// were due.
    pub offered: metrics::Offer,
    /// What the shaper took of it — more than zero, and no more than the
    /// slack offered — which the run's width includes.
    pub taken: f64,
}

/// One run of text, positioned.
#[derive(Clone, Debug, PartialEq)]
pub struct TextRun {
    /// The left edge of the run.
    pub x: f64,
    /// The **baseline**, not the top: a run's box is decided by its face and
    /// the caller draws from the baseline, so reporting the top would mean two
    /// places computing the same offset from different ascents.
    pub y: f64,
    /// How far over the baseline of its line the run's own is, in CSS pixels:
    /// what `vertical-align` moves the inline boxes that it is in by, together
    /// (CSS 2.2 §10.8.1). Less than nought for one that is lowered; and nought
    /// for a [formula's](Self::math), whose runs have places of their own.
    ///
    /// `y` has it already. It says what a caller that writes a line for others to
    /// read cannot tell from that: that the text is on the line, however far from
    /// its baseline.
    pub rise: f64,
    /// The advance width the run was measured at.
    pub width: f64,
    /// The characters, after `css-text-3` §4.1's processing.
    pub text: String,
    /// `font-size`, in CSS pixels, as the cascade computes it.
    pub font_size: f64,
    /// `font-family`, in the author's order.
    pub families: Vec<FontFamily>,
    /// `font-weight`.
    pub weight: u16,
    /// `font-style`.
    pub style: FontStyle,
    /// `font-variant`.
    pub variant: FontVariant,
    /// `font-kerning`, for the shaper the painter draws the run with.
    pub kerning: FontKerning,
    /// `font-feature-settings`, likewise; empty for `normal`.
    pub features: Vec<FeatureSetting>,
    /// `font-variation-settings`, for the instance of a variable face the
    /// painter draws the run at, as layout measured it; empty for `normal`.
    pub variations: Vec<VariationSetting>,
    /// `font-optical-sizing`, for the same instance.
    pub optical_sizing: FontOpticalSizing,
    /// The content language of the element the run's characters came from
    /// ([`style::Consumed::language`]), for the face the painter draws them
    /// in, as layout measured them ([`metrics::FontRequest::language`]).
    /// `None` where the element has no language.
    pub language: Option<Language>,
    /// The base direction of the paragraph this run is set in: its block
    /// container's `direction` (`css-writing-modes-3` §2.1), or `None` where
    /// the container's `unicode-bidi: plaintext` asks for UAX #9's P2 and P3.
    ///
    /// Carried rather than resolved, because this crate breaks lines over
    /// logical text and resolves no levels: the caller that orders a line
    /// needs the paragraph's direction to do it.
    pub paragraph_rtl: Option<bool>,
    /// Which bidi paragraph the run is part of: one block container's inline
    /// content up to a forced break of `Bidi_Class` `B` — a preserved
    /// newline, CR, NEL or U+2029, but not U+2028 LINE SEPARATOR, which ends
    /// the line and not the paragraph (`css-writing-modes-3` §2.4) — numbered
    /// from one in the order this crate sets them, across the whole layout;
    /// zero for a run set outside every paragraph, an outside list marker. What
    /// is in a `fixed` box is a paragraph of its own on each page that has it.
    ///
    /// UAX #9 resolves a **paragraph** — rules X1 to I2 — and only then
    /// breaks it into lines, so a neutral at a line's start takes its level
    /// from the strong character ending the line before. A caller that
    /// resolved each line as a paragraph of its own ordered a wrapped line
    /// differently from the same text unwrapped (review of lane 8C); this is
    /// what it gathers the paragraph's lines by, across pages as well.
    pub paragraph: usize,
    /// The explicit embeddings and isolates this run's inline ancestors open
    /// round it, outermost first (`unicode-bidi`, §2.2): what UAX #9's
    /// formatting characters would say, kept beside the text rather than in
    /// it, so that the characters a book wrote are the characters a run holds.
    ///
    /// **Shared**: every run set under the same inline boxes holds the one
    /// stack, so a line costs a pointer and not a copy of up to
    /// [`limits::MAX_EMBEDDING_DEPTH`] levels (review of lane 8C).
    pub embeddings: Arc<[Embedding]>,
    /// UAX #9's resolved level of every character of this run, once the
    /// caller that orders its line has cut it to one level; `None` as this
    /// crate makes it, since it resolves no levels.
    ///
    /// A run of neutrals — a space and a `!` at the end of a right-to-left
    /// paragraph — has no strong character to say which way it reads, and
    /// its level is the only thing that does.
    pub bidi_level: Option<u8>,
    /// The lowest level UAX #9 gives the isolate formatting characters —
    /// `LRI`, `RLI`, `FSI` and `PDI`, which [`Embedding`]s stand for —
    /// between this run and the one before it on its line, once the caller
    /// that orders the line has resolved it; `None` where no such character
    /// stands between them, and as this crate makes it.
    ///
    /// X9 keeps those characters, so L2 reverses them with the text, and one
    /// at a level below both its neighbours keeps them apart: in `<span
    /// dir="ltr">ab</span>بحم` the `PDI` at level 0 stops the level-1 word
    /// taking the level-2 `ab` with it when L2 reverses it. A run's own
    /// level cannot say that, and the characters are in no run.
    pub bidi_gap: Option<u8>,
    /// Whether the line this run is set on holds a character that reads
    /// right to left (`Bidi_Class` `R` or `AL`, or the `RLI` that opens a
    /// right-to-left isolate — not an `RLE` or `RLO`, which rule X9 removes
    /// before a reader of the page could undo what they opened), once the
    /// caller that orders the line has resolved it; `false` as this crate
    /// makes it, and for a [generated](Self::generated) run, which no reader
    /// of the page reads.
    ///
    /// A run of neutrals at a right-to-left level is drawn in that level's
    /// order on such a line, and as typed on a line that holds none: a reader
    /// of the page reads a line with no right-to-left character in the order
    /// it was drawn, and one that holds one in the order UAX #9 draws it. The
    /// run's own text and level cannot say which a run is on — `).` closing a
    /// bracketed Latin run at the end of an Arabic line is the same run as
    /// `?!` alone in a right-to-left paragraph.
    ///
    /// The caller may also leave it `false` for a run of neutrals on such a
    /// line that a reader of the page would read in the order it was drawn
    /// all the same — the EPUB writer does for two kinds, each measured (its
    /// `neutrals_drawn_as_typed`) — so that run too is drawn as typed. Set
    /// once a run is cut to one level, it is the piece's.
    pub bidi_line_rtl: bool,
    /// Whether the line breaks at a soft hyphen at this run's end, so a
    /// hyphen is drawn there (`css-text-3` §5.4, `hyphens: manual`).
    ///
    /// The run's `text` keeps the soft hyphen and gains no hyphen — the text
    /// is the book's, and every character of it is conserved — and its
    /// `width` is the text's with the hyphen set after it. A soft hyphen
    /// anywhere else in a run is invisible and measured as nothing.
    pub hyphenated: bool,
    /// `color`.
    pub color: Color,
    /// The lines that are drawn with the run, `text-decoration`'s: those of the element it
    /// is in and of all that go on through what is in them, the outermost element's first.
    pub decorations: Arc<[Decoration]>,
    /// Whether the run is painted at all. A `visibility: hidden` box is laid
    /// out and not drawn, which is a different thing from `display: none` and
    /// moves nothing.
    pub painted: bool,
    /// Extra advance applied between the run's characters, from
    /// `letter-spacing` and `word-spacing` and from justification.
    ///
    /// Carried as a number rather than baked into `width` because the caller
    /// draws the run with a `Tc`/`Tw` pair and needs the figure, and because a
    /// justified line whose runs had the space folded into their widths could
    /// not be re-measured.
    pub letter_spacing: f64,
    /// The extra advance applied at each space in this run.
    pub word_spacing: f64,
    /// What this run's shaper took of a justified line's slack, where it
    /// took any: the run's `text-justify` was `inter-character` — or `auto`,
    /// with the `auto-elongation` feature — the line offered the run its
    /// slack, and the provider's
    /// [`metrics::Shaper::justify`] answered (`docs/design/shaping.md`,
    /// *Justification*). The run's `width` includes what was taken; the
    /// painter asks the same question with the same offer, in the same
    /// context, and draws the glyphs the answer gives. `None` for every
    /// other run, which is drawn as shaped.
    pub justified: Option<Justified>,
    /// Whether this run is content the **source did not contain** — a list
    /// marker, at this milestone.
    ///
    /// It exists so text conservation stays an equality rather than becoming a
    /// containment: generated content is not in the spine and must not be
    /// compared against it, and a build with no such flag either loses the
    /// invariant or loses the markers.
    pub generated: bool,
    /// The [`BoxNode::anchor`] of the node this run's characters came from,
    /// carried through collapsing, line breaking and pagination untouched.
    ///
    /// `None` for a run this crate generated, which a list marker is.
    pub anchor: Option<u32>,
    /// Where this run's characters are in **document order**, counting from
    /// one.
    ///
    /// It exists because milestone 10 made reading order stop being emission
    /// order. A float is laid out where it is written and drawn where it was
    /// placed, and those are different places: its text can be set at the top
    /// of a page whose in-flow text was written before it, and a float broken
    /// over a page boundary finishes after text that follows it in the book.
    /// Neither loses a character, and both would fail an *ordered* comparison
    /// against the source — which is exactly what text conservation is.
    ///
    /// [`Page::runs`] is sorted by it, so a page reads correctly by itself,
    /// and [`Layout::text`] sorts by it across the whole book, so the book
    /// does. A caller that wants the order the ink goes down in has the vector
    /// it is holding; a caller that wants the order the words were written in
    /// has this.
    pub order: usize,
    /// Set on a run a formula ([`Content::Math`]) drew, which its layout has
    /// placed by itself, and saying what it is. `None` for all other text.
    ///
    /// A caller that orders a line's runs by UAX #9 leaves this one where it
    /// is: it is no part of a paragraph ([`TextRun::paragraph`] is nought), and
    /// the formula as a whole is what stands among the line's runs
    /// ([`AtomicFragment`]).
    pub math: Option<MathRun>,
}

/// A line that is drawn with a run of text (CSS 2.2 §16.3.1).
///
/// It is of the element that asks for it, whose letters it goes by, and not of the run's:
/// under a paragraph whose words are of many sizes and colours there is one straight line of
/// one colour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Decoration {
    /// Which line it is; never `none`.
    pub line: TextDecoration,
    /// Its colour.
    pub color: Color,
    /// The `font-size` that its place and its thickness go by, in CSS pixels.
    pub font_size: f64,
    /// How far the baseline that it goes by is below the run's own, in CSS pixels.
    pub y: f64,
}

/// What a run drawn by a formula is ([`TextRun::math`]).
#[derive(Clone, Debug, PartialEq)]
pub enum MathRun {
    /// Characters, a token's or a radical's sign, set as text is.
    Text,
    /// One operator, or a radical's sign, that its own glyph does not draw:
    /// the run's text is its character, once, and what draws it is these
    /// glyphs. It has grown to the size of what it stands beside, or it faces
    /// the other way in a formula that reads from right to left.
    Grown {
        /// The glyphs: one of a size of its own, the parts of an assembly, or
        /// the mirror image alone.
        parts: Vec<MathPart>,
        /// How far they reach above the run's baseline together, in CSS
        /// pixels.
        ascent: f64,
        /// How far below.
        descent: f64,
    },
    /// A rule, in the run's colour: the bar of a fraction, the one over what a
    /// radical covers. The run has no text, and [`TextRun::width`] is the
    /// rule's, [`TextRun::x`] its left edge and [`TextRun::y`] its lower one.
    Rule {
        /// How far it reaches above its lower edge, in CSS pixels.
        height: f64,
    },
}

/// One glyph of an operator that has grown ([`MathRun::Grown`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MathPart {
    /// The glyph, at the run's own size.
    pub glyph: metrics::MathGlyph,
    /// Its origin from the run's, in CSS pixels, rightwards.
    pub x: f64,
    /// The same, downwards.
    pub y: f64,
}

/// One explicit level an inline box opens round its content
/// (`css-writing-modes-3` §2.2): the bidi formatting character its
/// `unicode-bidi` and `direction` stand for, as §2.4.2 maps them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Embedding {
    /// Which formatting character opens it.
    pub kind: EmbeddingKind,
    /// `direction: rtl` on the box. Unread for [`EmbeddingKind::FirstStrong`].
    pub rtl: bool,
    /// The [`BoxNode::anchor`] of the inline box that opened it: two sibling
    /// spans each isolating their content are two isolates, not one, and the
    /// difference is where a neutral between them goes.
    pub anchor: Option<u32>,
}

/// Which bidi formatting character an [`Embedding`] stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EmbeddingKind {
    /// `unicode-bidi: embed` — `LRE` or `RLE`, closed by `PDF`.
    Embed,
    /// `unicode-bidi: isolate` — `LRI` or `RLI`, closed by `PDI`.
    Isolate,
    /// `unicode-bidi: plaintext` on an inline box — `FSI`, closed by `PDI`:
    /// an isolate whose direction is its content's first strong character.
    FirstStrong,
}

/// A whole book, paginated.
#[derive(Clone, Debug, Default)]
pub struct Layout {
    /// The pages, in order.
    pub pages: Vec<Page>,
    /// What could not be honoured, deduplicated with a count — ruling 10's
    /// shape, and `tinker_pdf_css::parser::Report`'s.
    pub warnings: Vec<(Warning, usize)>,
}

impl Layout {
    /// Every character of laid-out text, in reading order, excluding generated
    /// content.
    ///
    /// The other half of text conservation. It is a method here rather than a
    /// helper in a test file so that the fuzz target and the crate's tests
    /// compare the same thing.
    ///
    /// **In document order**, which is [`TextRun::order`]'s and not the pages'.
    /// A float whose box was broken over a page boundary finishes on the page
    /// after the text that follows it in the book, and a comparison against the
    /// source is an ordered one: without the sort, a book that lost nothing at
    /// all would report a divergence at every figure. The sort is stable, so
    /// for a book with no floats in it — where the two orders are the same
    /// order — it changes nothing.
    #[must_use]
    pub fn text(&self) -> String {
        let mut runs: Vec<&TextRun> = self
            .pages
            .iter()
            .flat_map(|page| page.runs.iter())
            .filter(|run| !run.generated)
            .collect();
        crate::sort::by_key(&mut runs, |run| run.order);
        let mut out = String::new();
        for run in runs {
            out.push_str(&run.text);
        }
        out
    }
}

/// Resource ceilings.
///
/// ```
/// use tinker_pdf_css::cascade::ComputedStyle;
/// use tinker_pdf_layout::metrics::FixedPitch;
/// use tinker_pdf_layout::{layout, BoxNode, Limits, Options, Refusal};
///
/// // Three lines, on pages that are each as high as one.
/// let text = BoxNode::text(ComputedStyle::initial(), "Paid on 9 March by Ada");
/// let pages = |max_pages: usize| {
///     let limits = Limits { max_pages, ..Limits::DEFAULT };
///     let laid = layout(&text, &FixedPitch::COURIER, &Options::new(80.0, 20.0), &limits);
///     laid.map(|laid| laid.pages.len())
/// };
/// assert_eq!(pages(3), Ok(3));
/// assert_eq!(pages(2), Err(Refusal::TooManyPages { pages: 3 }));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Box tree depth. See [`limits::MAX_BOX_DEPTH`].
    pub max_depth: usize,
    /// Boxes across the book. See [`limits::MAX_BOX_TREE_NODES`].
    pub max_boxes: usize,
    /// Break opportunities across the book. See
    /// [`limits::MAX_LINE_BREAK_WORK`].
    pub max_break_work: usize,
    /// Float examinations across the book. See [`limits::MAX_LAYOUT_WORK`].
    pub max_layout_work: usize,
    /// Pages. See [`limits::MAX_LAYOUT_PAGES`].
    pub max_pages: usize,
    /// Levels of bidirectional embedding that one paragraph's inline boxes open. See
    /// [`limits::MAX_EMBEDDING_DEPTH`].
    pub max_embedding_depth: usize,
    /// Glyphs that one stretched operator of a formula is put together of. See
    /// [`limits::MAX_MATH_ASSEMBLY_GLYPHS`].
    pub max_math_assembly_glyphs: usize,
}

impl Limits {
    /// The shipped ceilings.
    pub const DEFAULT: Self = Self {
        max_depth: limits::MAX_BOX_DEPTH,
        max_boxes: limits::MAX_BOX_TREE_NODES,
        max_break_work: limits::MAX_LINE_BREAK_WORK,
        max_layout_work: limits::MAX_LAYOUT_WORK,
        max_pages: limits::MAX_LAYOUT_PAGES,
        max_embedding_depth: limits::MAX_EMBEDDING_DEPTH,
        max_math_assembly_glyphs: limits::MAX_MATH_ASSEMBLY_GLYPHS,
    };
}

impl Default for Limits {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// The three totals, spent across a whole book and never refunded.
///
/// One object rather than three counters, for `tinker_pdf_css::Budget`'s
/// reason: a caller that lays out forty spine items makes **one** of these, so
/// the fortieth cannot start from zero.
#[derive(Clone, Copy, Debug)]
pub struct Budget {
    limits: Limits,
    boxes: usize,
    breaks: usize,
    layout: usize,
}

impl Budget {
    /// A fresh budget under the given ceilings.
    #[must_use]
    pub fn new(limits: &Limits) -> Self {
        Self {
            limits: *limits,
            boxes: 0,
            breaks: 0,
            layout: 0,
        }
    }

    /// Charges one generated box.
    ///
    /// # Errors
    /// [`Refusal::TooManyBoxes`] past the cap.
    pub fn spend_box(&mut self) -> Result<(), Refusal> {
        self.boxes += 1;
        if self.boxes > self.limits.max_boxes {
            return Err(Refusal::TooManyBoxes { boxes: self.boxes });
        }
        Ok(())
    }

    /// Charges break opportunities evaluated.
    ///
    /// # Errors
    /// [`Refusal::TooMuchLineBreaking`] past the cap.
    pub fn spend_breaks(&mut self, count: usize) -> Result<(), Refusal> {
        self.breaks = self.breaks.saturating_add(count);
        if self.breaks > self.limits.max_break_work {
            return Err(Refusal::TooMuchLineBreaking {
                evaluations: self.breaks,
            });
        }
        Ok(())
    }

    /// Charges float examinations, CSS 2.2 §9.5.
    ///
    /// **Before the loop, not inside it.** A scan of the placed floats costs
    /// one unit per float and the count is known before it starts, so a book
    /// past the cap is refused rather than swept — `tinker-pdf-zip`'s posture,
    /// and [`limits::MAX_LINE_BREAK_WORK`]'s.
    ///
    /// # Errors
    /// [`Refusal::TooMuchLayoutWork`] past the cap.
    pub fn spend_layout(&mut self, count: usize) -> Result<(), Refusal> {
        self.layout = self.layout.saturating_add(count);
        if self.layout > self.limits.max_layout_work {
            return Err(Refusal::TooMuchLayoutWork {
                examinations: self.layout,
            });
        }
        Ok(())
    }

    /// Ends a part of a table that is laid out in parts ([`part`]): it had `all` boxes, of
    /// which `new` with `text` bytes in them were in no part before it, and `before` is
    /// the budget as it began.
    ///
    /// The totals bound a book, which is there as a whole. A table whose rows are given as
    /// they are used has no length to be bounded by, and each part has rows again that
    /// the one before it had. So a part is charged for its new boxes alone, by their share
    /// of what it spent. Each of them then gives back one part in 1 024 of each total, and
    /// each byte of their text sixteen of the units that breaking lines is counted in: what
    /// the whole may cost grows with what is given, and no part of it costs more than a
    /// book may.
    pub fn end_part(&mut self, before: &Budget, new: usize, all: usize, text: usize) {
        let left = |now: usize, before: usize, made_up: usize| {
            let spent = now.saturating_sub(before) as u128;
            let share = spent * new.min(all) as u128 / all.max(1) as u128;
            let share = usize::try_from(share).unwrap_or(usize::MAX);
            before.saturating_add(share).saturating_sub(made_up)
        };
        let each = |total: usize| (total / 1024).saturating_mul(new);
        let broken = text.saturating_mul(16);
        self.boxes = left(self.boxes, before.boxes, each(self.limits.max_boxes));
        self.breaks = left(
            self.breaks,
            before.breaks,
            each(self.limits.max_break_work).saturating_add(broken),
        );
        self.layout = left(
            self.layout,
            before.layout,
            each(self.limits.max_layout_work),
        );
    }

    /// Boxes generated so far.
    #[must_use]
    pub fn boxes(&self) -> usize {
        self.boxes
    }

    /// Float examinations so far.
    #[must_use]
    pub fn layout(&self) -> usize {
        self.layout
    }

    /// Break opportunities evaluated so far.
    #[must_use]
    pub fn breaks(&self) -> usize {
        self.breaks
    }
}

/// What this crate refuses, each by its own name.
///
/// `Eq` is deliberately absent where every sibling crate's `Refusal` has it:
/// [`Refusal::PageTooSmall`] carries the caller's own two `f64`s so a report
/// can say *which* number was unusable, and a `NaN` page width — which is
/// exactly the input that produces this variant — is not equal to itself.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Refusal {
    /// A box tree deeper than [`limits::MAX_BOX_DEPTH`].
    TooDeep {
        /// How deep it went.
        depth: usize,
    },
    /// The book's box total is spent.
    TooManyBoxes {
        /// How many had been generated.
        boxes: usize,
    },
    /// The book's line-breaking total is spent.
    TooMuchLineBreaking {
        /// How many opportunities had been evaluated.
        evaluations: usize,
    },
    /// The book's float-placement total is spent. Milestone 10's cap, and the
    /// one milestone 7 argued would arrive with the multi-pass layout.
    TooMuchLayoutWork {
        /// How many floats had been examined.
        examinations: usize,
    },
    /// The flow fragments into more pages than [`limits::MAX_LAYOUT_PAGES`].
    TooManyPages {
        /// How many it would have been.
        pages: usize,
    },
    /// A table that is laid out in parts, of which something that is on the pages
    /// that are done turns on the rows to come ([`part`]).
    NotInParts(part::NotInParts),
    /// A page box with no usable area. A caller error rather than a hostile
    /// file, and refused by name because the alternative is an infinite number
    /// of empty pages.
    PageTooSmall {
        /// The width asked for.
        width: f64,
        /// The height asked for.
        height: f64,
    },
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::TooDeep { depth } => write!(f, "a box tree {depth} deep is past the cap"),
            Refusal::TooManyBoxes { boxes } => {
                write!(f, "{boxes} boxes is past the book's total")
            }
            Refusal::TooMuchLineBreaking { evaluations } => {
                write!(
                    f,
                    "{evaluations} break evaluations is past the book's total"
                )
            }
            Refusal::TooMuchLayoutWork { examinations } => {
                write!(
                    f,
                    "{examinations} float examinations is past the book's total"
                )
            }
            Refusal::TooManyPages { pages } => write!(f, "{pages} pages is past the cap"),
            Refusal::NotInParts(why) => {
                write!(f, "the table cannot be laid out a part at a time: {why}")
            }
            Refusal::PageTooSmall { width, height } => {
                write!(f, "a page of {width} by {height} has no room for a line")
            }
        }
    }
}

impl std::error::Error for Refusal {}

/// What laying a page out could not honour, said out loud.
///
/// Remedy: none is needed where the page looks as it should.
///
/// ```
/// use tinker_pdf_css::cascade::ComputedStyle;
/// use tinker_pdf_layout::metrics::FixedPitch;
/// use tinker_pdf_layout::{layout, BoxNode, Limits, Options, Warning};
///
/// // A word that is wider than its column.
/// let text = BoxNode::text(ComputedStyle::initial(), "to Ada Lovelace");
/// let laid = layout(&text, &FixedPitch::COURIER, &Options::new(40.0, 800.0), &Limits::DEFAULT)?;
/// assert_eq!(laid.warnings, [(Warning::LineOverflowed, 1)]);
/// // It is set all the same, on a line of its own.
/// assert_eq!(laid.pages[0].runs[2].text, "Lovelace");
/// # Ok::<(), tinker_pdf_layout::Refusal>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Warning {
    /// A float whose box did not fit the page it began on and was broken
    /// across the boundary.
    ///
    /// `css-break-3` would **push** a float that would fit whole on the next
    /// page rather than break it, and this build breaks it: pushing changes
    /// which lines are shortened beside it, so it is a second layout of the
    /// content and not a second position for the box. Nothing is lost either
    /// way — the whole float is set, on two pages instead of one — and saying
    /// so is the difference between a known gap and a figure that quietly
    /// straddles a page.
    ///
    /// Remedy: make the float shorter than a page, or have a page break before
    /// it.
    FloatBrokenAcrossPages,
    /// An absolutely positioned or fixed box written inside a line and placed at the top left
    /// of its inline formatting context. Nothing says this: one stands on the line that it is
    /// written in, or under it (CSS 2.2 §10.3.7 and §10.6.4).
    PositionedInLine,
    /// A line whose content does not fit and had nowhere to break — the word
    /// is longer than the line and `overflow-wrap` is `normal`, which is what
    /// the specification says to do and is still worth reporting.
    ///
    /// Remedy: let the word be broken with `overflow-wrap: anywhere`, or give
    /// the line more room.
    LineOverflowed,
    /// A block taller than a whole page, which had to be broken somewhere no
    /// rule permits. CSS 2.2 §13.3.3's own escape: *"if the above does not
    /// provide enough break points, rules B and D are dropped"*, and then A
    /// and C.
    ///
    /// Remedy: make the block shorter than a page, or allow a break inside it.
    BreakForcedPastTheRules,
    /// Content that did not fit the width and was drawn outside the page box.
    ///
    /// Remedy: give the content a width that the page has, or let it wrap.
    ContentOverflowedPage,
    /// An element inside a formula that floats or is positioned absolutely,
    /// laid out in its place in the formula.
    OutOfFlowInFormula,
    /// A formula's `menclose`, or one of MathML 3's elementary mathematics
    /// elements, set as a row of what it holds: its characters are drawn, and
    /// the lines it would draw round them are not. MathML Core has neither.
    /// Counted per element.
    ///
    /// Remedy: write the formula with the elements of MathML Core.
    NotationNotDrawn,
    /// An operator of a formula drawn shorter than what it stands beside,
    /// since what builds it at that size is more than
    /// [`limits::MAX_MATH_ASSEMBLY_GLYPHS`] glyphs. Counted per operator.
    ///
    /// Remedy: raise `layout.max_math_assembly_glyphs`, of
    /// `OpenOptions::limits`, for the formula of a document. Another has no
    /// longer operator than the engine builds by itself.
    OperatorPartsCapped,
    /// A table row that holds something higher than a page. Nothing says this: that is on
    /// each page that has some of it ([`Page::cuts`]).
    ///
    /// Remedy: make the row shorter than a page, or allow a break inside it.
    TableRowTallerThanPage,
    /// A table cell whose `rowspan` reaches past the last row of its row group,
    /// clamped to it. CSS 2.2 §17.5: *"the cell is clamped so that it does not
    /// extend beyond the last row"*.
    ///
    /// Remedy: give the cell a `rowspan` that ends with its group.
    RowspanPastTheRowGroup,
    /// The same of a flex line, which nothing says either.
    ///
    /// Remedy: make the line shorter than a page.
    FlexLineTallerThanPage,
    /// A `max-height` shorter than the content (CSS 2.2 §10.7). Nothing says this: such a
    /// box is as high as its `max-height`, and its content goes on past it.
    MaxHeightAsAuto,
    /// The same of a column of a multi-column container, which nothing says either.
    ///
    /// Remedy: make the column shorter than a page.
    ColumnTallerThanPage,
    /// `column-span: all` on a box in a multi-column container that did not span the
    /// columns. Nothing says this: one that is in the formatting context of the columns
    /// spans them wherever it is (`css-multicol-1` §6.1), and on another it asks for
    /// nothing.
    ColumnSpanAsNone,
    /// A `table-column` or `table-column-group` with a background **image**
    /// that is not painted. Nothing says this: the image is positioned in the
    /// column's whole box and painted under each cell that originates in it
    /// ([`BackgroundLayer::area`]).
    ColumnBoxNotPainted,
    /// A page that a table goes on to without its header, or one that it goes on
    /// from without its footer, though `break-inside: avoid` on that row group
    /// asks for it on each page (`css-tables-3` §6.2): it is higher than a quarter
    /// of the page, or a row of the table holds a box too high to stand beside
    /// the two. Counted per page that such a table goes on to.
    ///
    /// Remedy: make the header or the footer lower than a quarter of the page.
    TableHeaderNotRepeated,
    /// A page break asked for between two rows of a table that a cell spans,
    /// which was not made: the page would cut the cell. Counted per place.
    ///
    /// Remedy: ask for the break where no cell spans it.
    BreakAcrossARowspan,
}

impl fmt::Display for Warning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Warning::FloatBrokenAcrossPages => {
                f.write_str("a float did not fit its page and was broken across the boundary")
            }
            Warning::PositionedInLine => f.write_str(
                "an absolutely positioned box inside a line was placed at the top of its \
                 inline formatting context",
            ),
            Warning::LineOverflowed => f.write_str("a line had nowhere to break and overflowed"),
            Warning::BreakForcedPastTheRules => {
                f.write_str("a page break was taken where CSS 2.2 13.3.3 permits none")
            }
            Warning::ContentOverflowedPage => f.write_str("content is wider than the page box"),
            Warning::OutOfFlowInFormula => f.write_str(
                "a floated or positioned element inside a formula was left in its place",
            ),
            Warning::NotationNotDrawn => f.write_str(
                "an enclosure or an elementary notation of a formula was set as a row of its parts",
            ),
            Warning::OperatorPartsCapped => {
                f.write_str("an operator of a formula was drawn shorter than what it stands beside")
            }
            Warning::TableRowTallerThanPage => {
                f.write_str("a table row is taller than a page and overflows it")
            }
            Warning::RowspanPastTheRowGroup => {
                f.write_str("a rowspan reaches past its row group and was clamped")
            }
            Warning::ColumnTallerThanPage => {
                f.write_str("a multi-column container holds a box taller than a page")
            }
            Warning::ColumnSpanAsNone => f.write_str(
                "column-span: all below a container's own children is laid out in its column",
            ),
            Warning::ColumnBoxNotPainted => {
                f.write_str("a table column box's background image is not painted")
            }
            Warning::MaxHeightAsAuto => {
                f.write_str("a max-height shorter than the content did not shorten the box")
            }
            Warning::FlexLineTallerThanPage => {
                f.write_str("a flex line is taller than a page and overflows it")
            }
            Warning::TableHeaderNotRepeated => f.write_str(
                "a table goes on to a page without the header or the footer it is to have there",
            ),
            Warning::BreakAcrossARowspan => {
                f.write_str("a page break between two rows that a cell spans was not made")
            }
        }
    }
}

/// Lays a box tree out into pages.
///
/// # Errors
/// Any [`Refusal`]: a cap, or a page box with no usable area.
pub fn layout<M: metrics::Metrics>(
    root: &BoxNode,
    metrics: &M,
    options: &Options,
    limits: &Limits,
) -> Result<Layout, Refusal> {
    let mut budget = Budget::new(limits);
    layout_with(root, metrics, options, limits, &mut budget)
}

/// The same, against a budget shared across a whole book.
///
/// # Errors
/// Any [`Refusal`].
pub fn layout_with<M: metrics::Metrics>(
    root: &BoxNode,
    metrics: &M,
    options: &Options,
    limits: &Limits,
    budget: &mut Budget,
) -> Result<Layout, Refusal> {
    usable(options)?;
    let flow = flow::build(root, metrics, options, limits, budget, None)?;
    fragment::paginate(flow, options, limits, budget)
}

/// Refuses a page box that nothing can be laid out in.
fn usable(options: &Options) -> Result<(), Refusal> {
    let Options { width, height, .. } = *options;
    match width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0 {
        true => Ok(()),
        false => Err(Refusal::PageTooSmall { width, height }),
    }
}
