//! The box model, block and inline formatting contexts, and margin collapsing.
//!
//! CSS 2.2 §9.4.1 and §9.4.2, `css-box-3`'s box model with `box-sizing`, and
//! §8.3.1's collapsing margins. What comes out is a **linear flow**: one
//! continuous column of items, each with a `y` and a height, which
//! [`crate::fragment`] then cuts into pages.
//!
//! # Margin collapsing has three cases and they are three rules
//!
//! Gap 31's plan calls it *"the rule a first implementation omits and whose
//! omission moves every block on every page"*, and there is a sharper version
//! of that: it is also the rule whose **partial** implementation is most
//! plausible. §8.3.1's three cases are
//!
//! 1. **adjacent siblings** — one box's bottom margin and the next one's top
//!    margin are adjoining;
//! 2. **a parent and its first child** — with no border, padding or clearance
//!    between them, the parent's top margin and the child's are adjoining, and
//!    the same at the bottom when the parent's height is `auto`;
//! 3. **a box that collapses through itself** — an empty box with no border,
//!    no padding and no height has its own top and bottom margins adjoining,
//!    so it collapses *into* the margins on either side of it.
//!
//! Case 1 is the one every implementation has. Cases 2 and 3 are where they
//! quietly differ, and each of the three is asserted on its own in the tests
//! rather than through one fixture that happens to exercise all three — a
//! fixture that exercises three rules and passes tells you nothing about which
//! of the three ran.
//!
//! All three fall out of **one** accumulator. [`Pending`] holds the margins
//! that are adjoining at the current position and is not committed to the flow
//! until something that is not a margin arrives — a border, a padding, a line
//! box. A parent that has none of those between itself and its first child
//! never commits, so their margins meet in the accumulator; a box that has
//! nothing at all inside it never commits either, so its own two margins meet
//! there. Writing them as three special cases is how an implementation ends up
//! with two of them.
//!
//! # A float is laid out here and placed somewhere else
//!
//! A floated box is taken out of the flow: it does not advance the cursor, its
//! content is laid out in a formatting context of its own at `x = 0`, and the
//! whole of it is then moved to wherever [`crate::floats`] says §9.5.1 puts it.
//! Three things follow, and each is a thing this module does that it would not
//! otherwise do:
//!
//! - the float's items are **not** in [`Flow::items`], because the page cutter
//!   walks that vector expecting a `y` that never goes backwards and a float's
//!   is above the lines that flow around it;
//! - a line box's measure is asked of the floats before it is filled, and a
//!   line with no room beside them is shifted below them — §9.5's second
//!   sentence, and the one an implementation leaves out;
//! - every run carries a document-order stamp, because the order the boxes were
//!   made in stopped being the order the words were written in.
//!
//! # The collapsed value is not a maximum
//!
//! §8.3.1: *"the maximum of the positive adjoining margins, plus the minimum of
//! the negative ones"*. A build that took `max()` over signed values gets every
//! ordinary book right and every negative margin wrong, and a negative margin
//! is what a book uses to pull a drop cap up.

mod beyond;
mod borders;
mod columns;
pub(crate) mod optimal;
mod parts;
mod placing;
mod protruding;

use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use tinker_pdf_css::cascade::ComputedStyle;
use tinker_pdf_css::cascade::Language;
use tinker_pdf_css::property::{
    AlignItems, BorderCollapse, BorderStyle, BoxSizing, Clear, Color, ColumnCount, ColumnFill,
    ColumnSpan, ColumnWidth, Direction, Display, Float, Hyphens, LengthPercentage,
    ListStylePosition, ListStyleType, MarginValue, OverflowWrap, PageBreak, PageBreakInside,
    Position, Side, Sides, Size, TableLayout, TextAlign, TextDecoration, TextJustify, UnicodeBidi,
    VerticalAlign, Visibility,
};

use self::protruding::{widened, Edges, Fence, Room, Text};
use crate::flex;
use crate::floats::{Ceilings, FloatContext, Placed};
use crate::fragment::Reached;
use crate::grapheme;
use crate::hyphenate::{self, Dictionary};
use crate::math::{self, Formula, MathElement, MathNode};
use crate::metrics::{
    FirstStrong, FontRequest, LineRun, Metrics, Neighbour, Offer, Shaper, ShapingContext, Share,
    CONTEXT_BYTES,
};
use crate::part::{Band, NotInParts, Part};
use crate::style::{clamp_size, consume, Consumed};
use crate::table::{self, CellWidths, Grid, GroupKind, Slot, TableBox};
use crate::text::{self, Collapser};
use crate::uax14;
use crate::unicode;
use crate::{
    BoxFragment, BoxNode, Budget, Content, Decoration, Embedding, EmbeddingKind, Intrinsic,
    Justified, Limits, LineBreaking, Options, Refusal, TextRun, Warning,
};
pub(crate) use beyond::{Beyond, Name};
use borders::Lines;
use columns::{Columned, Spanner};
pub(crate) use parts::{tell, Rows};
use parts::{Parts, Seen};
use placing::{Anchor, InLine, Placing, Standing};

/// Slack for the comparisons a float's geometry and a line's fit need, in
/// points.
///
/// [`crate::fragment`]'s figure and [`crate::floats`]'s, for the same reason:
/// a word that fits the measure to within a millionth of a point fits, and
/// the alternative is a rounding error sending a line under a figure it was
/// beside, or breaking a line at the width it was measured to fill
/// ([`Builder::fit`]).
const EPSILON: f64 = 1e-6;

/// The measure a max-content trial is run at, in points.
///
/// Wide enough that no line in a book reaches it — a hundred thousand points is
/// thirty-five feet of Courier — and small enough that the arithmetic stays
/// exact in an `f64`, which `f64::MAX` would not: a width of `f64::MAX` less a
/// margin is still `f64::MAX`, and every shrink-to-fit answer would be
/// infinite.
const MAX_MEASURE: f64 = 100_000.0;

/// One block box's decorations and where they sit.
#[derive(Clone, Debug)]
pub(crate) struct BlockRecord {
    /// Border-box left edge.
    pub x: f64,
    /// Border-box width.
    pub width: f64,
    /// The first flow item inside this box's border box, if it has any.
    pub first: Option<usize>,
    /// One past the last.
    pub last: usize,
    /// How many of the items after those are in the box, though it is as high as those
    /// alone: what is in a table's cell or a flex item, whose record is of a spacer as
    /// high as the row or the line has it.
    pub tail: usize,
    /// `background-color`.
    pub background: Color,
    /// `border-*-width`.
    pub border_width: Sides<f64>,
    /// `border-*-style`.
    pub border_style: Sides<BorderStyle>,
    /// `border-*-color`.
    pub border_color: Sides<Color>,
    /// Whether anything about it would be painted at all.
    pub painted: bool,
    /// The picture inside it, for a replaced box, CSS 2.2 §3.1.
    ///
    /// On the record rather than in [`Flow::items`] and that is not a filing
    /// decision: a record is the one thing in this module that is already
    /// carried through every context a box can end up in — a float, a band, an
    /// atomic inline, a column — and every one of those already moves a
    /// record's `x` when it moves the box. Putting the picture anywhere else
    /// would mean four more places to move it and four ways to forget.
    pub replaced: Option<ReplacedPaint>,
    /// CSS 2.2 §9.4.3's relative offset, carried to **paint**.
    ///
    /// The horizontal half of the offset is folded into `x`, because a record's
    /// `x` is already absolute; the vertical half cannot be, because a record's
    /// `y` is its items' and its items are the flow's. §9.4.3 says the offset
    /// *"does not affect the layout of any other box"*, and this field is that
    /// sentence: the flow keeps the box where it was and only the ink moves.
    pub dy: f64,
    /// The node's [`crate::BoxNode::anchor`], for [`crate::BoxFragment::anchor`].
    pub anchor: Option<u32>,
    /// The box's stamp in the document's order ([`Builder::order`]), and `None`
    /// for what is drawn for a box and is none: a rule between columns, and a
    /// column's background in one of its cells.
    pub order: Option<usize>,
    /// What else the box paints — its corners' radii and its outline — boxed
    /// because almost no box has either and a record is in the frame of every
    /// recursion of [`Builder::block`].
    pub paint: Option<Box<crate::style::BoxPaint>>,
    /// The axes its overflow clip cuts, `css-overflow-3` §3.1 — **set only
    /// once its content is found to reach past its padding box**, by
    /// [`Builder::note_overflow`] or [`Builder::clip_tail`]. A box whose
    /// `overflow` clips and whose content fits keeps [`Clip::NONE`], and the
    /// page it is on carries no clip for it: a clip that removes nothing is
    /// not written.
    pub clip: Clip,
    /// What it has to do with the backgrounds that a table's cells have under theirs.
    pub ground: Ground,
}

/// A box of a table whose background image each cell in it has its part of, positioned in
/// what a page has of the box (CSS 2.2 §17.5.1), and the records of the parts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Ground {
    #[default]
    None,
    /// The record is of the box, whose number this is.
    Is(usize),
    /// It paints the image of the box with this number, over a cell. It is one level below
    /// that box, in a band that the box has among its items.
    In(usize),
    /// It does so in the band that the box is in itself.
    Beside(usize),
}

impl BlockRecord {
    /// Has the box not paint its background, which is painted elsewhere for it. What else it
    /// draws is its own still.
    fn give_ground_up(&mut self) {
        self.background = Color::TRANSPARENT;
        let is_seen = self.painted;
        self.painted = false;
        if let Some(paint) = &mut self.paint {
            paint.image = None;
            let is_drawn =
                paint.transformed || paint.outline.is_some() || !paint.shadows.is_empty();
            self.painted = is_seen && is_drawn;
        }
    }

    /// Has the box be as high as a spacer that is put among the `items` for it, from the top
    /// `y` of the flow on.
    fn over_spacer(&mut self, items: &mut Vec<Item>, (y, height): (f64, f64)) {
        self.first = Some(items.len());
        items.push(Item {
            y,
            height,
            kind: ItemKind::Edge,
        });
        self.last = items.len();
    }
}

/// Which axes a box's overflow clips, `css-overflow-3` §3.1.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Clip {
    /// `overflow-x` is not `visible`.
    pub x: bool,
    /// `overflow-y` is not `visible`.
    pub y: bool,
}

impl Clip {
    /// No clip.
    pub const NONE: Clip = Clip { x: false, y: false };

    /// The axes a box clips, from its computed style.
    ///
    /// **`overflow` applies to block containers** (§3.1's *"Applies to"*), so
    /// a table box — whose content is a grid and not a flow — and a replaced
    /// box — whose content is a picture sized to it — clip nothing whatever
    /// they declare. A table **cell** is a block container and does clip.
    fn of(style: &Consumed, replaced: bool) -> Clip {
        if replaced || style.is_table() {
            return Clip::NONE;
        }
        Clip {
            x: style.overflow_x.clips(),
            y: style.overflow_y.clips(),
        }
    }

    /// Either axis.
    pub fn any(self) -> bool {
        self.x || self.y
    }
}

/// What becomes of what a box holds past the height that it states, or that its
/// `max-height` leaves it.
#[derive(Clone, Copy, Debug)]
enum Past {
    /// The box is as high as that is: what it states is the least that it has.
    Kept,
    /// It is cut off at the padding edge, `css-overflow-3` §3.1.
    Hidden(Clip),
    /// It goes on past the box and is painted there, CSS 2.2 §11.1.
    Seen,
}

impl Past {
    /// What a box with this style does with it, which cuts off what `clip` says.
    ///
    /// The `height` of a table and of a cell is a least one (§17.5.3), and what a
    /// `max-height` does to either is undefined (§10.7). A multi-column container
    /// has what its columns do not hold in more of them, which `css-multicol-1` §8.2
    /// puts beside the container and this build under the others, where a page shows
    /// it: the container is as high as all of them.
    fn of(style: &Consumed, clip: Clip, is_cell: bool) -> Past {
        if is_cell || style.is_table() {
            return Past::Kept;
        }
        match clip.y {
            true => Past::Hidden(clip),
            false if style.is_multicol() => Past::Kept,
            false => Past::Seen,
        }
    }
}

/// A replaced box's picture, as an inset from the box's own border-box corner.
///
/// **Insets and not absolute coordinates**, which is the whole reason this is
/// three numbers rather than a rectangle: [`translate`] moves a record by
/// adding to its `x`, and a picture stored at an absolute `x` would be left
/// behind by every flex placement, every band and every float in the crate. An
/// inset moves with the box for free.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ReplacedPaint {
    /// Border-box left edge to content-box left edge: `border-left` plus
    /// `padding-left`.
    pub left: f64,
    /// Border-box top edge to content-box top edge.
    pub top: f64,
    /// The used `width`, CSS 2.2 §10.3.2.
    pub width: f64,
    /// The used `height`, §10.6.2.
    pub height: f64,
    /// The node's [`crate::BoxNode::anchor`], carried unchanged.
    pub anchor: Option<u32>,
}

/// CSS 2.2 §13.3.3's first kind of break position: the margin between two
/// block-level boxes.
///
/// One that neither rule allows is no such position: it is between a box's edge and
/// the first or the last child in it ([`Builder::commit_margin`]).
#[derive(Clone, Debug, Default)]
pub(crate) struct MarginBreak {
    /// Rule A: at least one of the `page-break-before`/`page-break-after`
    /// values meeting here is `always`, `left` or `right`.
    pub forced: bool,
    /// Rule A: none of them is `avoid`, or one of them forces.
    pub allowed_by_a: bool,
    /// Rule B: no common ancestor has `page-break-inside: avoid`, or one of
    /// them forces.
    pub allowed_by_b: bool,
    /// Whether this is the spacing under a table's last row. A margin that
    /// follows it with no edge between them is the same place to break, so it
    /// has what rules A and B say of that ([`Builder::commit_margin`]), and a
    /// break in it is in both.
    pub ends_rows: bool,
    /// Whether clearance (§9.5.2) is under this, between it and the margin of the
    /// box that has it ([`Builder::clear_by`]). The boxes over the clearance and that
    /// one meet at both, so rule A asks all of them at each. What they force, they
    /// force once: under the clearance, which nothing is above on a page of its own.
    pub cleared: bool,
}

impl MarginBreak {
    /// What rules A and B say of a place where boxes with these
    /// `page-break-before` and `page-break-after` values meet, `inside` being
    /// whether a box round all of them has `page-break-inside: avoid`.
    fn of(breaks: impl IntoIterator<Item = PageBreak>, inside: bool) -> MarginBreak {
        let mut place = MarginBreak {
            forced: false,
            allowed_by_a: true,
            allowed_by_b: !inside,
            ends_rows: false,
            cleared: false,
        };
        for value in breaks {
            place.meet(value);
        }
        place
    }

    /// Has the break value of one more box meet the others here.
    fn meet(&mut self, value: PageBreak) {
        match value {
            PageBreak::Auto => {}
            // Rule A: allowed when at least one value forces, or when all of them
            // are `auto`. Written as the specification writes it rather than as
            // "no avoid", because the two differ exactly when a forced break and an
            // avoid meet — which is the case a book with `page-break-before: always`
            // on a chapter inside a `page-break-after: avoid` heading produces.
            PageBreak::Always | PageBreak::Left | PageBreak::Right => {
                self.forced = true;
                self.allowed_by_a = true;
                self.allowed_by_b = true;
            }
            // Rule B bites only where every value is `auto`.
            PageBreak::Avoid => {
                self.allowed_by_a = self.forced;
                self.allowed_by_b = true;
            }
        }
    }

    /// Whether this is a break position at all.
    pub(crate) fn is_place(&self) -> bool {
        self.allowed_by_a || self.allowed_by_b
    }
}

/// One line box, and everything rules C and D need to decide whether a page
/// may break before it.
#[derive(Clone, Debug)]
pub(crate) struct LineBox {
    /// Distance from the line box's top to the baseline.
    pub baseline: f64,
    /// The runs on it, `x` already absolute and `y` relative to the baseline.
    pub runs: Vec<TextRun>,
    /// The atomic inline boxes on it, §9.2.2, `x` already absolute and `dy`
    /// relative to the baseline — or, on a formula's line, the boxes inside
    /// the formula that are not laid out as mathematics.
    pub boxes: Vec<InlineBox>,
    /// What a formula adds to the line it is set on, which holds nothing else.
    pub math: Option<Box<MathLine>>,
    /// Which line of its block container this is, counting from zero.
    pub index_in_block: usize,
    /// How many lines that block container has in total. Patched once the
    /// block is finished, because the answer does not exist until then.
    pub lines_in_block: usize,
    /// `orphans`, CSS 2.2 §13.3.2.
    pub orphans: u16,
    /// `widows`.
    pub widows: u16,
    /// Rule D: this line's block container, or one of its ancestors, has
    /// `page-break-inside: avoid`.
    pub avoid_inside: bool,
    /// Whether a clip above it cut it away whole ([`hide`]).
    pub hidden: bool,
}

/// What a formula adds to its line ([`LineBox::math`]).
#[derive(Clone, Debug, Default)]
pub(crate) struct MathLine {
    /// The right edge of its margin box, which what it draws may stop short
    /// of: the width a shrink-to-fit box round it takes.
    pub right: f64,
    /// Its elements' backgrounds and borders, `x` absolute and `y` from the
    /// baseline.
    pub decorations: Vec<BoxFragment>,
}

impl MathLine {
    fn shift(&mut self, dx: f64, dy: f64) {
        self.right += dx;
        for decoration in &mut self.decorations {
            decoration.x += dx;
            decoration.y += dy;
        }
    }
}

/// A set of boxes that sit **beside** one another and cannot be separated.
///
/// Three things in this crate are that shape and they arrived one milestone
/// apart each, so the type is named for what it is rather than for the first
/// of them:
///
/// - **One band of table rows**, CSS 2.2 §17. A band and not a row, and the
///   difference is `rowspan`: a page may break between two rows and may not
///   break across a cell that spans them, so the unit the fragmenter sees is
///   the maximal run of grid rows joined by a spanning cell. A table with no
///   `rowspan` in it has one band per row, which is where a real book's table
///   breaks.
/// - **One flex line**, `css-flexbox-1` §9. A row container's items sit beside
///   each other along the main axis; a column container's whole content is one
///   of these, because its lines sit beside each other too.
/// - **A whole multi-column container**, `css-multicol-1`. Its columns are the
///   same content read top to bottom and then left to right, which is the one
///   thing a flow whose `y` never goes backwards cannot express -- so the
///   container is one item and its `N` columns are inside it.
///
/// They are separate [`ItemKind`] variants over one payload rather than one
/// variant, because the fragmenter has a different sentence to say about each
/// when it is taller than a page.
///
/// Its items are in **band-local** coordinates and are not in [`Flow::items`],
/// for [`FloatRecord`]'s reason one milestone earlier: the page cutter walks a
/// single column whose `y` never goes backwards, and the cells of a row sit
/// beside each other rather than under each other. Keeping them here is what
/// lets a two-column row be one item.
#[derive(Clone, Debug)]
pub(crate) struct Abreast {
    /// The cells' items, at the band's own origin.
    pub items: Vec<Item>,
    /// The row and cell decorations, indexing [`Abreast::items`].
    pub blocks: Vec<BlockRecord>,
}

/// What a flow item is.
#[derive(Clone, Debug)]
pub(crate) enum ItemKind {
    /// A collapsed margin. Breaking here is §13.3.3's case (1).
    Margin(MarginBreak),
    /// A border or a padding edge, or what is left of a height that a style states.
    /// Nothing may break inside one that a page has room for.
    Edge,
    /// The room of a replaced element's content box ([`BlockRecord::replaced`]), which is
    /// all on one page if a page has room for it (`css-break-3` §4.1).
    Picture,
    /// What is left of a box's height beside the content that goes on past it
    /// ([`Beyond`]): nothing is in it, and a page that has no room for all of it has
    /// some and the next one the rest (`css-break-3` §5.3).
    Room {
        /// Whether the box, or one that it is in, has `page-break-inside: avoid`.
        together: bool,
    },
    /// A line box. Breaking before one is §13.3.3's case (2).
    Line(Box<LineBox>),
    /// One band of table rows, whole. §13.3.3 gives no break position inside
    /// one, which is why it is one item and not its cells' items spliced into
    /// the column.
    Rows(Box<Abreast>),
    /// One flex line, whole, `css-flexbox-1` §9. Its items sit beside one
    /// another along the main axis, so the page cutter cannot order them and
    /// they are kept out of the column for [`Abreast`]'s reason.
    FlexLine(Box<Abreast>),
    /// One multi-column container, whole, `css-multicol-1`. Its columns are
    /// `N` slices of one flow placed side by side, which is the same shape
    /// again -- and being one item is what lets [`crate::fragment`] cut a
    /// container taller than a page at one height across every column of it.
    Columns(Box<Abreast>),
    /// What a box holds past its own height, CSS 2.2 §11.1. The column has no more
    /// of it than the place where it begins: the item has no height, and what is
    /// after it in the column is beside what is in it.
    Beyond(Box<Beyond>),
}

/// One piece of the continuous column.
#[derive(Clone, Debug)]
pub(crate) struct Item {
    /// Distance from the top of the flow.
    pub y: f64,
    /// How tall it is.
    pub height: f64,
    /// What it is.
    pub kind: ItemKind,
}

/// One float, laid out in its own formatting context and placed.
///
/// Its items are **not** in [`Flow::items`], and that is the whole reason this
/// type exists: [`crate::fragment`] cuts pages by walking a single column whose
/// `y` never goes backwards, and a float's content sits beside that column
/// rather than in it. Keeping the two apart is what lets a float be placed
/// above the line boxes that flow around it without the page cutter ever seeing
/// a `y` it cannot order.
#[derive(Clone, Debug)]
pub(crate) struct FloatRecord {
    /// The float's own flow, in the same coordinates as [`Flow::items`].
    pub items: Vec<Item>,
    /// Its own block records, indexing [`FloatRecord::items`].
    pub blocks: Vec<BlockRecord>,
    /// Margin-box top, which is where the float's first page is decided.
    pub top: f64,
    /// Margin-box bottom.
    pub bottom: f64,
    /// Whether a box that does not fit the page it started on may be moved
    /// whole to the next one.
    ///
    /// True for a float, which is `css-break-3`'s rule. **False for an
    /// absolutely positioned box**, and that is the one difference between the
    /// two at pagination: pushing it is moving it, and where it is is the whole
    /// of what `position: absolute` said.
    pub pushable: bool,
    /// **A clipping box's hidden tail, and not a box**: how many of its own
    /// flow's items come before it — the box's kept content ends with the
    /// last of them ([`Builder::clip_tail`]). `None` for a float or a
    /// positioned box.
    ///
    /// An index and not a height, because the tail is the rest of the text
    /// whose first lines that item ends: one text node under one reading-order
    /// stamp, which reads in order only if the tail is drawn on the same page
    /// as the item before it or a later one. A height says that only while
    /// the flow's `y` grows with its index, and a negative margin, or a float
    /// broken over pages and moved down, is where it does not. So a tail in a
    /// float's or a positioned box's own flow is folded into that box's items
    /// at this index ([`fold_tails`]) and is broken over pages with it, one
    /// in a multi-column container goes in the column that holds the item it
    /// follows ([`Builder::column_set`]), and one in the column is drawn on
    /// the page that holds the item it follows ([`crate::fragment`]).
    pub follows: Option<usize>,
    /// The number in the reading order of a positioned box, which the floats in it have
    /// as well; zero for a float.
    pub stamp: usize,
    /// The content past a box's height that a positioned box stands in, by the
    /// number of [`beyond::Name::Past`]: it is on the pages which that goes on over.
    pub within: Option<usize>,
}

/// A whole book as one continuous column, before it is cut into pages.
#[derive(Clone, Debug, Default)]
pub(crate) struct Flow {
    pub items: Vec<Item>,
    pub blocks: Vec<BlockRecord>,
    /// The floats, in the order they were met — which is document order, and
    /// therefore the order their text has to be read back in.
    pub floats: Vec<FloatRecord>,
    /// The absolutely positioned boxes, §9.6, in the order they are painted in
    /// ([`placing::drawn`]).
    pub positioned: Vec<FloatRecord>,
    /// The `fixed` boxes and what is positioned in them, in the same order: they are
    /// drawn on **every** page (§9.6.1).
    pub fixed: Vec<FloatRecord>,
    /// The tables of the column whose header or footer is asked to be on each
    /// page that they are on, in the order they are in it.
    pub repeats: Vec<Repeats>,
    /// The rows of the table that is laid out in parts, where one is.
    pub rows: Option<Box<Rows>>,
    /// Whether a box that is on every page stands where one of them has it in the flow.
    pub stands: bool,
    /// How many bidi paragraphs there are, which is the last one's number
    /// ([`TextRun::paragraph`]).
    pub paragraphs: usize,
    pub warnings: Vec<(Warning, usize)>,
}

/// A table in the column whose header or footer is asked to be on each page that
/// it is on, `css-tables-3` §6.2, and which items its rows are.
#[derive(Clone, Debug)]
pub(crate) struct Repeats {
    /// The table's record in [`Flow::blocks`].
    pub table: usize,
    /// How many records after that are of its columns and column groups.
    pub columns: usize,
    /// Its header, where a page that the table goes on to has it again.
    pub header: Option<Again>,
    /// Its footer, where a page that the table goes on from has it again.
    pub footer: Option<Again>,
    /// The rows between the two: from the first of them to the spacing under the
    /// last.
    pub body: Range<usize>,
    /// The spacing under the table's last row.
    pub end: usize,
    /// Whether one of the two is asked for and is higher than a quarter of the
    /// page.
    pub refused: bool,
}

/// The rows of a table that a page has again, as a flow of their own.
#[derive(Clone, Debug)]
pub(crate) struct Again {
    /// Their group's record, indexing these items.
    pub group: BlockRecord,
    /// Each band with the spacing over it, and the spacing under a footer's last.
    pub items: Vec<Item>,
    /// Where among the items the room begins that they take on such a page.
    pub top: f64,
    /// The room they take: theirs with the spacing on both sides, and the table's
    /// own edge beyond that.
    pub height: f64,
}

impl Again {
    /// Those of the group with the record `group` in `flow`, whose items there are
    /// `items`, where the room of `height` begins at `top` in the column.
    fn of(
        flow: &Flow,
        group: Option<usize>,
        items: Range<usize>,
        top: f64,
        height: Option<f64>,
    ) -> Option<Again> {
        let height = height?;
        let mut group = flow.blocks.get(group?)?.clone();
        group.first = group.first.and_then(|first| first.checked_sub(items.start));
        group.last = group.last.saturating_sub(items.start);
        let items = flow.items.get(items)?.to_vec();
        Some(Again {
            group,
            items,
            top,
            height,
        })
    }

    /// Has them be one under the other from the top of their room on, wherever in the
    /// column they are.
    fn by_themselves(mut self) -> Again {
        let mut y = 0.0;
        for item in &mut self.items {
            item.y = y;
            y += item.height;
        }
        self.top = 0.0;
        self
    }

    /// The top of the first of them and the bottom of the last, in their room.
    pub fn rows(&self) -> (f64, f64) {
        let is_band = |item: &&Item| matches!(item.kind, ItemKind::Rows(_));
        let mut bands = self.items.iter().filter(is_band);
        let first = bands.next();
        let last = bands.next_back().or(first);
        let top = first.map_or(0.0, |item| item.y - self.top);
        let bottom = last.map_or(0.0, |item| item.y + item.height - self.top);
        (top, bottom)
    }
}

/// A table's header and its footer, and the room each takes on a page that has it
/// again.
struct Ends {
    /// How many of the table's rows are its header's.
    header: usize,
    /// Which row is its footer's first, or how many rows there are.
    footer: usize,
    /// Whether what other pages have of the footer is told by the table's first row, as its
    /// columns are: it is laid out by the fixed algorithm (CSS 2.2 §17.5.2.1).
    by_first: bool,
    /// The header's [`Again::height`], where a page has it again.
    above: Option<f64>,
    /// The footer's.
    below: Option<f64>,
    /// [`Repeats::refused`].
    refused: bool,
}

impl Ends {
    /// Which of a table's rows are its header's and its footer's.
    fn of(tree: &TableBox<'_>, rows_of: &[(usize, usize)], by_first: bool) -> Ends {
        let are = |kind: GroupKind| move |row: &&(usize, usize)| tree.groups[row.0].kind == kind;
        let count = rows_of.len();
        let header = rows_of.iter().take_while(are(GroupKind::Header)).count();
        let footer = rows_of.iter().rev().take_while(are(GroupKind::Footer));
        Ends {
            header,
            footer: count - footer.count(),
            by_first,
            above: None,
            below: None,
            refused: false,
        }
    }

    /// Whether the group that a row is in is asked to be on each page that the table is
    /// on (`css-tables-3` §6.2): it has `break-inside: avoid`, and there are rows between
    /// the header and the footer to have it on another page.
    fn asks(&self, tree: &TableBox<'_>, rows_of: &[(usize, usize)], row: usize) -> bool {
        let group = rows_of.get(row).map(|(group, _)| &tree.groups[*group]);
        self.header < self.footer && group.is_some_and(|group| group.keeps_together())
    }

    /// Has the header or the footer be on each page the table is on where it is asked
    /// for and is no higher than a quarter of the `page`. Of the two, `header` says where
    /// its rows end, and `footer` where its own begin and end, each of them with the
    /// spacing under it; there is `spacing` over the first of them as well, and beyond that
    /// the table's own edge of `edges`, its top one and its bottom one.
    fn give_room(
        &mut self,
        header: Option<f64>,
        footer: Option<(f64, f64)>,
        spacing: f64,
        edges: (f64, f64),
        page: f64,
    ) {
        self.above = header.map(|end| edges.0 + spacing + end);
        self.below = footer.map(|(top, end)| spacing + end - top + edges.1);
        for room in [&mut self.above, &mut self.below] {
            if room.is_some_and(|room| room > page / 4.0 + EPSILON) {
                *room = None;
                self.refused = true;
            }
        }
    }

    /// Whether the place over the row `at` is between a header or a footer that
    /// other pages have again and the rows it is of.
    fn kept(&self, at: usize) -> bool {
        (self.above.is_some() && at == self.header) || (self.below.is_some() && at == self.footer)
    }

    /// What [`crate::fragment`] is told of the table, whose record is the first of `table`,
    /// which has as many after it of its columns as the second says, and
    /// whose header's and footer's are `groups`, once its `bands` are items of `flow`: the
    /// spacing over the first is the item `first`, and each band has two. The first row of
    /// its body begins at `body_top` in the column. `copy` has the footer's items where the
    /// ones that other pages have are not its own.
    fn placed(
        &self,
        flow: &Flow,
        (table, columns): (usize, usize),
        groups: [Option<usize>; 2],
        (bands, first): (&[(usize, usize)], usize),
        body_top: f64,
        copy: Option<Vec<Item>>,
    ) -> Option<Repeats> {
        if self.above.is_none() && self.below.is_none() && !self.refused {
            return None;
        }
        let over = |row: usize| first + 2 * bands.partition_point(|band| band.0 < row);
        let (body, foot) = (over(self.header), over(self.footer));
        let end = first + 2 * bands.len();
        // The header is as far over the first row under it as over the body's first.
        let top = body_top - self.above.unwrap_or(0.0);
        let header = Again::of(flow, groups[0], first..body, top, self.above);
        let top = flow.items.get(foot).map_or(0.0, |item| item.y);
        let footer = Again::of(flow, groups[1], foot..end + 1, top, self.below);
        let footer = footer.map(|footer| match (copy, self.by_first) {
            (Some(items), _) => Again { items, ..footer }.by_themselves(),
            (None, true) => footer.by_themselves(),
            (None, false) => footer,
        });
        Some(Repeats {
            table,
            columns,
            header,
            footer,
            body: body + 1..foot,
            end,
            refused: self.refused,
        })
    }
}

/// A table whose columns are ruled: where each is, and what its rows are set in.
#[derive(Clone, Copy)]
struct Ruled<'t> {
    tree: &'t TableBox<'t>,
    grid: &'t Grid,
    /// Every row, in the order they are drawn in.
    rows_of: &'t [(usize, usize)],
    /// [`borders::solid_rows`], or every row where nothing turns on it.
    solid: &'t [bool],
    columns: &'t [f64],
    /// The left edge of each.
    lefts: &'t [f64],
    /// The left edge of the table's content, and how wide it is.
    left: f64,
    width: f64,
    /// How wide what holds the table is.
    containing: f64,
    hspacing: f64,
    vspacing: f64,
    depth: usize,
    avoid: bool,
    /// Whether it is laid out in parts ([`crate::part`]).
    in_parts: bool,
    /// The rows whose place among the others is not told by those over them here, in
    /// ascending order, and what it is ([`SetRows::tops`]).
    begins: &'t [(usize, f64)],
    /// The boxes whose background images its cells have parts of.
    grounds: &'t Grounds,
}

/// How the grounds of a table's boxes are painted under its cells, with the numbers of those
/// that have an image ([`Ground`]).
#[derive(Default)]
struct Grounds {
    /// Of each column of the grid, its column group's and its own.
    columns: Vec<[Option<usize>; 2]>,
    /// Of each row group, where it is split.
    groups: Vec<Option<usize>>,
    /// Of each row group, whether its ground is painted in each of its rows and not in one
    /// piece with its box: there is space between them, or something of a column is seen
    /// through it, which it is over.
    split: Vec<bool>,
    /// Of each row, whether what is under it is painted in each of its cells and not in one
    /// piece ([`Grid::rows_apart`]).
    apart: Vec<bool>,
}

impl Ruled<'_> {
    /// The cell in a slot.
    fn cell(&self, slot: &Slot) -> &BoxNode {
        let cell = &self.tree.groups[slot.group].rows[slot.row].cells[slot.cell];
        cell.content.node()
    }

    /// Where that is, once the rows are `set`.
    fn area(&self, set: &SetRows, slot: &Slot) -> Area {
        Area {
            x: self.lefts[slot.left],
            width: self.width_of(slot),
            top: set.tops[slot.top],
            height: set.height(slot.top, slot.top + slot.rows, self.vspacing),
        }
    }

    /// How wide the cell in a slot is, with the spacing between its columns.
    fn width_of(&self, slot: &Slot) -> f64 {
        self.columns[slot.left..slot.left + slot.columns]
            .iter()
            .sum::<f64>()
            + (slot.columns.saturating_sub(1)) as f64 * self.hspacing
    }

    /// Whether there is something in one of the rows of a band.
    fn is_solid(&self, (from, to): (usize, usize)) -> bool {
        self.solid[from..to].contains(&true)
    }
}

/// Rows of a table whose cells are laid out, by their slots and their rows in the grid.
struct SetRows {
    laid: Vec<Option<Sublayout>>,
    /// How far each cell's content is pushed down inside its own box.
    lead: Vec<f64>,
    heights: Vec<f64>,
    /// Where each row begins, and the last ends: what the rows over it are high, each with
    /// the spacing under it, added up from the first.
    tops: Vec<f64>,
    /// What was met in each row of a table that is laid out in parts.
    seen: Vec<Seen>,
}

impl SetRows {
    /// Where the spacing under a row ends, which is where the next begins but for the ones
    /// that [`Ruled::begins`] names.
    fn under(&self, row: usize, spacing: f64) -> f64 {
        self.tops[row] + (self.heights[row] + spacing)
    }

    /// How high the rows from `from` to `to` are with the spacing between them.
    fn height(&self, from: usize, to: usize, spacing: f64) -> f64 {
        self.heights[from..to].iter().sum::<f64>() + (to - from).saturating_sub(1) as f64 * spacing
    }
}

/// The margins that are adjoining at the current position.
///
/// §8.3.1's whole algorithm, as one object. Nothing here is a special case for
/// a parent, a sibling or an empty box; the three cases are what happens when
/// this is not committed between them.
#[derive(Clone, Debug, Default)]
struct Pending {
    /// A margin position exists here at all, which is true between two block
    /// boxes even when both margins are zero — §13.3.3 breaks *in the vertical
    /// margin*, and a zero margin is still a margin.
    exists: bool,
    /// The largest positive margin adjoining here.
    positive: f64,
    /// The most negative one.
    negative: f64,
    /// The `page-break-before` of each box that begins here and the
    /// `page-break-after` of each that ends here, in the order in which they do.
    breaks: Vec<(Meets, PageBreak)>,
    /// The `page-break-inside: avoid` boxes that are ancestors of **every**
    /// element meeting here, as an intersection built one contribution at a
    /// time.
    ///
    /// Rule B says *"a **common** ancestor of all the elements"*, and a flag
    /// would answer a different question: an ordinary paragraph adjoining the
    /// first child of a `page-break-inside: avoid` figure has no common
    /// ancestor that avoids anything, and a build that ORed the two would
    /// refuse a break at the one margin that is the natural place for one.
    /// `None` means nothing has contributed yet, which is not the same as an
    /// empty intersection.
    avoid_common: Option<Vec<usize>>,
}

/// How a box is at a margin: it begins there, under its own upper margin, or it has
/// ended there, over its lower one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Meets {
    Begins,
    Ends,
}

/// The upper edge of a box, as the last thing in the flow ([`Builder::open_edge`]).
#[derive(Clone, Copy, Debug)]
struct Opened {
    /// The margin over it, or over the edges round it that it is the first thing in.
    over: Option<usize>,
    /// How many items there are with it.
    items: usize,
}

impl Pending {
    /// Takes what is said of a break by the boxes that begin here before one has
    /// ended here: where they are the first thing in a box, each is the first child
    /// of the one before.
    fn take_first(&mut self) -> Vec<PageBreak> {
        let ended = |(meets, _): &(Meets, PageBreak)| *meets == Meets::Ends;
        let first = self.breaks.iter().position(ended);
        let first = self.breaks.drain(..first.unwrap_or(self.breaks.len()));
        first.map(|(_, value)| value).collect()
    }

    /// Takes what is said of a break by the boxes that end here and that none begins
    /// after: where a box ends with them, each is the last child of the next. It is
    /// one value, as they all meet: what one forces, or else what one avoids.
    fn take_last(&mut self) -> Vec<(Meets, PageBreak)> {
        let begins = |(meets, _): &(Meets, PageBreak)| *meets == Meets::Begins;
        let last = self.breaks.iter().rposition(begins);
        let last = self.breaks.split_off(last.map_or(0, |at| at + 1));
        let mut said = None;
        for (_, value) in last {
            said = match (said, value) {
                (Some(said), PageBreak::Auto) => Some(said),
                (Some(said), PageBreak::Avoid) if said != PageBreak::Auto => Some(said),
                _ => Some(value),
            };
        }
        said.map(|value| (Meets::Ends, value)).into_iter().collect()
    }

    fn add(&mut self, margin: f64) {
        self.exists = true;
        if margin >= 0.0 {
            self.positive = self.positive.max(margin);
        } else {
            self.negative = self.negative.min(margin);
        }
    }

    /// Has one margin of `value` stand here in place of those that do, and returns
    /// those: the largest positive one and the most negative.
    fn stand(&mut self, value: f64) -> (f64, f64) {
        let margins = (self.positive, self.negative);
        (self.positive, self.negative) = (value.max(0.0), value.min(0.0));
        margins
    }

    /// Narrows the common-ancestor set by one contributing box.
    fn meet(&mut self, open_avoid: &[usize]) {
        self.avoid_common = Some(match self.avoid_common.take() {
            None => open_avoid.to_vec(),
            Some(previous) => previous
                .into_iter()
                .filter(|block| open_avoid.contains(block))
                .collect(),
        });
    }

    /// Rule B's question: is there a common ancestor that avoids breaking?
    fn avoided_inside(&self) -> bool {
        self.avoid_common
            .as_ref()
            .is_some_and(|blocks| !blocks.is_empty())
    }

    /// §8.3.1: the maximum of the positive margins plus the minimum of the
    /// negative ones. **Not** the maximum of the signed values.
    fn value(&self) -> f64 {
        self.positive + self.negative
    }
}

/// Builds the flow.
struct Builder<'a, M: Metrics> {
    metrics: &'a M,
    limits: &'a Limits,
    budget: &'a mut Budget,
    flow: Flow,
    warnings: HashMap<Warning, usize>,
    y: f64,
    pending: Pending,
    /// The last upper edge of a box, which nothing is under yet where the flow has no
    /// more items than it had then.
    opened: Option<Opened>,
    /// Blocks whose border box is open, innermost last.
    open: Vec<usize>,
    /// Of those, the ones with `page-break-inside: avoid`, which is rule B's
    /// candidate set at the moment a margin is contributed.
    open_avoid: Vec<usize>,
    /// The floats of the formatting context being built, CSS 2.2 §9.5.
    floats: FloatContext,
    /// §9.5.1's rule 5: the lowest border-box top any earlier box has had.
    ceiling_box: f64,
    /// Rule 6: the lowest top any earlier line box has had. Two fields rather
    /// than one running maximum, because they are two rules with two fixtures.
    ceiling_line: f64,
    /// Rule 4: the content top of the block container being filled.
    content_top: f64,
    /// The page box, which is `position: fixed`'s containing block — CSS 2.2
    /// §9.6.1's *"fixed with respect to the page box"*.
    page: (f64, f64),
    /// Whether every box is kept, painted or not ([`Options::framed`]).
    framed: bool,
    /// Whether the very next box [`Builder::block`] lays out has **already**
    /// been taken out of flow.
    ///
    /// A third one-shot slot beside [`Builder::cell`] and [`Builder::flex_pass`]
    /// and for their reason: [`Builder::positioned_box`] lays the box out by
    /// asking `block` for it, and `block` is where the out-of-flow branch is,
    /// so without this the box is taken out of flow for ever. It is `take`n
    /// rather than read, so it applies to exactly one box — a `position:
    /// absolute` figure **inside** a `position: absolute` sidebar is still
    /// taken out of the sidebar's flow, which is §9.6's own rule.
    placed: bool,
    /// Whether the very next box [`Builder::block`] lays out is the one that a flow
    /// of its own is of ([`Builder::sublayout`]): a float, an inline block, a
    /// positioned box, a cell or a flex item.
    ///
    /// Each establishes a block formatting context, so its margins do not collapse
    /// with those of what is in it (CSS 2.2 §8.3.1), and it is as tall as the floats
    /// in it reach (§10.6.7).
    outermost: bool,
    /// How many flows are put aside for the one that is being laid out
    /// ([`Builder::put_aside`]): none where that is the page's own.
    aside: usize,
    /// §9.6's containing blocks: the innermost positioned ancestor, or the
    /// initial containing block where there is none.
    ///
    /// A stack rather than one slot, because *nearest* is the whole of §9.6's
    /// rule: an absolutely positioned figure inside a relatively positioned
    /// chapter inside a relatively positioned book belongs to the chapter.
    positioned: Vec<Anchor>,
    /// What is out of the flow in the one that is being laid out, and in what is set in
    /// that: each waits for its containing block to end, or is placed and waits to be drawn.
    placings: Vec<Placing>,
    /// How high the containing block is of the very next box [`Builder::block`] lays out,
    /// where that is out of the flow and it is known: what the box's height is a percentage
    /// of, and what its `top` and its `bottom` leave some of.
    tall: Option<f64>,
    /// Whether what is laid out is thrown away and laid out once more, being in a box that is
    /// measured by a height which is not known yet. What is out of the flow in it is not laid
    /// out twice then.
    provisional: bool,
    /// How many flows were put aside for a formula that is laid out in a trial, whose layout
    /// is kept ([`Builder::formulas`]): what is round the formula is of a trial's width.
    tried: Option<usize>,
    /// What the table driver has decided about the very next box
    /// [`Builder::block`] lays out, CSS 2.2 §17.5.3 and §17.6.2.
    ///
    /// A cell's used width is its **column's**, whatever the cell's own
    /// `width` says — that is what a column is — and under a collapsing border
    /// model its used borders are the resolved ones, which are not on any
    /// element at all. Neither can be expressed as a computed style, so neither
    /// can arrive through [`consume`].
    ///
    /// It is `take`n rather than read, so it applies to **exactly one box**. A
    /// copy would reach the cell's children, and a cell holding a nested table
    /// would give that table the outer cell's column width and the outer cell's
    /// collapsed borders — a table inside a table that is silently the wrong
    /// size, which is this plan's own definition of the failure worth
    /// preventing.
    cell: Option<CellPass>,
    /// What the flex driver has decided about the very next box
    /// [`Builder::block`] lays out, `css-flexbox-1` §9.
    ///
    /// A second one-shot slot beside [`Builder::cell`] rather than a field on
    /// it, because the two impose **different** things and a shared one would
    /// have to carry a flag saying which: a table cell's margins do not apply
    /// (§17.5.3) and a flex item's do, and a flex item is blockified (§4) and a
    /// cell is not. A build that merged them would zero a flex item's margins,
    /// which is invisible on every fixture written without one.
    flex_pass: Option<FlexPass>,
    /// How wide the containing block of the very next box [`Builder::block`] lays
    /// out is, which is what the box's percentages are of.
    ///
    /// A third one-shot slot, for the boxes that are not laid out in the width of
    /// their containing block: a float, an atomic inline and a positioned box are
    /// laid out in the width found for them, and a cell in its columns'. Asked of
    /// that width, a `width: 50%` that found it is taken a second time.
    holder: Option<Holder>,
    /// Document order, stamped on every run as it is made.
    ///
    /// **Reading order stops being emission order the moment a float exists.**
    /// A float's content is laid out when the float is met and drawn where the
    /// float was placed, which can be a page later than the text that follows
    /// it in the source; without a stamp, the only order available to a reader
    /// of the output is the order the boxes happened to be produced in, and
    /// text conservation — an *ordered* comparison — would fail on a book that
    /// lost nothing at all.
    sequence: usize,
    /// The last number that a [`Ground`] has.
    grounds: usize,
    /// [`Options::line_breaking`].
    breaking: LineBreaking,
    /// [`Options::optical_margins`], how far the lines of the boxes that are open may go, the
    /// innermost of them last, and how far those of the column may that is laid out next.
    optical: Option<f64>,
    fences: Vec<Fence>,
    gap: Option<f64>,
    /// The last bidi paragraph number handed out ([`TextRun::paragraph`]):
    /// one per inline formatting context's text up to a paragraph separator
    /// (a forced break of `Bidi_Class` `B`, [`separates_paragraphs`]), counted
    /// across the whole layout as `sequence` is, so a paragraph's lines are
    /// one number wherever they land.
    paragraphs: usize,
    /// An `inside` list marker waiting for the first line of its list item,
    /// CSS 2.2 §12.5.1 and `css-lists-3` §3.2.
    ///
    /// **It is the list item's first inline box**, so where it lands depends on
    /// what the item's content turns out to be, which is not known when the item
    /// is opened: an item that starts with text sets the marker at the head of
    /// that text's first line, and one that starts with a block sets it on an
    /// anonymous line of its own above the block — §9.2.1.1, the marker being
    /// inline content beside a block sibling. So it is armed by
    /// [`Builder::block`] and `take`n by whichever of those happens first, and
    /// a sub-flow — a float's, a column's — saves and clears it, because a float
    /// that leads a list item is not where its marker goes.
    inside_marker: Option<Piece>,
    /// The explicit bidi levels the inline boxes being gathered open, outermost
    /// first: what each [`Piece`] — and so each [`TextRun`] — carries for the
    /// painter's UAX #9. Bounded by UAX #9's own depth, past which X1 ignores
    /// an embedding anyway ([`Limits::max_embedding_depth`]).
    embeddings: EmbeddingStack,
    /// How many aligned subtrees the inline boxes met so far have begun ([`Subtree`]).
    subtrees: usize,
    /// The lines that go with the text of what is laid out next (CSS 2.2 §16.3.1), those of
    /// the outermost box first.
    decorations: Arc<[Decorating]>,
    /// Whether this is a trial whose lines are measured and thrown away
    /// ([`Builder::measure_content`]).
    trial: bool,
    /// How wide the flow being laid out has turned out to be, where that is what it
    /// is laid out to find. `None` in every other flow, and in one inside it that is
    /// given a width, a float's or a cell's: that counts as the box it is the inside
    /// of.
    measured: Option<Measured>,
    /// [`Builder::measured`] of the very next sub-flow, and what it came to.
    measure: Option<Measured>,
    /// The page that the flow has come to, for what is set to the room that is left on
    /// it. `None` in a flow whose pages nobody knows: one that is laid out apart and
    /// placed as a whole, and one that is not cut into pages.
    reached: Option<Reached>,
    /// The formulas laid out and not yet set, by the address of the node each
    /// was laid out from, which each keeps so that no other can take it.
    ///
    /// A formula is the same whatever room it is given, and the box round one
    /// is laid out several times to find how wide it is — three times for a
    /// table's cell, and again for each table that one stands in. An entry is
    /// taken by the layout that is kept.
    formulas: HashMap<usize, LaidFormula>,
    /// The float contexts of the formatting contexts a scroll container
    /// interrupted, innermost last: CSS 2.2 §9.4.1 makes one a block
    /// formatting context of its own, so its children are placed against a
    /// fresh [`FloatContext`] and the outer one is put back when it closes.
    ///
    /// A stack on the builder rather than a local in [`Builder::block`], for
    /// [`Builder::fill_height`]'s reason: a `FloatContext` in `block`'s frame
    /// is twenty-four bytes at every level of the depth cap.
    outer_floats: Vec<FloatContext>,
    /// The multi-column container whose content is being laid out, where one is.
    columned: Option<Columned>,
    /// What spans the columns of the one whose content the flow has.
    spanners: Vec<Spanner>,
    /// The boxes that clip and are open, **across** sub-flows — a float's, a
    /// cell's, an `inline-block`'s — which [`Builder::subflow`] does not swap: of each,
    /// how many boxes were waiting in its flow when it was opened
    /// ([`Builder::placings`]).
    ///
    /// [`Builder::note_overflow`] reads a box's whole subtree to decide whether
    /// it overflowed, so a clipping box inside a clipping box reads its subtree
    /// twice, and a nest of them reads the innermost content once per level.
    /// That multiplication is the work a book chooses, so the reads are charged
    /// to [`Budget::spend_layout`] — **the nested ones only**: the outermost
    /// clipping box's read is linear in what it contains, the same order as
    /// laying the content out at all, and charging it would be counting the
    /// book's text a second time.
    clipped: Vec<usize>,
    /// A refusal [`Builder::note_overflow`] met, kept until the next box asks
    /// for its budget or the walk ends.
    ///
    /// **Deferred and not returned**, which is a stack measurement: a fallible
    /// call holds a `Result` in the caller's frame, `note_overflow`'s caller
    /// is [`Builder::block`], and a fourth one there overflowed
    /// `a_tree_of_blocks_past_the_depth_cap_is_refused_by_name`'s stack. The
    /// bound is no weaker for it: every box spends from the budget before it
    /// is laid out, so the walk stops at the very next box, having done at
    /// most the one subtree the charge was for.
    deferred: Option<Refusal>,
    /// How far into its own bottom padding a clipped box's kept content
    /// reaches, which [`Builder::clip_tail`] sets and [`Builder::block`]
    /// takes off the bottom edge it emits next, so the border box still ends
    /// at the padding box's used bottom.
    overhang: f64,
    /// The table that is laid out in parts, where one is ([`crate::part`]).
    part: Option<Box<Parts<'a>>>,
}

/// How wide a box's containing block is, where the box is laid out in another width
/// ([`Builder::holder`]).
enum Holder {
    Wide(f64),
    /// It is as wide as what is in it asks for, so that nothing in it is a percentage
    /// of its width.
    Unknown,
}

/// How wide a flow has to be for what is in it, `css-sizing-3` §5
/// ([`Builder::measure_content`]).
///
/// A box counts once it is closed, for what it holds and its own padding, border
/// and margin on both sides, or for the width it states. Where a box stands, and
/// what is done with room to spare, is no part of that, and in a flow that is
/// measured nothing is moved from where it starts ([`Consumed::measured`]).
struct Measured {
    /// Whether the measure is one that nothing reaches, which has everything on as
    /// few lines as it can be, and not one that nothing fits.
    widest: bool,
    /// The boxes that are open, innermost last, over what stands for the one that
    /// holds them all.
    open: Vec<Holding>,
}

/// One open box of a flow that is measured.
#[derive(Default)]
struct Holding {
    /// Where its content starts.
    from: f64,
    /// How wide its content has been so far.
    width: f64,
    /// `min-width` and `max-width`, or for both the width it states.
    held: (Option<f64>, Option<f64>),
    /// Its padding, border and margin on the right.
    after: f64,
}

impl Measured {
    fn new(widest: bool) -> Measured {
        Measured {
            widest,
            open: vec![Holding::default()],
        }
    }

    /// The innermost open box holds something `width` wide.
    fn hold(&mut self, width: f64) {
        if let Some(holding) = self.open.last_mut() {
            holding.width = holding.width.max(width);
        }
    }

    /// Something in the innermost open box goes on to `right`.
    fn reach(&mut self, right: f64) {
        if let Some(holding) = self.open.last_mut() {
            holding.width = holding.width.max(right - holding.from);
        }
    }

    /// The innermost open box is closed, and what holds it has it in it.
    fn close(&mut self) {
        if let Some(inner) = self.open.pop() {
            let width = clamp_size(inner.width, inner.held.0, inner.held.1);
            self.reach(inner.from + width + inner.after);
        }
    }

    fn width(&self) -> f64 {
        self.open.first().map_or(0.0, |holder| holder.width)
    }
}

/// A formula laid out and waiting to be set ([`Builder::formulas`]).
struct LaidFormula {
    /// The node it was laid out from, whose address is its key.
    node: Arc<MathNode>,
    formula: Rc<Formula>,
    /// What laying it out had to report, which setting it does: the trial it
    /// is first laid out in reports nothing.
    warnings: HashMap<Warning, usize>,
}

/// What [`Builder::horizontal`] decided about one block box.
struct Horizontal {
    /// Border-box left edge, never left of the page.
    left: f64,
    /// The used `width`, as a content-box width.
    content_width: f64,
    /// The picture's used size, for a replaced box.
    replaced: Option<(f64, f64)>,
}

/// What laying a subtree out in its own formatting context came to.
///
/// A struct rather than the four-tuple it was, because a float's own flow, its
/// own decorations, the floats **inside** it and its height are four different
/// things and a caller that took the third for the second would compile.
struct Sublayout {
    /// The subtree's own flow, at `x = 0` and `y = 0`.
    items: Vec<Item>,
    /// Its own block records, indexing those items.
    blocks: Vec<BlockRecord>,
    /// Any floats it placed in its own formatting context.
    floats: Vec<FloatRecord>,
    /// What is out of the flow in it.
    placings: Vec<Placing>,
    /// How tall the whole of it came to, margins included.
    height: f64,
}

/// What a flow of its own takes the place of while it is laid out
/// ([`Builder::subflow`]), of which each is the [`Builder`]'s or its
/// [`Flow`]'s field of the name.
///
/// On the heap: a nest of floats, of inline blocks or of positioned boxes has
/// one for each of its levels, which the depth cap is measured in stack against
/// ([`crate::limits::MAX_BOX_DEPTH`]).
struct Aside {
    items: Vec<Item>,
    blocks: Vec<BlockRecord>,
    floats: Vec<FloatRecord>,
    placings: Vec<Placing>,
    /// A table in a flow of its own is no table of the page's, and is cut with
    /// the band, the float or the box that this flow is of: it has nothing on a
    /// page again.
    repeats: Vec<Repeats>,
    /// The floats beside the lines, [`Builder::floats`].
    context: FloatContext,
    y: f64,
    pending: Pending,
    opened: Option<Opened>,
    open: Vec<usize>,
    open_avoid: Vec<usize>,
    ceiling_box: f64,
    ceiling_line: f64,
    content_top: f64,
    inside_marker: Option<Piece>,
    /// A sub-flow is a formatting context of its own and its paragraphs are
    /// their own: an inline-block, a float or a positioned box inside an
    /// isolating span opens no level for the runs inside it, which UAX #9 reads
    /// as one neutral of the line outside.
    embeddings: EmbeddingStack,
    measured: Option<Measured>,
    reached: Option<Reached>,
    fences: Vec<Fence>,
}

/// What the table driver imposes on one cell box. See [`Builder::cell`].
#[derive(Clone, Debug)]
struct CellPass {
    /// The border-box width the cell must take.
    ///
    /// `None` means *ignore the cell's own `width` and take the measure* —
    /// which is what §17.5.2.2's first pass needs, because a cell with `width:
    /// 4em` has a maximum content width decided by its text and not by its
    /// declaration. A build that measured the first pass with the declaration
    /// in place would find every such cell's maximum equal to its minimum and
    /// its column would never grow.
    width: Option<f64>,
    /// The collapsed borders, §17.6.2, already halved. `None` in the separated
    /// model, where a cell's own borders are its own.
    borders: Option<Collapsed>,
}

/// One box's four resolved borders, §17.6.2.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Collapsed {
    width: Sides<f64>,
    style: Sides<BorderStyle>,
    color: Sides<Color>,
}

impl CellPass {
    /// Applies the decision to a consumed style, CSS 2.2 §17.5.3: a cell's
    /// margins do not apply, and its width is its column's.
    fn apply(&self, style: &mut Consumed) {
        style.margin = Sides::all(MarginValue::Length(LengthPercentage::ZERO));
        match self.width {
            Some(width) => {
                style.width = Size::Length(LengthPercentage::Px(width));
                style.box_sizing = BoxSizing::BorderBox;
            }
            None => style.width = Size::Auto,
        }
        if let Some(borders) = self.borders {
            style.border_width = borders.width;
            style.border_style = borders.style;
            style.border_color = borders.color;
        }
    }
}

/// What the flex driver imposes on one item box. See [`Builder::flex_pass`].
///
/// Two variants and not one struct with optional fields, because the two are
/// asked at different times for different reasons and share nothing: the
/// measuring trials want the item's box **taken off** so the number that comes
/// back is its content's, and the real pass wants exact sizes put **on**.
#[derive(Clone, Copy, Debug)]
enum FlexPass {
    /// §9.2's content-size trials. The item's own `width`, margins, padding and
    /// borders are stripped, so [`Builder::measure_content`] returns the
    /// content extent rather than the extent plus whichever of those happen to
    /// be on the left.
    Measure,
    /// The real layout. `width` is a **border-box** size and `height` is a
    /// **content** one, which is the split [`Builder::block`] already has:
    /// `box_sizing` decides the first and the second is compared against the
    /// content height directly.
    Used {
        /// The used border-box width, or `None` to leave the item's own.
        width: Option<f64>,
        /// The used content height, or `None` to leave the item's own.
        height: Option<f64>,
    },
}

impl FlexPass {
    /// Applies the decision to a consumed style, `css-flexbox-1` §3 and §4.
    ///
    /// # §3's `float` rule holds **structurally**, and there is no assignment
    ///
    /// §3 says in as many words that `float` and `clear` *"do not create
    /// floating or clearance for flex items"*, and the first draft of this
    /// function zeroed both here. The injection matrix deleted the assignment
    /// and **nothing failed**, which is the finding rather than a gap in the
    /// fixtures: a float is placed by [`Builder::children`] when a block
    /// container walks its children, and a flex item never goes through that
    /// function at all -- the driver hands each item straight to
    /// [`Builder::sublayout`], which establishes a formatting context with an
    /// empty float set. `clear` is inert for the same reason: there is nothing
    /// in that set to clear.
    ///
    /// So the two assignments were a rule enforced in a place it could not be
    /// reached from, which is milestone 11's finding in the other direction and
    /// is exactly what hides the reachable half. They are gone;
    /// `a_float_declaration_on_a_flex_item_does_nothing` stays and now asserts
    /// the behaviour rather than the assignment.
    ///
    /// # Blockification, and the one half of it that is observable
    ///
    /// §4 blockifies every item's `display`, and in this build only the
    /// `inline-flex` arm changes anything: [`Builder::block`] reads `display`
    /// to ask whether the box is `none`, a `list-item`, a table or a flex
    /// container, and an `inline` or `inline-block` item answers all four the
    /// same way a `block` one does. The `inline-flex` arm is what makes an
    /// inline-flex **item** a block-level flex container rather than an atomic
    /// inline in a line of its own, and
    /// `an_inline_flex_item_is_blockified_and_does_not_warn` is its fixture.
    /// The other two arms are kept because they are what §4 says, and recorded
    /// here as unobservable so a later reader does not go looking for the test.
    fn apply(&self, style: &mut Consumed) {
        style.display = match style.display {
            Display::Inline | Display::InlineBlock => Display::Block,
            Display::InlineFlex => Display::Flex,
            Display::InlineMath => Display::Math,
            other => other,
        };
        match self {
            FlexPass::Measure => {
                style.width = Size::Auto;
                style.height = Size::Auto;
                style.margin = Sides::all(MarginValue::Length(LengthPercentage::ZERO));
                style.padding = Sides::all(LengthPercentage::ZERO);
                style.border_width = Sides::all(0.0);
            }
            FlexPass::Used { width, height } => {
                // Its `auto` margins are the container's to work out.
                for margin in [&mut style.margin.left, &mut style.margin.right] {
                    if *margin == MarginValue::Auto {
                        *margin = MarginValue::Length(LengthPercentage::ZERO);
                    }
                }
                if let Some(width) = width {
                    style.width = Size::Length(LengthPercentage::Px(*width));
                    style.box_sizing = BoxSizing::BorderBox;
                }
                if let Some(height) = height {
                    style.height = Size::Length(LengthPercentage::Px(*height));
                }
            }
        }
    }
}

/// CSS 2.2 §10.8.1 leaves `super` to the user agent — *"the exact offset is
/// not defined"* — and this is the number this build picked, as a fraction of
/// the **parent's** font size, which is the box §10.8 says the offset is
/// proper for the superscripts of.
pub const SUPER_RISE: f64 = 1.0 / 3.0;

/// The same for `sub`, and it is not the same number: a descender has less
/// room under a baseline than an ascender has over it.
pub const SUB_DROP: f64 = 1.0 / 5.0;

/// `middle` needs an x-height and [`crate::Metrics`] does not carry one.
///
/// A face's `sxHeight` is an OS/2 field this crate's trait never asked for,
/// and adding it would change every implementor for one value. Half the font
/// size is the standing approximation, and it is written down **once** so that
/// a milestone which adds the metric has one line to change rather than a
/// search to do.
const X_HEIGHT: f64 = 0.5;

/// One flex item's box, which the document may not contain.
///
/// `css-flexbox-1` §4: *"each contiguous sequence of child text runs is wrapped
/// in an anonymous block container flex item"*. A container written as
/// `<div class="row">text<span>more</span></div>` therefore has **two** items
/// and the first is not an element -- and a build that skipped the anonymous
/// one would drop the text out of the flow entirely, which text conservation
/// would catch and nothing else would.
enum ItemBox<'a> {
    /// A child element.
    Element(&'a BoxNode),
    /// §4's anonymous block container around a run of text.
    ///
    /// Boxed because a `BoxNode` is four hundred bytes of computed style and
    /// an anonymous item is the rare case: an unboxed variant would make every
    /// entry in a container's item vector that size, including the elements.
    Anonymous(Box<BoxNode>),
}

impl ItemBox<'_> {
    fn node(&self) -> &BoxNode {
        match self {
            ItemBox::Element(node) => node,
            ItemBox::Anonymous(node) => node,
        }
    }
}

/// What the driver worked out about one item before any of it was positioned.
struct FlexItem {
    /// §9's inputs, [`flex::resolve`]'s and [`flex::lines`]'s.
    sizes: flex::Item,
    /// `order`, §5.4.
    order: i32,
    /// `align-self`, §8.3, already resolved against the container's
    /// `align-items`.
    align: AlignItems,
    /// Whether the item's cross size property is `auto`, which is §9.4 step
    /// 11's condition for stretching it: an item with a stated height is
    /// **not** stretched however the container is aligned.
    cross_auto: bool,
    /// The cross-axis margin, border and padding.
    cross_extra: f64,
    /// The cross-axis margins alone, which a stretched item's border box has
    /// to give back.
    cross_margins: f64,
    /// The **cross-start** margin on its own.
    ///
    /// Four edge figures and not two, because §8 positions a *margin* box and
    /// a background paints a *border* box, and the two differ by exactly this
    /// on each axis. A build carrying only the totals paints every item that
    /// has an asymmetric margin in the wrong place, which is invisible on every
    /// fixture written with `margin: 0`.
    cross_lead: f64,
    /// The main-axis border and padding, which turns a used content size into
    /// the border-box size [`FlexPass::Used`] takes.
    main_inset: f64,
    /// The main-axis margins.
    main_margins: f64,
    /// The main-start margin on its own.
    main_lead: f64,
    /// Which of its margins are `auto`, as many of what is left as there are (§8.1):
    /// the two on the main axis, the one towards main-start first, and the two on the
    /// cross axis in the same way.
    main_auto: [bool; 2],
    cross_autos: [bool; 2],
}

/// One run of text in an inline formatting context, after phase I.
struct Piece {
    text: String,
    style: Consumed,
    /// The box this piece **is**, where it is not text at all.
    ///
    /// CSS 2.2 §9.2.2's atomic inline-level box: `display: inline-block`. Its
    /// `text` is one U+FFFC OBJECT REPLACEMENT CHARACTER, which is what gives
    /// it a position in the string the line breaker works over and a width the
    /// measure can be asked for — and which never becomes a glyph, so text
    /// conservation never sees it.
    atomic: Option<Atomic>,
    /// The [`BoxNode::anchor`] of the node this piece's text came from.
    anchor: Option<u32>,
    /// Its position in document order. See [`Builder::sequence`].
    order: usize,
    /// Text the source does not contain: an `inside` list marker. Carried to
    /// [`TextRun::generated`], which is what keeps it out of text conservation
    /// and makes the painter mark it an artifact.
    generated: bool,
    /// The bidi levels its inline ancestors open, shared with every piece
    /// and run made under the same ones ([`EmbeddingStack::shared`]). See
    /// [`TextRun::embeddings`].
    embeddings: Arc<[Embedding]>,
    /// Where it stands on its line.
    level: Level,
    /// The inline boxes that it is in, which are on its line with it. `None` where it is
    /// the block container's own.
    enclosing: Option<Arc<Enclosing>>,
    /// The lines that go with it.
    decorations: Arc<[Decorating]>,
}

/// A line that a box draws with its text and with all the text that is in its flow, CSS 2.2
/// §16.3.1's `text-decoration`.
///
/// It is the **box's**: of its colour, as thick and as far from its baseline as its letters
/// have it, whatever the letters over it are like. A block container's is that of the lines
/// in it, which are of its own children as well as of its text.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Decorating {
    line: TextDecoration,
    color: Color,
    font_size: f64,
    /// Where the box's baseline is on the line.
    level: Level,
}

impl Decorating {
    /// Whether nothing of it is seen where `over` is drawn over it.
    fn hidden_by(&self, over: &Self) -> bool {
        let color = over.color;
        color.a == u8::MAX && *over == Self { color, ..*self }
    }
}

/// Where an inline-level box stands on its line, CSS 2.2 §10.8.1.
///
/// `vertical-align` puts a box by the one it is **in**, so what stands in several inline
/// boxes is moved by each of them: this is what they come to.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Level {
    /// How far its baseline is below the line's, or below that of the root of the
    /// `subtree` it is in.
    shift: f64,
    subtree: Option<Subtree>,
}

/// An inline-level box that is aligned with an edge of its line, `vertical-align`'s `top`
/// or `bottom`, and all that is in it but for another such box: §10.8.1's aligned
/// subtree, which goes to that edge as one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Subtree {
    /// Which of them it is, of all that the layout has met ([`Builder::subtrees`]).
    id: usize,
    /// Whether it is the bottom of the line that it is aligned with.
    bottom: bool,
}

/// The aligned subtrees that have something on a line, in the order they were met.
#[derive(Default)]
struct OnLine {
    /// Each with how far it reaches above the baseline of its root, and below it.
    met: Vec<(Subtree, f64, f64)>,
    /// Where in `met` a subtree is, by its number.
    places: BTreeMap<usize, usize>,
}

impl OnLine {
    /// Something of `subtree` reaches `over` and `under` the baseline of its root. Whether
    /// it is the first of it on the line.
    fn reach(&mut self, subtree: Subtree, over: f64, under: f64) -> bool {
        let next = self.met.len();
        let place = *self.places.entry(subtree.id).or_insert(next);
        match self.met.get_mut(place) {
            Some((_, above, below)) => {
                *above = above.max(over);
                *below = below.max(under);
                false
            }
            None => {
                self.met.push((subtree, over, under));
                true
            }
        }
    }

    /// How far the baseline of a subtree's root is below that of a line which reaches
    /// `above` its own baseline and `below` it.
    fn baseline(&self, subtree: Subtree, above: f64, below: f64) -> f64 {
        let place = self.places.get(&subtree.id);
        match place.and_then(|&place| self.met.get(place)) {
            Some((_, _, under)) if subtree.bottom => below - under,
            Some((_, over, _)) => over - above,
            None => 0.0,
        }
    }
}

/// How far the inline boxes that something on a line is in reach, of those that stand where
/// the line's baseline or the root of one subtree puts them.
///
/// §10.8.1 gives a line the height of every inline box that is on it, by the box's own
/// `line-height`, whether or not a letter there is the box's own.
struct Enclosing {
    /// Over the baseline that they are put by, and under it.
    over: f64,
    under: f64,
    subtree: Option<Subtree>,
    /// The boxes that the root of the subtree is in.
    round: Option<Arc<Enclosing>>,
}

/// The box that an inline-level box is in: an inline box, or the block container that the
/// lines are of.
#[derive(Clone, Copy)]
struct Around<'a> {
    style: &'a Consumed,
    level: Level,
    /// It and the inline boxes that it is in. Of the block container that is the strut.
    enclosing: &'a Arc<Enclosing>,
}

/// An inline box whose content is being gathered ([`Builder::open_inline`]).
struct OpenInline {
    level: Level,
    /// It and the inline boxes that it is in.
    enclosing: Arc<Enclosing>,
    /// Whether it opened a bidi level.
    embedded: bool,
    /// The lines that go with the text round it, where it has one of its own.
    round: Option<Arc<[Decorating]>>,
}

/// What an inline formatting context is of: the pieces of its lines, and the boxes in it that
/// are out of the flow.
#[derive(Default)]
struct Gathered<'n> {
    pieces: Vec<Piece>,
    apart: Vec<InLine<'n>>,
}

/// A block container's children, each inline box that has a block in it taken apart
/// ([`Builder::split_inlines`]).
#[derive(Default)]
struct Flattened<'n> {
    nodes: Vec<&'n BoxNode>,
    /// The inline boxes that were taken apart, each with the one that it was in.
    broken: Vec<(&'n BoxNode, Option<usize>)>,
    /// Beside each of the nodes, the innermost of the broken boxes that it was in; or
    /// nothing beside any, where no box was taken apart.
    within: Vec<Option<usize>>,
}

impl<'n> Flattened<'n> {
    fn push(&mut self, node: &'n BoxNode, within: Option<usize>) {
        if !self.broken.is_empty() {
            self.within.resize(self.nodes.len(), None);
            self.within.push(within);
        }
        self.nodes.push(node);
    }

    /// The innermost of the broken boxes that the node at `at` was in.
    fn within(&self, at: usize) -> Option<usize> {
        self.within.get(at).copied().flatten()
    }

    /// The broken box `within` and those that it was in, the outermost first.
    fn chain(&self, mut within: Option<usize>) -> Vec<usize> {
        let mut chain = Vec::new();
        while let Some(broken) = within {
            chain.push(broken);
            within = self.broken.get(broken).and_then(|(_, outer)| *outer);
        }
        chain.reverse();
        chain
    }
}

/// [`Builder::embeddings`]: the levels the inline boxes being gathered open,
/// and the same stack as the pieces carry it.
///
/// **Shared, not copied.** Every piece, and every run cut from it, carries
/// the whole stack, up to [`Limits::max_embedding_depth`] levels of twelve bytes —
/// and a copy each was a kilobyte and a half on every line of a paragraph
/// inside 125 nested isolating spans: a 400 KB paragraph of one-word lines
/// peaked at 855 MB against 259 MB without the spans (review of lane 8C).
/// A stack is made into an [`Arc`] once, when a piece first asks for it, and
/// every piece and run made under the same boxes holds that one. One is kept
/// per level, so closing a box goes back to the stack its parent's pieces
/// already share: a stack is made at most once for each box that opens a
/// level, and once for the context's own.
struct EmbeddingStack {
    open: Vec<Embedding>,
    /// `shared[i]` is `open[..i]` as a piece carries it, once one has asked:
    /// always one longer than `open`.
    shared: Vec<Option<Arc<[Embedding]>>>,
}

impl Default for EmbeddingStack {
    fn default() -> Self {
        Self {
            open: Vec::new(),
            shared: vec![None],
        }
    }
}

impl EmbeddingStack {
    fn len(&self) -> usize {
        self.open.len()
    }

    fn push(&mut self, embedding: Embedding) {
        self.open.push(embedding);
        self.shared.push(None);
    }

    fn pop(&mut self) {
        if self.open.pop().is_some() {
            self.shared.pop();
        }
    }

    /// The open levels as a piece carries them: the one already made for
    /// this level, or a new one kept for the next piece.
    fn shared(&mut self) -> Arc<[Embedding]> {
        let open = &self.open;
        match self.shared.get_mut(open.len()) {
            Some(slot) => Arc::clone(slot.get_or_insert_with(|| Arc::from(open.as_slice()))),
            // Unreachable while `push` and `pop` keep the two in step; a new
            // stack is still the right answer, only not a shared one.
            None => Arc::from(open.as_slice()),
        }
    }
}

/// An atomic inline-level box, CSS 2.2 §9.2.2.
///
/// **Its own formatting context, placed on a line.** An `inline-block` is laid
/// out once, at its own shrink-to-fit width, and then set on the line as a
/// single unit that cannot be broken — which is the whole of what "atomic"
/// means and the whole of the difference from what this build did before, which
/// was to pour its text into the line and lose its width, its height and its
/// vertical margins.
#[derive(Clone, Debug)]
pub(crate) struct Atomic {
    /// Its own flow, at `x = 0` and `y = 0` until the line places it.
    pub items: Vec<Item>,
    /// Its own block records, indexing those items.
    pub blocks: Vec<BlockRecord>,
    /// What is out of the flow in it.
    pub placings: Vec<Placing>,
    /// The **margin-box** width, which is what it takes on the line.
    pub width: f64,
    /// The margin-box height.
    pub height: f64,
    /// From the margin-box top to the baseline it sits on.
    ///
    /// §10.8.1: an inline-block's baseline is *"the baseline of its last line
    /// box"*, and its bottom margin edge where it has none — a box holding one
    /// picture and no text sits on the line rather than hanging from it.
    pub baseline: f64,
}

/// One atomic inline box, placed on a line.
#[derive(Clone, Debug)]
pub(crate) struct InlineBox {
    /// Its own flow, already moved to its `x` on the line.
    pub items: Vec<Item>,
    /// Its records, likewise.
    pub blocks: Vec<BlockRecord>,
    /// What is out of the flow in it, until the line has a place in the one that it is in,
    /// which has them then ([`Builder::adopt`]).
    pub placings: Vec<Placing>,
    /// From the line's baseline to the box's **top**.
    pub dy: f64,
    /// The margin-box height.
    pub height: f64,
    /// The unit the line set for it, `x` already absolute and `y` relative
    /// to the baseline, as the line's runs are: the run of no text that took
    /// the box's place while the line was set ([`crate::AtomicFragment`]).
    pub unit: TextRun,
}

/// Lays a tree out into one continuous column, which is of all that the document has but
/// where the tree is one `part` of a table.
pub(crate) fn build<M: Metrics>(
    root: &BoxNode,
    metrics: &M,
    options: &Options,
    limits: &Limits,
    budget: &mut Budget,
    part: Option<&Part<'_>>,
) -> Result<Flow, Refusal> {
    let mut builder = Builder {
        metrics,
        limits,
        budget,
        flow: Flow::default(),
        warnings: HashMap::new(),
        y: 0.0,
        pending: Pending::default(),
        opened: None,
        open: Vec::new(),
        open_avoid: Vec::new(),
        floats: FloatContext::default(),
        // Nothing is earlier than the first box, and a ceiling of zero would
        // be a claim about the top of the page rather than the absence of one:
        // a book whose first block has a negative top margin starts above the
        // page and a float in it belongs there too.
        ceiling_box: f64::NEG_INFINITY,
        ceiling_line: f64::NEG_INFINITY,
        content_top: 0.0,
        page: (options.width, options.height),
        framed: options.framed,
        placed: false,
        outermost: false,
        aside: 0,
        positioned: vec![Anchor::page((options.width, options.height))],
        placings: Vec::new(),
        tall: None,
        provisional: false,
        tried: None,
        cell: None,
        flex_pass: None,
        holder: None,
        sequence: 0,
        grounds: 0,
        breaking: options.line_breaking,
        optical: options.optical_margins.filter(|margin| margin.is_finite()),
        fences: Vec::new(),
        gap: None,
        paragraphs: 0,
        inside_marker: None,
        embeddings: EmbeddingStack::default(),
        subtrees: 0,
        decorations: Arc::default(),
        trial: false,
        measured: None,
        measure: None,
        reached: options.paginate.then(Reached::default),
        formulas: HashMap::new(),
        outer_floats: Vec::new(),
        columned: None,
        spanners: Vec::new(),
        clipped: Vec::new(),
        deferred: None,
        overhang: 0.0,
        part: part.map(|part| Box::new(Parts::new(part))),
    };
    builder.block(root, options.width, 0.0, 0, false, 0)?;
    if !builder.has_met_parts() {
        builder.refuse_parts(NotInParts::Table);
    }
    builder.end_past();
    if let Some(refusal) = builder.deferred.take() {
        return Err(refusal);
    }
    // The last pending margin is committed so the flow's height includes it,
    // which matters for a book whose last block has a bottom margin: without
    // it the final page is short by that margin and the page count can differ.
    builder.commit_margin();
    builder.end_loose();
    builder.settle_page(options.paginate);
    if let Some(refusal) = builder.deferred.take() {
        return Err(refusal);
    }
    let mut warnings: Vec<(Warning, usize)> = builder.warnings.into_iter().collect();
    // Deterministic order, ruling 4: a `HashMap`'s iteration order is not, and
    // a warning list that changed between runs would change a report.
    crate::sort::by(&mut warnings, |a, b| {
        format!("{:?}", a.0).cmp(&format!("{:?}", b.0))
    });
    let mut flow = builder.flow;
    flow.paragraphs = builder.paragraphs;
    [flow.positioned, flow.fixed] = placing::drawn(builder.placings);
    flow.warnings = warnings;
    Ok(flow)
}

impl<M: Metrics> Builder<'_, M> {
    fn warn(&mut self, warning: Warning) {
        *self.warnings.entry(warning).or_insert(0) += 1;
    }

    /// Pushes an item, advances the flow, and records it against every open
    /// block.
    fn emit(&mut self, height: f64, kind: ItemKind, inside_open: bool) -> usize {
        let index = self.flow.items.len();
        self.flow.items.push(Item {
            y: self.y,
            height,
            kind,
        });
        self.y += height;
        if inside_open {
            for block in &self.open {
                let record = &mut self.flow.blocks[*block];
                if record.first.is_none() {
                    record.first = Some(index);
                }
                record.last = index + 1;
            }
        } else {
            // A margin that has not entered any of the open boxes yet — a
            // block's own top margin collapsing with its parent's — belongs to
            // neither border box, which is what a margin is.
            for block in &self.open {
                let record = &mut self.flow.blocks[*block];
                if record.first.is_some() {
                    record.last = index + 1;
                }
            }
        }
        index
    }

    /// Commits whatever margins are adjoining, if any, and returns the last margin
    /// over what comes next that a page may end at.
    ///
    /// **Between a box's edge and its first child there is no such margin**: §13.3.3
    /// has one between two boxes, and another between a box's content edge and what is
    /// in it where there is a gap, and here there is none — the edge would be left by
    /// itself. What the child says of a break before it is said of one before the box
    /// (`css-break-3` §3.1.1), which is before the edges of all the boxes that it is
    /// the first thing in. So it is with a last child ([`Builder::commit_last`]).
    fn commit_margin(&mut self) -> Option<usize> {
        self.commit(false)
    }

    /// [`Builder::commit_margin`], and where the margins are `cleared`, over
    /// clearance, what is said of a break there is kept for the margin under it
    /// ([`MarginBreak::cleared`]).
    fn commit(&mut self, cleared: bool) -> Option<usize> {
        let items = self.flow.items.len();
        let opened = self.opened.filter(|opened| opened.items == items);
        let over = opened.and_then(|opened| opened.over);
        if !self.pending.exists {
            return over;
        }
        let mut pending = std::mem::take(&mut self.pending);
        if opened.is_some() {
            for value in pending.take_first() {
                self.meet_at(over, value);
            }
        }
        let between = !pending.breaks.is_empty();
        let place = match between {
            true => {
                let values = pending.breaks.iter().map(|(_, value)| *value);
                MarginBreak {
                    cleared,
                    ..MarginBreak::of(values, pending.avoided_inside())
                }
            }
            false => MarginBreak::default(),
        };
        let inside = self.inside_open();
        self.emit(pending.value(), ItemKind::Margin(place), inside);
        self.end_rows_at(items);
        for (_, value) in &pending.breaks {
            self.meet_over_clearance(items, *value);
        }
        if cleared {
            self.pending.breaks = pending.breaks;
        }
        match between {
            true => Some(items),
            false => over,
        }
    }

    /// Commits the margins under a box's last child, inside the box: no break is there
    /// ([`Builder::commit_margin`]), and what is said of one after the child is kept for
    /// the margin under the box.
    fn commit_last(&mut self) {
        let said = self.pending.take_last();
        self.commit_margin();
        self.pending.breaks = said;
    }

    /// Emits a box's upper edge, `height` high, under the margins that are standing over
    /// it.
    #[inline(never)]
    fn open_edge(&mut self, height: f64) {
        let over = self.commit_margin();
        self.emit(height, ItemKind::Edge, true);
        self.opened = Some(Opened {
            over,
            items: self.flow.items.len(),
        });
    }

    /// Has a break value meet the others at the margin `at`, which is in the flow.
    fn meet_at(&mut self, at: Option<usize>, value: PageBreak) {
        let Some(at) = at else {
            return;
        };
        if let Some(Item {
            kind: ItemKind::Margin(place),
            ..
        }) = self.flow.items.get_mut(at)
        {
            place.meet(value);
        }
        self.end_rows_at(at);
        self.meet_over_clearance(at, value);
    }

    /// Has a break value that is met at the margin `at` meet the others at the one over
    /// the clearance that `at` is under, where it is ([`MarginBreak::cleared`]).
    fn meet_over_clearance(&mut self, at: usize, value: PageBreak) {
        let Some(over) = at.checked_sub(2) else {
            return;
        };
        if let Some(Item {
            kind: ItemKind::Margin(place),
            ..
        }) = self.flow.items.get_mut(over)
        {
            if place.cleared {
                place.meet(value);
                self.end_rows_at(over);
            }
        }
    }

    /// Has the spacing under a table's last row, where the margin `at` follows it, say
    /// of a break what that says ([`MarginBreak::ends_rows`]).
    fn end_rows_at(&mut self, at: usize) {
        let pair = self.flow.items.get_mut(at.saturating_sub(1)..=at);
        if let Some([rows, margin]) = pair {
            if let (ItemKind::Margin(rows), ItemKind::Margin(place)) =
                (&mut rows.kind, &margin.kind)
            {
                if rows.ends_rows {
                    rows.allowed_by_a = place.allowed_by_a;
                    rows.allowed_by_b = place.allowed_by_b;
                }
            }
        }
    }

    /// One block-level box.
    #[allow(clippy::too_many_arguments)]
    fn block(
        &mut self,
        node: &BoxNode,
        containing: f64,
        x: f64,
        depth: usize,
        avoid: bool,
        ordinal: usize,
    ) -> Result<(), Refusal> {
        if depth > self.limits.max_depth {
            return Err(Refusal::TooDeep { depth });
        }
        let outermost = std::mem::take(&mut self.outermost);
        let is_cell = self.cell.is_some();
        let Some(style) = self.style_of_block(node, containing) else {
            return Ok(());
        };
        // §9.6: `absolute` and `fixed` are **out of flow**, so the box model
        // below is not this box's -- it never becomes part of the column at
        // all. The branch is here rather than lower for a float's own reason,
        // one screen up in `gather`: everything after this line writes into the
        // flow, and an out-of-flow box must not.
        if matches!(style.position, Position::Absolute | Position::Fixed)
            && !std::mem::take(&mut self.placed)
        {
            return self.positioned_box(node, x, depth, avoid);
        }
        if self.is_across(node) {
            return self.spanner(node, x, depth, avoid);
        }
        self.spend_box()?;
        let avoid = avoid || style.page_break_inside == PageBreakInside::Avoid;

        let margin_top = style.margin_px(Side::Top, containing);
        let margin_bottom = style.margin_px(Side::Bottom, containing);
        let padding = Sides {
            top: style.padding_px(Side::Top, containing),
            right: style.padding_px(Side::Right, containing),
            bottom: style.padding_px(Side::Bottom, containing),
            left: style.padding_px(Side::Left, containing),
        };
        let border = style.border_width;
        // `css-box-3` §4's `box-sizing` and the whole of §10.3's horizontal
        // half. See [`Builder::horizontal`].
        let extra = padding.left + padding.right + border.left + border.right;
        let Horizontal {
            left,
            content_width,
            replaced,
        } = self.horizontal(node, &style, containing, x, extra);
        let border_box_width = content_width + extra;
        // `css-overflow-3` §3.1. The axes it clips, and whether it is a formatting
        // context of its own (CSS 2.2 §9.4.1), as a scroll container is and what a
        // flow of its own is of.
        let clip = Clip::of(&style, replaced.is_some());
        let contained = outermost || clip.any() && style.is_scroll_container();

        let block = self.record_block(node, &style, left, border_box_width);

        // §9.5.2's clearance, which goes **between** the margins already
        // adjoining here and this box's own top margin — so it is introduced
        // before the top margin joins them, and introducing it is what stops
        // the two from collapsing through each other.
        // A box that floats may not stand in goes under those it would overlap.
        let apart = contained
            || replaced.is_some()
            || style.is_table()
            || style.is_flex()
            || style.is_multicol();
        let edges = apart.then_some((left, left + border_box_width));
        self.clear(node, &style, margin_top, edges, containing, depth)?;

        // The top margin joins whatever is adjoining, and the box's
        // `page-break-before` joins the break position that margin is. The
        // avoid set is taken **before** this box is opened, because an element
        // is not its own ancestor.
        self.pending
            .breaks
            .push((Meets::Begins, style.page_break_before));
        if style.is_table() {
            self.break_with_rows(node, false);
        }
        self.pending.meet(&self.open_avoid.clone());
        self.pending.add(margin_top);
        // §9.5.1's rule 5 counts this box from here on. The border-box top is
        // where the margins standing at this position have taken it, which is
        // not `self.y` — they have not been committed yet and will not be
        // until something that is not a margin arrives.
        self.ceiling_box = self.ceiling_box.max(self.y + self.pending.value());

        self.open.push(block);
        let round = self.decorate([node])?;
        if style.page_break_inside == PageBreakInside::Avoid {
            self.open_avoid.push(block);
        }
        // §9.6: a box with a `position` other than `static` is a containing
        // block for its absolutely positioned descendants. So is a transformed
        // box (`css-transforms-1` §2), whose descendants turn with it.
        let anchors = style.position != Position::Static || style.transformed();
        if anchors {
            self.open_anchor(&style, (left, border_box_width), containing, is_cell);
        }
        let floats_before = self.flow.floats.len();
        let placings_before = self.placings.len();
        let edges = Sides {
            top: border.top + padding.top,
            right: border.right + padding.right,
            bottom: border.bottom + padding.bottom,
            left: border.left + padding.left,
        };
        // They are this box's own, but for those of a table with captions: there they are
        // the edges of a box in this one, which begins under the captions (§17.4,
        // [`Builder::captioned`]).
        let mut own = block;
        let is_round = style.is_table() && self.is_captioned(node);
        let is_opened = (edges.top > 0.0 || contained) && !is_round;
        // **And so does a formatting context of its own**, with nothing
        // between the two at all: §8.3.1 says *"margins of elements that
        // establish new block formatting contexts ... do not collapse with
        // their in-flow children"*. An edge of no height is what opens the
        // box's border box here, so the first child's margin is committed
        // **inside** it rather than beside it.
        if is_opened {
            // A border or a padding between the parent and its first child is
            // exactly what stops case 2 from happening, so the margin is
            // committed here and the two do not meet.
            self.open_edge(edges.top);
        }

        let content_x = left + border.left + padding.left;
        let before = self.y;
        // Rule 4's containing block for any float among the children. It is
        // `before` plus the margins standing here rather than `before` itself,
        // for the reason above: an uncommitted margin has not moved `self.y`
        // yet and it will.
        let outer_top = std::mem::replace(&mut self.content_top, before + self.pending.value());
        self.open_clip(clip, contained);
        self.arm_marker(node, &style, ordinal);
        if let Some(size) = replaced {
            self.replaced_content(block, node, &style, (edges.left, edges.top), size);
        } else if let Content::Math(formula) = &node.content {
            self.math(formula, &style, content_x, content_width, containing, depth)?;
        } else if style.is_table() {
            // CSS 2.2 §17. Everything above this line -- the margins, the
            // border, the padding, `width`, `box-sizing`, the page-break
            // properties -- is the ordinary block box a table also is, and
            // reusing it is what stops a table from being a second, quietly
            // different, box model.
            own = self.table(
                node,
                &style,
                content_x,
                content_width,
                depth,
                avoid,
                block,
                edges,
            )?;
        } else if style.is_flex() {
            // `css-flexbox-1` §9, and the same sentence as the table above it:
            // a flex container is an ordinary block box on the outside. An
            // `inline-flex` arrives here only as an atomic inline's inside
            // ([`Builder::atomic_inline`]) or blockified — floated, positioned,
            // the root, a flex item — and in every one of those a flex
            // container is what it is.
            self.flex(node, &style, content_x, content_width, depth, avoid)?;
        } else if style.is_multicol() {
            // `css-multicol-1`, and the same sentence a third time: a
            // multi-column container is an ordinary block box on the outside,
            // and everything above this line is that box.
            self.columns(node, &style, content_x, content_width, depth, avoid)?;
        } else {
            self.children(
                node,
                None,
                &style,
                content_x,
                content_width,
                depth,
                avoid,
                block,
            )?;
        }
        self.disarm_marker();
        self.undecorate(round);
        self.content_top = outer_top;
        if contained {
            self.leave_context(&style, is_cell);
        }
        let begins = match is_opened {
            true => before,
            false => self.content_start(own, is_round.then_some(edges.top)),
        };

        // §10.6.3's height and §10.7's clamp. See [`Builder::fill_height`].
        self.fill_height(
            &style,
            self.y - begins + self.over_rows(own),
            own,
            (floats_before, placings_before),
            Past::of(&style, clip, is_cell),
            padding.bottom,
        );

        let bottom_edge = edges.bottom - std::mem::take(&mut self.overhang);
        if bottom_edge > 0.0 {
            self.commit_last();
            self.emit(bottom_edge, ItemKind::Edge, true);
        }
        if own != block {
            self.open.pop();
        }
        self.open.pop();
        if let Some(measured) = &mut self.measured {
            measured.close();
        }
        if anchors {
            self.settle_block(&style, block);
        }
        if style.page_break_inside == PageBreakInside::Avoid {
            self.open_avoid.pop();
        }
        self.offset_relative(&style, block, floats_before, content_x, before, containing);
        if clip.any() {
            self.note_overflow(block, clip, floats_before, &border);
        }
        if anchors {
            self.positioned.pop();
        }

        // The bottom margin joins the next adjoining position. When the box had
        // no border, no padding, no content and no height, its top margin is
        // still sitting in the same accumulator — which is case 3, collapsing
        // through, with no code of its own.
        self.pending
            .breaks
            .push((Meets::Ends, style.page_break_after));
        if style.is_table() {
            self.break_with_rows(node, true);
        }
        self.pending.meet(&self.open_avoid.clone());
        self.pending.add(margin_bottom);

        // The marker of a `list-item` is generated content and goes on the
        // box's first line, which is why it is placed after the children.
        // An `inside` one went into that line as its first inline box instead.
        if style.display == Display::ListItem
            && style.list_style_position == ListStylePosition::Outside
        {
            self.marker(node, &style, block, (content_x, content_width), ordinal);
        }
        Ok(())
    }

    /// The style a block box is laid out by, or nothing for one of `display:
    /// none`: what its percentages are of, what measures it, and what the table
    /// or the flex container round it has decided for it, each of which is for
    /// this one box alone.
    ///
    /// **On the heap, and made in a frame of its own.** [`Builder::block`] holds
    /// it while the box's content is laid out, once for every level of the
    /// document, and its bytes are most of a frame that the depth cap is
    /// measured in stack against ([`crate::limits::MAX_BOX_DEPTH`]).
    #[inline(never)]
    fn style_of_block(&mut self, node: &BoxNode, containing: f64) -> Option<Box<Consumed>> {
        let mut style = Box::new(self.style_of(node));
        match self.holder.take() {
            Some(Holder::Wide(containing)) => style.percentages_of(containing),
            Some(Holder::Unknown) if self.measured.is_none() => style.percentages_unknown(),
            _ => {}
        }
        self.as_measured(node, &mut style);
        if style.is_none() {
            return None;
        }
        // Exactly one box, and the one the table driver just decided about.
        // See [`Builder::cell`].
        if let Some(pass) = self.cell.take() {
            pass.apply(&mut style);
        }
        if let Some(height) = self.tall.take() {
            let stretches = !placing::has_its_own_height(node, &style);
            crate::position::heights_in(&mut style, height, containing, stretches);
        }
        style.take_content_heights(containing);
        if let Some(pass) = self.flex_pass.take() {
            pass.apply(&mut style);
        }
        Some(style)
    }

    /// Writes a block box's record, `x` and `width` its border box, and says
    /// which it is. What it has in it is filled in as it is laid out.
    #[inline(never)]
    fn record_block(&mut self, node: &BoxNode, style: &Consumed, x: f64, width: f64) -> usize {
        let border = style.border_width;
        let painted = style.background_color.a != 0
            || border.top > 0.0
            || border.right > 0.0
            || border.bottom > 0.0
            || border.left > 0.0
            || draws_beyond_its_border(style);
        let record = BlockRecord {
            x,
            width,
            first: None,
            last: 0,
            tail: 0,
            background: style.background_color,
            border_width: border,
            border_style: style.border_style,
            border_color: style.border_color,
            painted: painted && style.visible,
            replaced: None,
            dy: 0.0,
            anchor: node.anchor,
            order: Some(self.order()),
            paint: style.paint.clone(),
            clip: Clip::NONE,
            ground: Ground::None,
        };
        let block = self.flow.blocks.len();
        self.flow.blocks.push(record);
        self.fence(block, style);
        block
    }

    /// Has the break values of a table's first row, or with `after` of its last,
    /// meet with the table's own ([`table::breaks_outside`]).
    ///
    /// Never inlined, for [`Builder::disarm_marker`]'s reason: what it asks of the
    /// table's rows is in a frame of its own rather than in `block`'s.
    #[inline(never)]
    fn break_with_rows(&mut self, table: &BoxNode, after: bool) {
        let meets = match after {
            true => Meets::Ends,
            false => Meets::Begins,
        };
        let values = table::breaks_outside(table, after);
        self.pending
            .breaks
            .extend(values.map(|value| (meets, value)));
    }

    /// A block box's used width and left edge: CSS 2.2 §10.3.3, §10.3.4 and
    /// §10.4, with `css-box-3`'s `box-sizing`, and the picture's size where
    /// the box is replaced.
    ///
    /// **A method and not sixty lines inside [`Builder::block`]**, and the
    /// reason is [`Builder::offset_relative`]'s: `block` recurses once per
    /// level of the document and its frame is what the depth cap is measured
    /// in stack against. These locals — two margins, a closure, a stated, a
    /// tentative and a used width, the picture — were `block`'s own until the
    /// overflow milestone needed room in that frame, and
    /// `a_tree_of_blocks_past_the_depth_cap_is_refused_by_name` overflowed
    /// until they moved here.
    #[inline(never)]
    fn horizontal(
        &mut self,
        node: &BoxNode,
        style: &Consumed,
        containing: f64,
        x: f64,
        extra: f64,
    ) -> Horizontal {
        let margin_left = style.margin_px(Side::Left, containing);
        let margin_right = style.margin_px(Side::Right, containing);
        // `css-box-3` §4: `content-box` measures `width` as the content, and
        // `border-box` measures it as content plus padding plus border. The
        // difference is invisible on a box with neither, which is why a fixture
        // for it must have both.
        //
        // **`css-ui-3` §5.1 puts `min-width` and `max-width` inside the same
        // sentence**: `border-box` measures *"the width and height ... and the
        // respective min/max properties"* from the border box, so the
        // conversion is one closure over all three rather than a special case
        // for `width`. A build that converted `width` and not `max-width` gets
        // every `box-sizing: border-box; max-width: 40em` figure wrong by the
        // padding and the page looks entirely reasonable.
        let to_content = |specified: f64| {
            match style.box_sizing {
                tinker_pdf_css::property::BoxSizing::ContentBox => specified,
                tinker_pdf_css::property::BoxSizing::BorderBox => specified - extra,
            }
            .max(0.0)
        };
        let auto_width = (containing - margin_left - margin_right - extra).max(0.0);
        let stated_width = match style.width {
            Size::Auto => None,
            Size::Length(length) => Some(to_content(resolve_length(length, containing))),
        };
        // CSS 2.2 §3.1's replaced element, sized here rather than by everything
        // below it. §10.3.4 says so in one sentence — *"the used value of
        // `width` is determined as for inline replaced elements"* — and
        // §10.6.2's title lists block-level replaced boxes beside inline ones,
        // so one call answers both axes for every `display` a picture can have.
        //
        // **Before `is_table`, `is_flex` and `is_multicol` below**, which is
        // `css-display-3` §2.2: *"replaced elements ... ignore the inner
        // display type"*. `img { display: flex }` is a block-level picture and
        // not an empty flex container, and a build that asked `is_flex` first
        // would produce the second.
        let replaced = replaced_box(node, style, containing);
        // §10.4: the tentative used width comes from §10.3, and then the whole
        // of §10.3 is *"applied again"* with `max-width` as the width, and
        // again with `min-width`. `style::clamp_size` is that order, which is
        // not `f64::clamp`: a `min-width` larger than the `max-width` wins.
        let tentative = stated_width.unwrap_or(auto_width);
        let least = crate::style::min_length(style.min_width, Some(containing)).map(to_content);
        let most = crate::style::max_length(style.max_width, Some(containing)).map(to_content);
        let table = replaced.is_none() && style.is_table();
        let content_width = match replaced {
            Some((width, _)) => width,
            // Measured, a box is held to them once it is known what is in it.
            None if self.measured.is_some() && stated_width.is_none() && !table => tentative,
            None => clamp_size(tentative, least, most),
        };
        // §10.3.3: with a used width that is not `auto`, two `auto` margins
        // centre the box, one takes the whole of the leftover, and with none it is
        // put on the right. An `auto` width that §10.4's clamp has narrowed reaches
        // this too, and that is §10.4's own instruction rather than an extra rule:
        // the second pass runs *"as if `width` were the clamped value"*, and by then
        // it is not `auto`. A table's own width is found later, and its margins have
        // what is left then ([`Builder::table`]).
        //
        // §10.3.4 sends a block-level replaced box through §10.3.3's margin
        // rules with the width §10.3.2 gave it, which is never `auto` — so two
        // `auto` margins centre a picture exactly as they centre a `<div>` with
        // a stated width.
        let definite = replaced.is_some() || stated_width.is_some() || content_width < tentative;
        let left = match definite {
            true => {
                let spare = containing - margin_left - margin_right - (content_width + extra);
                x + margin_left + spare.max(0.0) * leading_share(style)
            }
            false => x + margin_left,
        };
        // Never past the page's own edge, where nothing of it could be read. A flow of its
        // own is placed as a whole, and what stands out of it on its left is not off the page.
        let placed = match self.aside {
            0 => left.max(0.0),
            _ => left,
        };
        // A box that a negative margin draws out of its containing block is not too wide for it.
        let drawn_out = margin_left.min(0.0) + margin_right.min(0.0) + (placed - left);
        if content_width + extra + drawn_out > containing + 0.001 {
            self.warn(Warning::ContentOverflowedPage);
        }
        let left = placed;
        if let Some(measured) = &mut self.measured {
            let stated = replaced.is_some() || stated_width.is_some();
            let own = stated.then_some(content_width);
            measured.open.push(Holding {
                from: left + style.border_width.left + style.padding_px(Side::Left, containing),
                width: 0.0,
                // A table is as wide as its columns, of which its own width is only
                // the least ([`Builder::table`]).
                held: match table {
                    true => (None, None),
                    false => (own.or(least), own.or(most)),
                },
                after: style.padding_px(Side::Right, containing)
                    + style.border_width.right
                    + margin_right,
            });
        }
        Horizontal {
            left,
            content_width,
            replaced,
        }
    }

    /// §10.6.3's `height`, §10.7's clamp, and the padding that makes the flow
    /// as tall as the box said it was.
    ///
    /// **A method and not fifteen lines inside [`Builder::block`]**, and the
    /// reason is [`Builder::offset_relative`]'s below, word for word: `block`
    /// recurses once per level of the document and its frame is what the depth
    /// cap is measured in stack against. The four locals this holds went back
    /// into `block` for one edit and
    /// `a_tree_of_blocks_past_the_depth_cap_is_refused_by_name` overflowed the
    /// stack again.
    ///
    /// A height that is more than the content comes to, a `min-height` or a
    /// `height`, is honoured by padding the flow out to it. One that is less, a
    /// `height` or a `max-height`, is the box's all the same, and `past` says what
    /// becomes of the content beyond it: it is taken out of the column, which goes
    /// on from the box's edge, and is hidden there ([`Builder::clip_tail`]) or goes
    /// on beside what is after the box ([`Builder::go_beyond`]).
    ///
    /// The percentages resolve against `None` for §10.5's reason: this box's
    /// containing block has an `auto` height at this point in the pass, so a
    /// percentage `min-height` or `max-height` behaves as `auto` and `none`.
    ///
    /// **The margin under the last child is some of that height, or is under the
    /// box.** §8.3.1 has it be adjoining the box's own where the box's computed
    /// `height` is `auto` and neither padding nor border is between the two, and
    /// §10.7 that a `min-height` or a `max-height` changes nothing of that.
    /// Otherwise it is in the box: it adds nothing to a height that is stated, and
    /// there is no more of it than that has room for.
    fn fill_height(
        &mut self,
        style: &Consumed,
        content_height: f64,
        block: usize,
        before: (usize, usize),
        past: Past,
        padding_bottom: f64,
    ) {
        let stated_height = definite_height(style);
        let min_height = crate::style::min_length(style.min_height, None);
        let max_height = crate::style::max_length(style.max_height, None);
        let has_lower_edge = padding_bottom + style.border_width.bottom > 0.0;
        let adjoins = stated_height.is_none() && !has_lower_edge;
        // Before there is anything in the box what stands here is over it.
        let is_under = self.flow.blocks[block].first.is_some();
        let margin = match is_under && !adjoins {
            true => self.pending.value(),
            false => 0.0,
        };
        let tentative = stated_height.unwrap_or(content_height + margin);
        let wanted = crate::style::clamp_size(tentative, min_height, max_height);
        let gap = wanted - content_height;
        // As high as its content with the margin, which goes in with the lower edge.
        let is_left = stated_height.is_none() && has_lower_edge && wanted == tentative;
        if gap > 0.0 && !is_left {
            let held = margin.min(gap);
            let margins = match is_under {
                true => self.pending.stand(held),
                false => (0.0, 0.0),
            };
            let inside = self.pending.avoided_inside();
            let said = self.pending.take_last();
            let ended = self.pending.exists && self.pending.breaks.is_empty();
            self.commit_margin();
            self.pending.breaks = said;
            if let Some(Item {
                kind: ItemKind::Margin(over),
                ..
            }) = self.flow.items.last_mut()
            {
                // Between the last child, or a table's last row, and the content
                // edge there is a gap, which goes on to the next page by itself.
                over.allowed_by_a |= over.ends_rows || ended;
                over.allowed_by_b |= ended && !inside;
            }
            if gap > held {
                self.emit(gap - held, ItemKind::Edge, true);
            }
            if adjoins && margins != (0.0, 0.0) {
                (self.pending.positive, self.pending.negative) = margins;
                self.pending.exists = true;
            }
            return;
        }
        if is_under && !adjoins && !is_left {
            self.pending.stand(0.0);
        }
        if content_height > wanted + EPSILON {
            let cut = self.y - content_height + wanted;
            match past {
                Past::Hidden(clip) => {
                    self.clip_tail(block, before.0, (cut, cut + padding_bottom), clip);
                }
                // How high a flow is that is measured is nothing to how wide it is, and a
                // negative margin under the last child takes the edge up by itself.
                Past::Seen if self.measured.is_none() && !is_left => {
                    self.go_beyond(block, cut, before);
                }
                Past::Seen | Past::Kept => {}
            }
        }
    }

    /// Where the content of a block box that no edge opened begins, which is
    /// what its used height is measured from.
    ///
    /// **Not where the cursor stood when the box was opened**, as it is where
    /// one did. Without a top border, padding or formatting context of its
    /// own, a box's top margin collapses with the margins adjoining it — its
    /// first child's, the previous sibling's — and §8.3.1's collapsed margin
    /// is committed by the box's first content, **outside** its border box
    /// ([`Builder::commit_margin`]). The box's first item is then where its
    /// border box begins, and counting the margin as content made a box of
    /// `height: 6px` and a four-point margin two points tall. Under a clip
    /// that put [`Builder::clip_tail`]'s cut above the box's own first line,
    /// which hid that line's ink and hid the rest of its text at a height
    /// above it.
    ///
    /// A box with no item at all has no content, whatever margins were
    /// committed while it was open: they were committed outside it.
    ///
    /// The box of a table under its captions is opened later than the one that
    /// is round both, and begins with the `edge` that it has, if any.
    #[inline(never)]
    fn content_start(&self, block: usize, edge: Option<f64>) -> f64 {
        self.flow.blocks[block]
            .first
            .and_then(|first| self.flow.items.get(first))
            .map_or(self.y, |item| item.y + edge.unwrap_or(0.0))
    }

    /// A box that clips, opened: a scroll container's fresh float context
    /// (see [`Builder::outer_floats`]) and its place among the open clipping boxes
    /// (see [`Builder::clipped`]).
    ///
    /// Never inlined, for [`Builder::disarm_marker`]'s reason: the context it
    /// moves is a value in its own frame rather than in `block`'s.
    #[inline(never)]
    fn open_clip(&mut self, clip: Clip, contained: bool) {
        if contained {
            let outer = std::mem::take(&mut self.floats);
            self.outer_floats.push(outer);
        }
        if clip.any() {
            self.clipped.push(self.placings.len());
        }
    }

    /// A scroll container's own block formatting context, closed: CSS 2.2
    /// §9.4.1's three consequences that are not the clip.
    ///
    /// 1. The last child's bottom margin is committed **inside** the box, which
    ///    is §8.3.1's *"do not collapse with their in-flow children"* at the
    ///    bottom as the zero-height edge [`Builder::block`] emits is at the
    ///    top.
    /// 2. §10.6.7: with an `auto` height, *"if the element has any floating
    ///    descendants whose bottom margin edge is below the element's bottom
    ///    content edge, then the height is increased to include those
    ///    edges"* — which is what `overflow: hidden` round a floated picture is
    ///    written for, and the reason a book writes it.
    ///    The `height` of a table's cell is the least that it has (§17.5.3), so it is
    ///    as high as they reach whatever that says.
    /// 3. The float context the box interrupted is put back, so the floats it
    ///    placed are nobody else's to flow round.
    #[inline(never)]
    fn leave_context(&mut self, style: &Consumed, is_cell: bool) {
        self.commit_last();
        let inner = std::mem::replace(
            &mut self.floats,
            self.outer_floats.pop().unwrap_or_default(),
        );
        if definite_height(style).is_some() && !is_cell {
            return;
        }
        if let Some(bottom) = inner.clearance_bottom(Clear::Both) {
            if bottom > self.y + EPSILON {
                self.emit(bottom - self.y, ItemKind::Edge, true);
            }
        }
    }

    /// CSS 2.2 §9.5: *"The border box of a table, a block-level replaced element, or an
    /// element in the normal flow that establishes a new block formatting context (such
    /// as an element with `overflow` other than `visible`) must not overlap the margin box
    /// of any floats in the same block formatting context"*, and *"if necessary,
    /// implementations should clear the said element by placing it below any
    /// preceding floats"*. A flex container (`css-flexbox-1` §3) and a multi-column one
    /// (`css-multicol-1` §2) are such elements.
    ///
    /// **The *should*, and not the *may* that follows it.** §9.5 also permits
    /// placing the box beside the floats, narrowed, *"if there is sufficient
    /// space"*, and leaves *sufficient* undefined; a browser narrows. This
    /// build clears, which is the sentence's own first answer: the box keeps
    /// the width its containing block gives it and starts below the floats it
    /// would have overlapped. A float that only begins below the box's top
    /// edge is not looked for, since this box's height is not known yet.
    ///
    /// Returns where the floats end that the box is to be under, whose border box is
    /// between `edges` and has its top at `top`.
    #[inline(never)]
    fn beside_floats(
        &mut self,
        node: &BoxNode,
        style: &Consumed,
        edges: (f64, f64),
        top: f64,
        containing: f64,
        depth: usize,
    ) -> Result<Option<f64>, Refusal> {
        self.budget.spend_layout(self.floats.len())?;
        let (mut left, mut right) = edges;
        let (lo, hi) = self
            .floats
            .band(top, top + 1.0, f64::NEG_INFINITY, f64::INFINITY);
        if lo == f64::NEG_INFINITY && hi == f64::INFINITY {
            return Ok(None);
        }
        // Where a float stands over the edge that a table starts at, it does not matter how
        // wide the table is.
        let starts_in_one = lo > left + EPSILON && leading_share(style) == 0.0;
        let is_table = style.is_table() && !matches!(node.content, Content::Replaced(_));
        if is_table && !starts_in_one {
            (left, right) = self.table_edges(node, style, edges, containing, depth)?;
        }
        Ok(match lo > left + EPSILON || hi < right - EPSILON {
            true => self.floats.clearance_bottom(Clear::Both),
            false => None,
        })
    }

    /// Where the left and the right edge of a table's border box are, which would be
    /// between `edges` if it were an ordinary block: §17.5.2.2 has it as wide as its
    /// columns, and that is known once its cells have been measured ([`Builder::table`]).
    fn table_edges(
        &mut self,
        node: &BoxNode,
        style: &Consumed,
        (left, right): (f64, f64),
        containing: f64,
        depth: usize,
    ) -> Result<(f64, f64), Refusal> {
        let margins =
            style.margin_px(Side::Left, containing) + style.margin_px(Side::Right, containing);
        if style.width == Size::Auto && self.is_in_parts(node) {
            // It is as wide as what holds it ([`Builder::table`]).
            return Ok((left, right));
        }
        if let Size::Length(_) = style.width {
            // The width it states is the least it has.
            self.holder = self.holds(containing);
            let least = self.measure_content(node, 0.0, depth, false)? - margins;
            return Ok((left, right.max(left + least)));
        }
        let width = self.float_width(node, style, containing, depth, false, None)? - margins;
        let left = left + (right - left - width).max(0.0) * leading_share(style);
        Ok((left, left + width))
    }

    /// **The content past a clipping box's used height, taken back out of the
    /// flow**, `css-overflow-3` §3.1.
    ///
    /// The flow is one column whose `y` never goes backwards, so a box shorter
    /// than its content cannot be drawn with the content running on under the
    /// next box: everything is placed in order. What a block-axis clip makes
    /// possible is to take out what the clip would hide. `edges` is the
    /// content box's bottom edge and the padding box's: every item that begins
    /// at or below the second leaves the column, the one that straddles it is
    /// kept and shortened to end there (its ink is cut at the same edge by the
    /// page's clip, not here), and the cursor goes back to wherever the kept
    /// content ends — the content edge at the least. What the kept content
    /// reaches into the bottom padding is [`Builder::overhang`], taken off the
    /// bottom edge, so the box's bottom padding, border and margin, and the
    /// next box, follow the used height whatever was kept.
    ///
    /// **Out of the column, and not out of the book.** The items that left are
    /// kept as an out-of-flow record of no height at the padding edge, which
    /// follows the last item kept wherever pages break it
    /// ([`FloatRecord::follows`]), with
    /// every run in them **laid out and not painted** — CSS 2.2 §11.2's
    /// `visibility: hidden`, which is what a clip that hides all of a run makes
    /// it — so the text is still the layout's, in its reading order, and text
    /// conservation stays an equality rather than learning an exception. The
    /// floats this box's content placed below the padding edge are hidden the
    /// same way where they stand, and the margins still adjoining, which
    /// belonged to the last child, are dropped: a margin is not content.
    ///
    /// Its work is charged by [`Builder::note_overflow`], which runs over the
    /// same subtree once the box is closed and is the one fallible call of the
    /// two: `block`'s frame holds one `Result` for both.
    #[inline(never)]
    fn clip_tail(&mut self, block: usize, floats_before: usize, edges: (f64, f64), clip: Clip) {
        let (cut, line) = edges;
        let Some(first) = self.flow.blocks[block].first else {
            return;
        };
        // The box's own first item is always kept: it is its top edge, or
        // the zero-height one a scroll container opens with, or its first
        // line, and a box with no first item has no border box to draw.
        let from = (first + 1).min(self.flow.items.len());
        let keep = from
            + self.flow.items[from..]
                .iter()
                .position(|item| item.y >= line - EPSILON)
                .unwrap_or(self.flow.items.len() - from);
        self.hide_spanners(keep);
        let mut tail = self.flow.items.split_off(keep);
        if !tail.is_empty() {
            hide(&mut tail, &mut [], Some(line));
            // The current flow's own list of records beside the column, so a
            // sub-flow — a float's, a cell's, a measuring trial's — carries
            // its hidden tail with it and translates it where it goes.
            //
            // **Before every record this box's content made, and not after
            // them.** A clipping descendant's hidden tail is already among
            // them, and it is the *end* of that descendant's content, while
            // this tail begins with whatever of the same content the
            // descendant kept below this cut — one text node's lines on both
            // sides, under one reading-order stamp, which the page's stable
            // sort cannot put back in order. Both end up at this padding
            // edge, so the order they are drawn in is the order they read
            // in. Nothing else among them can share a stamp with this tail
            // (a float's text is its own nodes'), and a hidden record paints
            // nothing, so the move changes no ink.
            //
            // **After the last item kept, and not at a height**: see
            // [`FloatRecord::follows`].
            let at = floats_before.min(self.flow.floats.len());
            self.flow.floats.insert(
                at,
                FloatRecord {
                    items: tail,
                    blocks: Vec::new(),
                    top: line,
                    bottom: line,
                    pushable: false,
                    follows: Some(keep),
                    stamp: 0,
                    within: None,
                },
            );
        }
        let mut end = cut;
        if let Some(last) = self.flow.items.last_mut() {
            if last.y + last.height > line {
                last.height = (line - last.y).max(0.0);
            }
            end = last.y + last.height;
        }
        for record in &mut self.flow.blocks[block..] {
            match record.first {
                Some(head) if head >= keep => {
                    record.first = None;
                    record.last = 0;
                }
                _ => record.last = record.last.min(keep),
            }
        }
        for open in &self.open {
            let record = &mut self.flow.blocks[*open];
            record.last = record.last.min(keep);
        }
        // A descendant's tail that followed an item this cut took away follows
        // this tail now: what came before it is in this one, which the insert
        // above put ahead of it.
        for float in &mut self.flow.floats[floats_before..] {
            let taken = float.follows.is_some_and(|after| after > keep);
            if taken || float.top >= line - EPSILON {
                hide(&mut float.items, &mut float.blocks, Some(line));
                float.top = line;
                float.bottom = line;
            }
            if let Some(after) = float.follows.as_mut() {
                *after = (*after).min(keep);
            }
        }
        self.pending = Pending::default();
        self.ceiling_box = self.ceiling_box.min(line);
        self.ceiling_line = self.ceiling_line.min(line);
        self.y = end.min(line);
        if self.y < cut {
            self.emit(cut - self.y, ItemKind::Edge, true);
        }
        self.overhang = (self.y - cut).max(0.0);
        self.flow.blocks[block].clip = clip;
    }

    /// Whether a clipping box's content reached past its padding box, and so
    /// whether its clip removes anything at all.
    ///
    /// Horizontally: every run, every atomic inline, every descendant box and
    /// every float its content placed, against the padding box's two sides —
    /// a word longer than the measure, a table wider than its container, a
    /// list marker hung outside it. Vertically: the floats, which §10.6.7
    /// contains only under an `auto` height, and what a relative offset has
    /// moved; the in-flow content past a stated one is
    /// [`Builder::clip_tail`]'s, which marks the box itself. And on all four
    /// sides what is out of the flow and has its containing block in the box or
    /// is the box's own: the clip is none of any other's (§11.1.1).
    ///
    /// **Extents, not ink**, which is `css-overflow-3` §2.2's scrollable
    /// overflow rather than §2.1's ink overflow: an italic's overhang past
    /// the last advance is not measured, so a box whose text fits exactly
    /// writes no clip and the overhang is drawn.
    ///
    /// It also closes the count [`Builder::open_clip`] opened, and charges the
    /// subtree's size where the box is nested in another clipping box —
    /// for this read and for [`Builder::clip_tail`]'s, which covered the same
    /// items.
    #[inline(never)]
    fn note_overflow(
        &mut self,
        block: usize,
        clip: Clip,
        floats_before: usize,
        border: &Sides<f64>,
    ) {
        let placings_before = self.clipped.pop().unwrap_or(self.placings.len());
        let record = &self.flow.blocks[block];
        let first = record.first.unwrap_or(self.flow.items.len());
        let last = record.last.min(self.flow.items.len());
        let held = self.flow.items.get(first..last).unwrap_or_default();
        if !self.clipped.is_empty() {
            let spent = self.budget.spend_layout(
                held.len()
                    + beyond::size(held)
                    + (self.flow.blocks.len() - block)
                    + (self.flow.floats.len() - floats_before)
                    + self.placings.len().saturating_sub(placings_before),
            );
            if let Err(refusal) = spent {
                self.deferred.get_or_insert(refusal);
                return;
            }
        }
        if first >= last {
            return;
        }
        // What boxes in it have past their own height is cut off where its own is.
        let is_cut = clip.y && {
            let tail = &self.flow.items[last - 1];
            let edge = tail.y + tail.height - border.bottom;
            beyond::cut_off(&mut self.flow.items[first..last], edge)
        };
        let record = &self.flow.blocks[block];
        if record.clip.any() {
            return;
        }
        let left = record.x + border.left - EPSILON;
        let right = record.x + record.width - border.right + EPSILON;
        // Where the items are, which is not where a relative offset has them drawn.
        let edges = |first: usize, last: usize| {
            let tail = &self.flow.items[last - 1];
            (self.flow.items[first].y, tail.y + tail.height)
        };
        let (top, bottom) = edges(first, last);
        let (top, bottom) = (top + border.top - EPSILON, bottom - border.bottom + EPSILON);
        let mut reach = Reach::default();
        let mut down = is_cut;
        reach.items(&self.flow.items[first..last]);
        for descendant in &self.flow.blocks[block + 1..] {
            let Some(from) = descendant.first else {
                continue;
            };
            reach.span(descendant.x, descendant.x + descendant.width);
            let moved = descendant.dy - record.dy;
            if moved != 0.0 && from < descendant.last {
                let (over, under) = edges(from, descendant.last);
                down |= over + moved < top || under + moved > bottom;
            }
        }
        for float in &self.flow.floats[floats_before..] {
            reach.items(&float.items);
            for record in &float.blocks {
                reach.span(record.x, record.x + record.width);
            }
            down |= float.bottom > bottom;
        }
        let placings = self.placings.iter().skip(placings_before);
        for extent in placings.filter_map(Placing::reaches) {
            reach.span(extent.left, extent.right);
            down |= extent.top - record.dy < top || extent.bottom - record.dy > bottom;
        }
        let across = reach.lo < left || reach.hi > right;
        if (clip.x && across) || (clip.y && down) {
            self.flow.blocks[block].clip = clip;
        }
    }

    /// [`Budget::spend_box`], after any refusal [`Builder::note_overflow`]
    /// deferred.
    fn spend_box(&mut self) -> Result<(), Refusal> {
        if let Some(refusal) = self.deferred.take() {
            return Err(refusal);
        }
        self.budget.spend_box()
    }

    /// A replaced box's one flow item and the picture recorded against it.
    ///
    /// **A method and not fifteen lines inside [`Builder::block`]**, and the
    /// reason is [`Builder::offset_relative`]'s below, word for word: `block`
    /// recurses once per level of the document and its frame is what the depth
    /// cap is measured in stack against. Written inline, this took
    /// `a_tree_of_blocks_past_the_depth_cap_is_refused_by_name` from a named
    /// refusal to a stack overflow a second time. The fixture found it again;
    /// this is where the frame went.
    ///
    /// A replaced box has no children to lay out — CSS 2.2 §3.1 puts its
    /// content *"outside the scope of the CSS formatting model"* — so the flow
    /// gets one item of the used height and the picture is recorded against the
    /// box that item belongs to: an edge that no page ends in, and in everything
    /// else what a border and a padding are, which is what makes a picture
    /// float-placeable and band-placeable for free.
    ///
    /// **`visibility` gates the picture and not the box.** CSS 2.2 §11.2 makes
    /// `visibility: hidden` a box that is laid out and not painted, which is
    /// exactly what `painted` does for a background, and a picture is ink like
    /// any other.
    fn replaced_content(
        &mut self,
        block: usize,
        node: &BoxNode,
        style: &Consumed,
        inset: (f64, f64),
        size: (f64, f64),
    ) {
        if size.1 > 0.0 {
            self.commit_margin();
            self.emit(size.1, ItemKind::Picture, true);
        }
        self.flow.blocks[block].replaced = style.visible.then_some(ReplacedPaint {
            left: inset.0,
            top: inset.1,
            width: size.0,
            height: size.1,
            anchor: node.anchor,
        });
    }

    /// CSS 2.2 §9.4.3's offset, applied once the box is closed.
    ///
    /// **A method and not five lines inside [`Builder::block`]**, which is not
    /// a style choice: `block` recurses once per level of the document and its
    /// frame is what the depth cap is measured in stack against. Five more
    /// locals in it took `a_tree_of_blocks_past_the_depth_cap_is_refused_by_name`
    /// from a named refusal to a stack overflow — the cap counted the same
    /// depth and the frames no longer fitted. The fixture found it; this is
    /// where the frame went.
    #[allow(clippy::too_many_arguments)]
    fn offset_relative(
        &mut self,
        style: &Consumed,
        block: usize,
        floats_before: usize,
        content_x: f64,
        before: f64,
        containing: f64,
    ) {
        // §9.4.3, and `css-position-3` §3.4 for the second value: `sticky` is
        // offset by how far its nearest scrollport has scrolled, and a
        // paginated document has no scrollport, so §3.4's own answer is that it
        // *"is the same as `relative`"*. Not a degradation -- the value of a
        // parameter this medium does not have.
        //
        // **The offset is applied to the ink and not to the flow.** §9.4.3 says
        // it *"does not affect the layout of any other box"*, and here that is
        // load-bearing rather than merely true: this module is one column whose
        // `y` never goes backwards, and a box moved up by `top: -10px` would
        // put an item above the one before it.
        if !matches!(style.position, Position::Relative | Position::Sticky) {
            return;
        }
        {
            let against = crate::position::Containing {
                left: content_x,
                top: before,
                width: containing,
                height: None,
            };
            let (dx, dy) = crate::position::relative_offset(&style.inset, &against);
            if dx != 0.0 || dy != 0.0 {
                let range = self.flow.blocks[block]
                    .first
                    .map(|first| (first, self.flow.blocks[block].last));
                if let Some((first, last)) = range {
                    shift(&mut self.flow.items[first..last], dx, dy);
                }
                // Every record from this box's own onwards is this box or a
                // descendant of it: records are pushed in tree order and this
                // box's siblings do not exist yet.
                for record in &mut self.flow.blocks[block..] {
                    record.x += dx;
                    record.dy += dy;
                }
                // A float inside a relatively positioned box moves with it, and
                // the floats from this box's onwards are exactly the ones it
                // placed -- the same tree-order argument as the records.
                for float in &mut self.flow.floats[floats_before..] {
                    shift(&mut float.items, dx, dy);
                    for record in &mut float.blocks {
                        record.x += dx;
                        record.dy += dy;
                    }
                }
                self.move_placed(dx, dy);
            }
        }
    }

    /// A block container's children: block-level ones recursed into, runs of
    /// inline-level ones wrapped in an anonymous block box.
    ///
    /// `run`, where it is given, stands in for `node`'s own children: a run of
    /// a multi-column container's children between two spanners, laid out in
    /// the container's box **without a copy of the container** — see
    /// [`Builder::column_run`].
    #[allow(clippy::too_many_arguments)]
    fn children(
        &mut self,
        node: &BoxNode,
        run: Option<&[BoxNode]>,
        style: &Consumed,
        content_x: f64,
        content_width: f64,
        depth: usize,
        avoid: bool,
        block: usize,
    ) -> Result<(), Refusal> {
        let content = match run {
            Some(run) => Written::Children(run),
            None => match &node.content {
                // Neither has children the flow sets: [`Builder::block`] has
                // each laid out by itself.
                Content::Replaced(_) | Content::Math(_) => Written::Replaced,
                Content::Text(source) => Written::Text(source),
                Content::Children(written) => Written::Children(written),
            },
        };
        match content {
            // Unreachable: [`Builder::block`] sizes a replaced box and emits
            // its one item before the dispatch that calls this, for
            // `css-display-3` §2.2's reason. An arm rather than a `_`, so that
            // a fourth kind of content cannot be added without this file
            // deciding what a block container does with it.
            Written::Replaced => Ok(()),
            Written::Text(source) => {
                self.text_block(node, source, style, block, content_x, content_width)
            }
            Written::Children(written) => {
                // §9.2.1.1: an inline box holding a block-level box is split
                // round it, which is this container's child list with that
                // inline box's children standing in its place.
                let mut flattened = Flattened::default();
                self.split_inlines(written, depth, None, &mut flattened)?;
                let children = flattened.nodes.as_slice();
                let styles: Vec<Consumed> = children.iter().map(|c| self.consumed(c)).collect();
                // An internal table box has no table round it here, and the
                // anonymous one that it gets (§17.2.1 rule 9) is block-level.
                let is_block = |s: &Consumed| s.is_block_level() || s.is_internal_table();
                let any_block = styles.iter().any(|s| !s.is_none() && is_block(s));
                if !any_block {
                    let all = 0..children.len();
                    let content = (content_x, content_width);
                    return self.inline_context(&flattened, all, style, block, content, depth);
                }
                // §9.2.1.1: block-level and inline-level siblings, so the runs
                // of inline content are wrapped in anonymous block boxes. The
                // anonymous box inherits nothing of its own — it is not an
                // element — so its line boxes take the container's own
                // `text-align`, `text-indent` and strut.
                let mut run: Vec<usize> = Vec::new();
                let content = (content_x, content_width);
                // Counted as the children are walked rather than recomputed per
                // item: `ordinal` used to scan the whole child list for each
                // list item, which is `O(children^2)` for one long list.
                let mut ordinal = 0usize;
                // §17.2.1 rule 9's run, once it has been wrapped.
                let mut wrapped_until = 0usize;
                for (index, (&child, child_style)) in children.iter().zip(&styles).enumerate() {
                    if index < wrapped_until {
                        continue;
                    }
                    if child_style.is_none() {
                        continue;
                    }
                    if child_style.is_internal_table() {
                        // §17.2.1 rule 9, **the ninth generation step**: an
                        // internal table box whose parent is not a table is
                        // wrapped, with its consecutive internal siblings, in
                        // an anonymous table. Without it a stray `<tr>` is
                        // neither block-level nor inline-level and generates
                        // nothing at all -- which loses a row of a book rather
                        // than misplacing it.
                        if !run.is_empty() {
                            self.anonymous(&flattened, &run, style, block, content, depth)?;
                            run.clear();
                        }
                        let end = table::misparented_run(children, index);
                        self.budget.spend_box()?;
                        let round = self.decorate_broken(&flattened, index)?;
                        self.misparented(
                            node,
                            &children[index..end],
                            content_width,
                            content_x,
                            depth,
                            avoid,
                        )?;
                        self.undecorate(round);
                        wrapped_until = end;
                        continue;
                    }
                    if child_style.float != Float::None {
                        // The inline content standing before a float is set
                        // first, and that is not §9.2.1.1's doing — a float is
                        // not block-level and does not on its own make an
                        // anonymous box. It is document order's: the float's
                        // text is stamped where it is laid out, and laying it
                        // out before the words that precede it in the source
                        // would put those words after it in every reading of
                        // the output.
                        if !run.is_empty() {
                            self.anonymous(&flattened, &run, style, block, content, depth)?;
                            run.clear();
                        }
                        self.float_box(
                            child,
                            child_style,
                            content_width,
                            content_x,
                            depth + 1,
                            avoid,
                        )?;
                        continue;
                    }
                    if child_style.is_block_level() {
                        if !run.is_empty() {
                            self.anonymous(&flattened, &run, style, block, content, depth)?;
                            run.clear();
                        }
                        // An `inside` marker with no inline content before the
                        // block: its own anonymous line, §9.2.1.1.
                        self.marker_line(style, block, content_x, content_width)?;
                        let here = ordinal;
                        if child_style.display == Display::ListItem {
                            ordinal += 1;
                        }
                        let round = self.decorate_broken(&flattened, index)?;
                        self.block(child, content_width, content_x, depth + 1, avoid, here)?;
                        self.undecorate(round);
                    } else {
                        run.push(index);
                    }
                }
                if !run.is_empty() {
                    self.anonymous(&flattened, &run, style, block, content, depth)?;
                }
                Ok(())
            }
        }
    }

    /// A block whose content is one text node: one inline formatting context
    /// of one piece.
    ///
    /// **A function of its own for the stack's sake**, as
    /// [`Builder::misparented`] is: [`Builder::children`] is in the frame of
    /// every level of the block recursion, and an unoptimised build gives every
    /// local of every arm its own slot whichever arm runs — a [`Piece`] holds a
    /// whole [`Consumed`]. Kept here, the bytes are spent only by the arm that
    /// needs them, and `a_tree_of_blocks_past_the_depth_cap_is_refused_by_name`
    /// keeps its margin under the depth cap as the computed style grows.
    #[inline(never)]
    fn text_block(
        &mut self,
        node: &BoxNode,
        source: &str,
        style: &Consumed,
        block: usize,
        content_x: f64,
        content_width: f64,
    ) -> Result<(), Refusal> {
        let mut pieces = Vec::new();
        let mut collapser = Collapser::new();
        let round = self.decorate_lines(style)?;
        self.lead_with_marker(&mut pieces);
        let language = style.language.as_ref().map(Language::as_str);
        let text =
            collapser.push_transformed(source, style.white_space, style.text_transform, language);
        pieces.push(Piece {
            text,
            style: style.clone(),
            anchor: node.anchor,
            order: self.order(),
            atomic: None,
            generated: false,
            embeddings: Arc::default(),
            level: Level::default(),
            enclosing: None,
            decorations: Arc::clone(&self.decorations),
        });
        self.decorations = round;
        self.lines(&pieces, &[], style, block, content_x, content_width)
    }

    /// CSS 2.2 §9.2.1.1: *"when an inline box contains an in-flow block-level
    /// box, the inline box (and its inline ancestors within the same line box)
    /// are broken around the block-level box"*. A child list in which an
    /// inline box holds such a box — at any depth through inline boxes — is
    /// returned with that inline box replaced by its own children, recursively,
    /// so the caller's run of inline content ends at the block and a new one
    /// begins after it: the content before and after are anonymous block boxes
    /// of their own, and the block is a block between them. The text keeps its
    /// own computed style and anchor, and each child is kept with the boxes
    /// that it was in, which its parts of the line are still in
    /// ([`Builder::inline_context`]) and whose lines go with the text of the
    /// block as well; what is lost is the inline box's own box — a
    /// background, border or horizontal margin on the `<span>` — which this
    /// build does not draw on an inline box in any case.
    ///
    /// An inline box with no such descendant is left whole, and the search
    /// that found so is linear in it and is not charged: the gather that sets
    /// it next walks the same nodes. **Inside a box that splits**, every node a
    /// search visits is charged to the layout work, because there the same
    /// nested inline boxes are searched once per level that splits.
    #[inline(never)]
    fn split_inlines<'n>(
        &mut self,
        children: &'n [BoxNode],
        depth: usize,
        within: Option<usize>,
        out: &mut Flattened<'n>,
    ) -> Result<(), Refusal> {
        for child in children {
            let splits = self.holds_block(child, depth + 1, within.is_some())?;
            match &child.content {
                Content::Children(inner) if splits => {
                    let broken = out.broken.len();
                    out.broken.push((child, within));
                    self.split_inlines(inner, depth + 1, Some(broken), out)?;
                }
                _ => out.push(child, within),
            }
        }
        Ok(())
    }

    /// Whether `node` is a non-atomic inline box with an in-flow block-level
    /// box inside it, reached through inline boxes only — an inline-block, a
    /// picture, a float and an absolutely positioned box are each a boundary.
    fn holds_block(
        &mut self,
        node: &BoxNode,
        depth: usize,
        charged: bool,
    ) -> Result<bool, Refusal> {
        if depth > self.limits.max_depth {
            return Err(Refusal::TooDeep { depth });
        }
        let style = &node.style;
        if style.display != Display::Inline || style.float != Float::None {
            return Ok(false);
        }
        let Content::Children(children) = &node.content else {
            return Ok(false);
        };
        if charged {
            self.budget.spend_layout(children.len())?;
        }
        for child in children {
            let inner = &child.style;
            let in_flow = inner.float == Float::None
                && !matches!(inner.position, Position::Absolute | Position::Fixed);
            let block_level = matches!(
                inner.display,
                Display::Block | Display::ListItem | Display::Table | Display::Flex | Display::Math
            );
            if (in_flow && block_level) || self.holds_block(child, depth + 1, charged)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// §17.2.1 rule 9's anonymous table round a run of misparented internal
    /// table boxes, laid out as the block it is. A function of its own for
    /// [`Builder::text_block`]'s reason: the wrapper is a whole [`BoxNode`].
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn misparented(
        &mut self,
        node: &BoxNode,
        run: &[&BoxNode],
        content_width: f64,
        content_x: f64,
        depth: usize,
        avoid: bool,
    ) -> Result<(), Refusal> {
        let wrapper = anonymous_table(&node.style, run);
        self.block(&wrapper, content_width, content_x, depth + 1, avoid, 0)
    }

    /// One anonymous block box holding a run of inline-level siblings.
    fn anonymous(
        &mut self,
        children: &Flattened<'_>,
        run: &[usize],
        style: &Consumed,
        block: usize,
        content: (f64, f64),
        depth: usize,
    ) -> Result<(), Refusal> {
        self.budget.spend_box()?;
        self.inline_context(children, run.iter().copied(), style, block, content, depth)
    }

    /// CSS 2.2 §9.4.2's inline formatting context: the lines of the `run` of a block
    /// container's children, its own `style` round them, from `content`'s left edge over
    /// its width.
    ///
    /// A child that was in inline boxes which a block broke is still in them, and one is
    /// opened once for all its children that follow each other here.
    ///
    /// In a frame of its own, for [`Builder::text_block`]'s reason.
    #[inline(never)]
    fn inline_context(
        &mut self,
        children: &Flattened<'_>,
        run: impl Iterator<Item = usize>,
        style: &Consumed,
        block: usize,
        (content_x, content_width): (f64, f64),
        depth: usize,
    ) -> Result<(), Refusal> {
        let mut gathered = Gathered::default();
        let round = self.decorate_lines(style)?;
        self.lead_with_marker(&mut gathered.pieces);
        let mut collapser = Collapser::new();
        let mut opened: Vec<(usize, Box<Consumed>, OpenInline)> = Vec::new();
        let (over, under) = self.extents(style);
        let strut = Arc::new(Enclosing {
            over,
            under,
            subtree: None,
            round: None,
        });
        let container = Around {
            style,
            level: Level::default(),
            enclosing: &strut,
        };
        for at in run {
            let within = children.within(at);
            if within != opened.last().map(|(broken, ..)| *broken) {
                let chain = children.chain(within);
                self.budget.spend_layout(opened.len() + chain.len())?;
                let same = opened.iter().zip(&chain);
                let same = same.take_while(|((open, ..), next)| open == *next).count();
                for (.., open) in opened.drain(same..).rev() {
                    self.close_inline(open);
                }
                for &broken in &chain[same..] {
                    let Some((node, _)) = children.broken.get(broken) else {
                        continue;
                    };
                    let own = self.consumed_apart(node);
                    let open = self.open_inline(&own, node.anchor, around(&opened, container))?;
                    opened.push((broken, own, open));
                }
            }
            let Some(child) = children.nodes.get(at) else {
                continue;
            };
            self.gather(
                child,
                around(&opened, container),
                &mut gathered,
                &mut collapser,
                depth + 1,
                content_x,
                content_width,
            )?;
        }
        for (.., open) in opened.into_iter().rev() {
            self.close_inline(open);
        }
        self.decorations = round;
        let Gathered { pieces, apart } = gathered;
        self.lines(&pieces, &apart, style, block, content_x, content_width)
    }

    /// The lines that go with what is laid out next with `own` over them.
    fn with_line(&mut self, own: Decorating) -> Result<Arc<[Decorating]>, Refusal> {
        let others = self.decorations.iter().copied();
        let others = others.filter(|other| !other.hidden_by(&own));
        let now: Arc<[Decorating]> = others.chain([own]).collect();
        self.budget.spend_layout(now.len() - 1)?;
        Ok(now)
    }

    /// What is laid out next is in the block-level or internal table `boxes` too, the
    /// outermost first, or in inline ones that a block has broken: their lines go with its
    /// text. What went with it is handed back, for [`Builder::undecorate`]; `None` where no
    /// box has a line.
    #[inline(never)]
    fn decorate<'n>(
        &mut self,
        boxes: impl IntoIterator<Item = &'n BoxNode>,
    ) -> Result<Option<Arc<[Decorating]>>, Refusal> {
        let mut round = None;
        for node in boxes {
            if node.style.text_decoration == TextDecoration::None {
                continue;
            }
            let now = self.with_line(Decorating {
                line: node.style.text_decoration,
                color: node.style.color,
                // That of the block container whose lines of text they are
                // ([`Builder::decorate_lines`]).
                font_size: 0.0,
                level: Level::default(),
            })?;
            let before = std::mem::replace(&mut self.decorations, now);
            round.get_or_insert(before);
        }
        Ok(round)
    }

    /// The same, of the inline boxes that the one at `at` of `children` breaks.
    #[inline(never)]
    fn decorate_broken(
        &mut self,
        children: &Flattened<'_>,
        at: usize,
    ) -> Result<Option<Arc<[Decorating]>>, Refusal> {
        let chain = children.chain(children.within(at));
        self.budget.spend_layout(chain.len())?;
        let broken = chain.iter().filter_map(|&at| children.broken.get(at));
        self.decorate(broken.map(|(node, _)| *node))
    }

    /// What was laid out in the boxes of a [`Builder::decorate`] is done with.
    fn undecorate(&mut self, round: Option<Arc<[Decorating]>>) {
        if let Some(round) = round {
            self.decorations = round;
        }
    }

    /// The lines of text of a block `container` begin: what the blocks round them draw is
    /// drawn as the letters of the `container` have it. What went with what is round them is
    /// handed back.
    fn decorate_lines(&mut self, container: &Consumed) -> Result<Arc<[Decorating]>, Refusal> {
        if self.decorations.is_empty() {
            return Ok(Arc::default());
        }
        self.budget.spend_layout(self.decorations.len() - 1)?;
        let own = self.decorations.iter().map(|block| Decorating {
            font_size: container.font_size,
            ..*block
        });
        let own = own.collect();
        Ok(std::mem::replace(&mut self.decorations, own))
    }

    /// The lines that go with what is in an inline box of `style` that stands at `level`,
    /// where it has one of its own.
    fn decorated(
        &mut self,
        style: &Consumed,
        level: Level,
    ) -> Result<Option<Arc<[Decorating]>>, Refusal> {
        if style.text_decoration == TextDecoration::None {
            return Ok(None);
        }
        let own = Decorating {
            line: style.text_decoration,
            color: style.color,
            font_size: style.font_size,
            level,
        };
        self.with_line(own).map(Some)
    }

    /// An inline box is opened round what is gathered next, in the box `around` it: what is
    /// in it stands where `vertical-align` puts the box, and carries the bidi level that the
    /// box opens (`css-writing-modes-3` §2.2: one whose `unicode-bidi` is not `normal` does).
    ///
    /// Neither is so of a box that is no inline one. A block container's `embed` and
    /// `isolate` do nothing and its `plaintext` is its paragraphs' (see [`Builder::line`]),
    /// and the `vertical-align` of a cell is of the cell in its row. The line that the box
    /// draws goes with all of its text.
    fn open_inline(
        &mut self,
        style: &Consumed,
        anchor: Option<u32>,
        around: Around<'_>,
    ) -> Result<OpenInline, Refusal> {
        let embedding = (!style.is_block_level())
            .then(|| embedding_of(style, anchor))
            .flatten()
            .filter(|_| self.embeddings.len() < self.limits.max_embedding_depth);
        if let Some(embedding) = embedding {
            self.embeddings.push(embedding);
        }
        let (level, enclosing) = match style.display {
            Display::Inline => {
                let level = self.level_of(style, None, around);
                (level, self.enclosing_with(style, level, around))
            }
            _ => (around.level, Arc::clone(around.enclosing)),
        };
        let now = self.decorated(style, level)?;
        Ok(OpenInline {
            level,
            enclosing,
            embedded: embedding.is_some(),
            round: now.map(|now| std::mem::replace(&mut self.decorations, now)),
        })
    }

    /// An inline box is closed ([`Builder::open_inline`]).
    fn close_inline(&mut self, open: OpenInline) {
        if open.embedded {
            self.embeddings.pop();
        }
        self.undecorate(open.round);
    }

    /// How far an inline box of `style` reaches over its baseline and under it: as its font
    /// has it, and by half of what its line height is more than that on either side
    /// (§10.8.1).
    fn extents(&self, style: &Consumed) -> (f64, f64) {
        let vertical = self.metrics.vertical(&style.font());
        let leading = (style.line_height - vertical.height()) / 2.0;
        (vertical.ascent + leading, vertical.descent + leading)
    }

    /// The boxes that what is in an inline box of `style` is in, which stands at `level` in
    /// the one `around` it.
    fn enclosing_with(&self, style: &Consumed, level: Level, around: Around<'_>) -> Arc<Enclosing> {
        let (over, under) = self.extents(style);
        let (over, under) = (over - level.shift, under + level.shift);
        let outer = around.enclosing;
        if level.subtree != outer.subtree {
            return Arc::new(Enclosing {
                over,
                under,
                subtree: level.subtree,
                round: Some(Arc::clone(outer)),
            });
        }
        if over <= outer.over && under <= outer.under {
            return Arc::clone(outer);
        }
        Arc::new(Enclosing {
            over: over.max(outer.over),
            under: under.max(outer.under),
            subtree: outer.subtree,
            round: outer.round.clone(),
        })
    }

    /// Where an inline-level box of `style` stands on its line, from where the box `around`
    /// it does: §10.8.1's eight values. `atomic` is what is in one that is no inline box.
    ///
    /// Positive is **down**, because that is the direction this module's `y` runs. §10.8.1
    /// states its lengths the other way up — a positive `vertical-align` length *raises* the
    /// box — so the one place the sign is flipped is the arm that reads the length.
    fn level_of(&mut self, style: &Consumed, atomic: Option<&Atomic>, around: Around<'_>) -> Level {
        let parent = around.style;
        // `text-top`, `text-bottom` and `middle` are stated against the **content area**,
        // which is the font's box and not the inline box: the half-leading is part of the
        // line's height and not part of the letters. An atomic box has no such distinction —
        // its margin box is all there is.
        let own = |metrics: &M| match atomic {
            Some(atomic) => (atomic.baseline, atomic.height - atomic.baseline),
            None => {
                let vertical = metrics.vertical(&style.font());
                (vertical.ascent, vertical.descent)
            }
        };
        let shift = match style.vertical_align {
            VerticalAlign::Baseline => 0.0,
            VerticalAlign::Sub => SUB_DROP * parent.font_size,
            VerticalAlign::Super => -SUPER_RISE * parent.font_size,
            // *"the top of the box with the top of the parent's content area"*, which for
            // the block container is that of §10.8.1's strut.
            VerticalAlign::TextTop => {
                own(self.metrics).0 - self.metrics.vertical(&parent.font()).ascent
            }
            VerticalAlign::TextBottom => {
                self.metrics.vertical(&parent.font()).descent - own(self.metrics).1
            }
            // *"the vertical midpoint of the box with the baseline of the parent box plus
            // half the x-height of the parent"*.
            VerticalAlign::Middle => {
                let (over, under) = own(self.metrics);
                -(X_HEIGHT * parent.font_size) / 2.0 - (under - over) / 2.0
            }
            VerticalAlign::Length(LengthPercentage::Px(px)) => -px,
            // A percentage is of this element's own `line-height` and `style::consume` has
            // already resolved it to one, so this arm is unreachable rather than unhandled.
            VerticalAlign::Length(LengthPercentage::Percent(_)) => 0.0,
            // Aligned with the line box, which does not exist yet: [`Builder::line`] knows
            // where it goes.
            VerticalAlign::Top | VerticalAlign::Bottom => {
                self.subtrees += 1;
                return Level {
                    shift: 0.0,
                    subtree: Some(Subtree {
                        id: self.subtrees,
                        bottom: style.vertical_align == VerticalAlign::Bottom,
                    }),
                };
            }
        };
        Level {
            shift: around.level.shift + shift,
            subtree: around.level.subtree,
        }
    }

    /// Collects one inline-level subtree's text, phase I applied **across**
    /// the whole context. It is in the box `around` it.
    #[allow(clippy::too_many_arguments)]
    fn gather<'n>(
        &mut self,
        node: &'n BoxNode,
        around: Around<'_>,
        out: &mut Gathered<'n>,
        collapser: &mut Collapser,
        depth: usize,
        content_x: f64,
        content_width: f64,
    ) -> Result<(), Refusal> {
        if depth > self.limits.max_depth {
            return Err(Refusal::TooDeep { depth });
        }
        let style = self.consumed_apart(node);
        if style.is_none() {
            return Ok(());
        }
        // §9.7: a float is block-level whatever `display` said, so a floated
        // element inside a paragraph is taken out here rather than made into a
        // piece — and the paragraph is **not** split around it, which is the
        // difference between this path and the block one. What it costs is
        // that the float's static position is the top of the inline formatting
        // context rather than the line it was written on: the lines do not
        // exist yet when this runs. See the refusal table in
        // `docs/features/epub.md`.
        if style.float != Float::None {
            return self.float_box(node, &style, content_width, content_x, depth, false);
        }
        // §9.6: `absolute` and `fixed` are out of flow wherever they are
        // written, so one inside a line is taken out of it the way a float is
        // and laid out as the positioned box it is, against its containing
        // block. Where an inset pair leaves it at its static position, that is
        // for the lines to say ([`Builder::stand_on`]).
        if matches!(style.position, Position::Absolute | Position::Fixed) {
            let placing = self.placings.len();
            self.positioned_box(node, content_x, depth, false)?;
            if self.placings.len() > placing {
                out.apart.push(InLine {
                    node,
                    placing,
                    piece: out.pieces.len(),
                    depth,
                });
            }
            return Ok(());
        }
        self.budget.spend_box()?;
        // §9.2.2's own list: *"inline-level boxes that are not inline boxes
        // (such as replaced inline-level elements, inline-block elements and
        // inline-table elements) are called atomic inline-level boxes"*. A
        // picture is the first of the three and takes the same path as the
        // second — one box on the line, placed rather than set, with nothing
        // inside it a line breaker may split.
        if matches!(style.display, Display::InlineBlock | Display::InlineFlex)
            || matches!(node.content, Content::Replaced(_) | Content::Math(_))
        {
            // Here rather than beside the block builder for the reason the
            // warning that used to stand here gave: an `inline-block` is not
            // block-level, so it arrives in an inline formatting context — and
            // this is where that context can give it a place on a line instead
            // of pouring its text into one.
            let into = &mut out.pieces;
            let placed = self.atomic_inline(node, &style, around, into, depth, content_width);
            // `css-text-3` §4.1.1: the box is not white space, so a space
            // after it does not follow the one before it, and is no line's
            // first ([`Collapser::passed_atomic`]).
            collapser.passed_atomic();
            return placed;
        }
        match &node.content {
            // Unreachable: the line above takes every replaced element, whether
            // its `display` is `inline`, `inline-block` or anything else the
            // block dispatch did not claim first, and every formula.
            Content::Replaced(_) | Content::Math(_) => {}
            Content::Text(source) => {
                self.gather_text(node, source, style, around, &mut out.pieces, collapser)?;
            }
            Content::Children(children) => {
                let open = self.open_inline(&style, node.anchor, around)?;
                let inside = Around {
                    style: &style,
                    level: open.level,
                    enclosing: &open.enclosing,
                };
                let mut gathered = Ok(());
                // An in-flow block among the children was split out before
                // this (§9.2.1.1, [`Builder::split_inlines`]), and a float or a
                // positioned box is taken out of the line by its own `gather`.
                for child in children {
                    gathered = self.gather(
                        child,
                        inside,
                        out,
                        collapser,
                        depth + 1,
                        content_x,
                        content_width,
                    );
                    if gathered.is_err() {
                        break;
                    }
                }
                self.close_inline(open);
                gathered?;
            }
        }
        Ok(())
    }

    /// One text node of an inline formatting context. In a frame of its own,
    /// for [`Builder::text_block`]'s reason.
    #[inline(never)]
    fn gather_text(
        &mut self,
        node: &BoxNode,
        source: &str,
        style: Box<Consumed>,
        around: Around<'_>,
        out: &mut Vec<Piece>,
        collapser: &mut Collapser,
    ) -> Result<(), Refusal> {
        let language = style.language.as_ref().map(Language::as_str);
        let text =
            collapser.push_transformed(source, style.white_space, style.text_transform, language);
        if text.is_empty() {
            return Ok(());
        }
        let level = self.level_of(&style, None, around);
        let decorations = self.decorated(&style, level)?;
        let decorations = decorations.unwrap_or_else(|| self.decorations.clone());
        out.push(Piece {
            text,
            style: *style,
            anchor: node.anchor,
            order: self.order(),
            atomic: None,
            generated: false,
            embeddings: self.embeddings.shared(),
            level,
            enclosing: Some(Arc::clone(around.enclosing)),
            decorations,
        });
        Ok(())
    }

    /// The next document-order stamp. See [`Builder::sequence`].
    fn order(&mut self) -> usize {
        self.sequence += 1;
        self.sequence
    }

    /// Where content would start if it arrived now: `self.y` plus whatever
    /// margins are standing at this position and have not been committed.
    fn cursor(&self) -> f64 {
        self.y + self.pending.value()
    }

    /// Whether the innermost open box has already begun, which decides whether
    /// an item emitted here is inside its border box.
    fn inside_open(&self) -> bool {
        self.open
            .last()
            .is_some_and(|block| self.flow.blocks[*block].first.is_some())
    }

    /// CSS 2.2 §9.5.2: clearance, introduced above a box's own top margin.
    ///
    /// **Clearance is not a margin and not a border.** It is a third thing,
    /// and §8.3.1 gives it the property that makes it worth being a third
    /// thing: a box with clearance does not collapse its top margin with the
    /// margins above it, so the cleared box moves down and stays down. Adding
    /// the distance to the margin instead would let the next box's margin
    /// collapse it away again.
    ///
    /// A box that floats may not stand in is under those that its border box, between
    /// `edges`, would overlap too: see [`Builder::beside_floats`]. The two are one call
    /// from [`Builder::block`] for that function's frame.
    fn clear(
        &mut self,
        node: &BoxNode,
        style: &Consumed,
        margin_top: f64,
        edges: Option<(f64, f64)>,
        containing: f64,
        depth: usize,
    ) -> Result<(), Refusal> {
        let mut bottom = None;
        if let (Some(edges), false) = (edges, self.floats.is_empty()) {
            let top = self.cursor() + margin_top;
            let resume = self.sequence;
            bottom = match self.under(node) {
                Some(under) => under,
                None => self.beside_floats(node, style, edges, top, containing, depth)?,
            };
            self.note_under(node, bottom, resume);
        }
        if style.clear != Clear::None {
            self.budget.spend_layout(self.floats.len())?;
            // Where nothing on those sides is floated, there is nothing to clear
            // and nothing to say: `clear` on a book's every `<hr>` is not a
            // fidelity gap and a warning about it would drown the ones that
            // are.
            let named = self.floats.clearance_bottom(style.clear);
            bottom = named.map_or(bottom, |named| {
                Some(bottom.map_or(named, |bottom| bottom.max(named)))
            });
        }
        if let Some(bottom) = bottom {
            self.clear_by(bottom - (self.cursor() + margin_top));
        }
        Ok(())
    }

    /// Clearance of a height, under the margins that are standing here.
    ///
    /// **The margin over it and the one under it are one margin to a page break**
    /// (§13.3.3): the box over it and the box that has it meet there, with nothing of
    /// either between them. A page that ends in it leaves the floats behind, and the box
    /// is past them at the top of the next one without any (§9.5.2).
    fn clear_by(&mut self, clearance: f64) {
        if clearance <= 0.0 {
            return;
        }
        let inside = self.inside_open();
        self.commit(true);
        self.emit(clearance, ItemKind::Edge, inside);
    }

    /// One floated box: §9.5.1's placement, and its content in a formatting
    /// context of its own.
    ///
    /// The float's own flow is built first and placed second, because §9.5.1's
    /// rules 2, 3 and 7 all need the height of the box being placed and a
    /// float's height is whatever its content came to.
    fn float_box(
        &mut self,
        node: &BoxNode,
        style: &Consumed,
        containing: f64,
        cb_left: f64,
        depth: usize,
        avoid: bool,
    ) -> Result<(), Refusal> {
        if depth > self.limits.max_depth {
            return Err(Refusal::TooDeep { depth });
        }
        let outer_width = self.float_width(node, style, containing, depth, avoid, None)?;
        self.holder = self.holds(containing);
        let sub = self.apart(node, outer_width, depth, avoid)?;
        self.place_float(style, sub, outer_width, (cb_left, containing))
    }

    /// §9.5.1's placement of a float that is laid out, `outer_width` wide with
    /// its margins, in the containing block at `cb_left` and `containing` wide.
    ///
    /// Never inlined: what it takes to place a float is in no frame that a float
    /// inside the float stands on.
    #[inline(never)]
    fn place_float(
        &mut self,
        style: &Consumed,
        sub: Sublayout,
        outer_width: f64,
        (cb_left, containing): (f64, f64),
    ) -> Result<(), Refusal> {
        let Sublayout {
            mut items,
            mut blocks,
            floats: nested,
            placings,
            height,
        } = sub;
        // A clip's hidden tail in the float's own flow is the float's own
        // content, and is broken over pages with it. See [`fold_tails`].
        let mut nested = fold_tails(&mut items, &mut blocks, nested);

        // A float with `clear` clears before it is placed: §9.5.2's *"the top
        // margin edge is moved below"* is about the box, and a float is a box.
        let mut hint = self.cursor();
        if style.clear != Clear::None {
            self.budget.spend_layout(self.floats.len())?;
            if let Some(bottom) = self.floats.clearance_bottom(style.clear) {
                hint = hint.max(bottom);
            }
        }
        let ceilings = Ceilings {
            containing_top: self.content_top,
            earlier_box_top: self.ceiling_box,
            earlier_line_top: self.ceiling_line,
        };
        let (left, top) = self.floats.place(
            style.float,
            outer_width,
            height,
            hint,
            &ceilings,
            cb_left,
            cb_left + containing,
            self.budget,
        )?;

        translate(&mut items, &mut blocks, left, top);
        for record in &mut nested {
            translate(&mut record.items, &mut record.blocks, left, top);
            record.top += top;
            record.bottom += top;
        }
        self.adopt(placings, left, top);
        if let Some(measured) = &mut self.measured {
            measured.reach(left + outer_width);
            if !measured.widest {
                // Nothing fits, so nothing is beside it.
                return Ok(());
            }
        }
        self.floats.push(Placed {
            side: style.float,
            left,
            right: left + outer_width,
            top,
            bottom: top + height,
        });
        // Rule 5 counts a float among the boxes an element earlier in the
        // document generated, and rule 6 does not count it among the line
        // boxes: a float holds line boxes but is not on one.
        self.ceiling_box = self.ceiling_box.max(top);
        self.flow.floats.push(FloatRecord {
            items,
            blocks,
            top,
            bottom: top + height,
            // `css-break-3`'s rule: a float that would fit a page of its own
            // belongs whole on the next one.
            pushable: true,
            follows: None,
            stamp: 0,
            within: None,
        });
        self.flow.floats.append(&mut nested);
        Ok(())
    }

    /// One `display: inline-block` box, CSS 2.2 §9.2.2.
    ///
    /// **Laid out once, in a formatting context of its own, and then set on the
    /// line as one thing.** §10.3.9 gives it a float's width — shrink-to-fit
    /// where `width` is `auto` — which is why it is a float's own function; and
    /// §9.4.2 makes its inside a block formatting context, which is what
    /// `sublayout` already produces.
    ///
    /// Its piece's text is one **U+FFFC OBJECT REPLACEMENT CHARACTER**. That is
    /// not a placeholder for the box's text: it is the box's position in the
    /// string the line breaker works over, so the breaker can put a line end
    /// beside it and the measure can be asked what it costs. It never becomes a
    /// glyph — [`Builder::line`] gives an atomic span an [`InlineBox`] and no
    /// run at all — so text conservation never sees it, and the box's own runs
    /// carry their own reading-order stamps.
    fn atomic_inline(
        &mut self,
        node: &BoxNode,
        style: &Consumed,
        around: Around<'_>,
        out: &mut Vec<Piece>,
        depth: usize,
        containing: f64,
    ) -> Result<(), Refusal> {
        let width = self.float_width(node, style, containing, depth, false, None)?;
        self.holder = self.holds(containing);
        let atomic = self.set_apart(node, style, width, depth)?;
        self.gather_atomic(node, style, around, atomic, out);
        Ok(())
    }

    /// The piece that a box on the line is, once it is laid out. In a frame of
    /// its own, for [`Builder::text_block`]'s reason.
    #[inline(never)]
    fn gather_atomic(
        &mut self,
        node: &BoxNode,
        style: &Consumed,
        around: Around<'_>,
        atomic: Atomic,
        out: &mut Vec<Piece>,
    ) {
        out.push(Piece {
            text: "\u{FFFC}".to_string(),
            style: style.clone(),
            anchor: node.anchor,
            order: self.order(),
            generated: false,
            embeddings: self.embeddings.shared(),
            level: self.level_of(style, Some(&atomic), around),
            enclosing: Some(Arc::clone(around.enclosing)),
            // What is in it has the lines of the boxes that are in it, and no others.
            decorations: Arc::default(),
            atomic: Some(atomic),
        });
    }

    /// A box laid out `width` wide in a formatting context of its own, to be
    /// placed as one thing: on a line, or in a formula.
    fn set_apart(
        &mut self,
        node: &BoxNode,
        style: &Consumed,
        width: f64,
        depth: usize,
    ) -> Result<Atomic, Refusal> {
        let sub = self.apart(node, width, depth, false)?;
        Ok(one_thing(sub, style, width))
    }

    /// The formula at `node`, laid out: once, however many times the box round
    /// it is ([`Builder::formulas`]).
    fn formula(&mut self, node: &Arc<MathNode>, depth: usize) -> Result<Rc<Formula>, Refusal> {
        let key = Arc::as_ptr(node) as usize;
        if let Some(laid) = self.formulas.get(&key) {
            let formula = Rc::clone(&laid.formula);
            // A copy costs what it holds, which is all that a second layout
            // of the box round it costs here.
            self.budget
                .spend_layout(formula.runs.len() + formula.boxes.len())?;
            return Ok(formula);
        }
        let outer = std::mem::take(&mut self.warnings);
        let tried = self.tried;
        if self.trial {
            self.tried = Some(self.aside);
        }
        let laid = math::lay_out(node, self, depth);
        self.tried = tried;
        let warnings = std::mem::replace(&mut self.warnings, outer);
        let formula = Rc::new(laid?);
        self.formulas.insert(
            key,
            LaidFormula {
                node: Arc::clone(node),
                formula: Rc::clone(&formula),
                warnings,
            },
        );
        Ok(formula)
    }

    /// The content of a box that is a formula: the one line it is set on,
    /// whose baseline is the formula's.
    ///
    /// There is no strut (CSS 2.2 §10.8.1), since this is no inline formatting
    /// context: the line is as tall as the formula. A `math` element's content
    /// is centred in its box where that is a block (MathML Core 2.1.1) and
    /// starts it in a line; the box of any other element of a formula, such as
    /// the row a table's cell holds (3.5.3), is aligned as the text of its
    /// block would be. Neither leaves the box on its left.
    #[inline(never)]
    fn math(
        &mut self,
        node: &Arc<MathNode>,
        style: &Consumed,
        content_x: f64,
        content_width: f64,
        containing: f64,
        depth: usize,
    ) -> Result<(), Refusal> {
        let formula = self.formula(node, depth)?;
        if !self.trial {
            let kept = self.formulas.remove(&(Arc::as_ptr(node) as usize));
            debug_assert!(kept
                .as_ref()
                .is_none_or(|kept| Arc::ptr_eq(&kept.node, node)));
            for (warning, count) in kept.map(|kept| kept.warnings).unwrap_or_default() {
                *self.warnings.entry(warning).or_insert(0) += count;
            }
        }
        let Formula {
            width,
            ascent,
            descent,
            mut runs,
            mut boxes,
            mut decorations,
            stamps,
        } = Rc::try_unwrap(formula).unwrap_or_else(|shared| (*shared).clone());

        let (left, right) = self.band_with_room(
            (ascent + descent).max(0.0),
            content_x,
            content_x + content_width,
            |(left, right)| width > content_width + EPSILON || right - left >= width - EPSILON,
        )?;
        let slack = right - left - width;
        if slack < -EPSILON {
            self.warn(Warning::LineOverflowed);
        }
        let align = match (node.element(), style.display) {
            // A trial asks how wide the content is, not where it would be put.
            _ if self.trial => TextAlign::Left,
            (MathElement::Math, Display::Math) => TextAlign::Center,
            (MathElement::Math, _) => TextAlign::Start,
            _ => style.text_align,
        };
        let start = if style.direction == Direction::Rtl {
            1.0
        } else {
            0.0
        };
        let share = match align {
            TextAlign::Left => 0.0,
            TextAlign::Right => 1.0,
            TextAlign::Center => 0.5,
            TextAlign::Start | TextAlign::Justify => start,
            TextAlign::End => 1.0 - start,
        };
        let x = left + slack.max(0.0) * share;
        if let Some(measured) = &mut self.measured {
            measured.reach(x + width);
        }

        let before = self.sequence;
        for run in &mut runs {
            run.x += x;
            run.order += before;
        }
        for placed in &mut boxes {
            translate(&mut placed.items, &mut placed.blocks, x, 0.0);
            placed.each_order(&mut |order| *order += before);
            placed.unit.x += x;
            placed.unit.order += before;
        }
        let waiting = waiting_in(&mut boxes);
        self.sequence += stamps;
        for decoration in &mut decorations {
            decoration.x += x;
        }
        let line = LineBox {
            baseline: ascent,
            runs,
            boxes,
            math: Some(Box::new(MathLine {
                right: x
                    + width
                    + style.padding_px(Side::Right, containing)
                    + style.border_width.right
                    + style.margin_px(Side::Right, containing),
                decorations,
            })),
            index_in_block: 0,
            lines_in_block: 1,
            orphans: style.orphans,
            widows: style.widows,
            avoid_inside: !self.open_avoid.is_empty(),
            hidden: false,
        };
        self.commit_margin();
        self.ceiling_line = self.ceiling_line.max(self.y);
        for (placings, (x, dy)) in waiting {
            self.adopt(placings, x, self.y + ascent + dy);
        }
        self.emit(ascent + descent, ItemKind::Line(Box::new(line)), true);
        Ok(())
    }

    /// §10.3.5: a float's used width, shrink-to-fit where `width` is `auto`.
    ///
    /// *"min(max(preferred minimum width, available width), preferred width)"*,
    /// and the two preferred widths are measured by laying the float
    /// out twice — once at a measure nothing can reach, which puts every
    /// paragraph on one line, and once at a measure nothing fits in, which puts
    /// every unbreakable word on one. Measuring them from the same line breaker
    /// that will set the float is what stops the shrink-to-fit width and the
    /// actual set text disagreeing about where a word ends.
    ///
    /// It costs two extra layouts of the float's subtree, charged to the same
    /// budget as everything else. A float with a stated `width` pays neither.
    ///
    /// The width of a box that is `out_of_flow` is found in the same way (§10.3.7), and
    /// that is what there is available of it. Its trial layouts go through
    /// [`Builder::block`] too, which has to be told in each that the box has been taken out
    /// already ([`Builder::placed`]), and must not be told so of a float.
    fn float_width(
        &mut self,
        node: &BoxNode,
        style: &Consumed,
        containing: f64,
        depth: usize,
        avoid: bool,
        out_of_flow: Option<f64>,
    ) -> Result<f64, Refusal> {
        let margins =
            style.margin_px(Side::Left, containing) + style.margin_px(Side::Right, containing);
        let extra = style.padding_px(Side::Left, containing)
            + style.padding_px(Side::Right, containing)
            + style.border_width.left
            + style.border_width.right;
        // §10.3.6 for a floating replaced box and §10.3.5's sentence for an
        // absolutely positioned one say the same thing in the same words:
        // *"the used value of `width` is determined as for inline replaced
        // elements"*. So a picture has no shrink-to-fit trials.
        if let Some((width, _)) = replaced_box(node, style, containing) {
            return Ok(width + extra + margins);
        }
        // A formula has one width, whatever it is offered: nothing in it wraps.
        if let (Content::Math(formula), Size::Auto) = (&node.content, style.width) {
            return Ok(self.formula(formula, depth)?.width + extra + margins);
        }
        if let Size::Length(length) = style.width {
            let to_content = |specified: f64| {
                match style.box_sizing {
                    BoxSizing::ContentBox => specified,
                    BoxSizing::BorderBox => specified - extra,
                }
                .max(0.0)
            };
            let least = crate::style::min_length(style.min_width, Some(containing));
            let most = crate::style::max_length(style.max_width, Some(containing));
            // §10.4 holds it to these here too, as [`Builder::horizontal`] holds the box.
            let content = clamp_size(
                to_content(resolve_length(length, containing)),
                least.map(to_content),
                most.map(to_content),
            );
            return Ok(content + extra + margins);
        }
        self.placed = out_of_flow.is_some();
        self.holder = self.holds(containing);
        let preferred = self.measure_content(node, MAX_MEASURE, depth, avoid)?;
        self.placed = out_of_flow.is_some();
        self.holder = self.holds(containing);
        let minimum = self.measure_content(node, 0.0, depth, avoid)?;
        let available = out_of_flow.unwrap_or(containing);
        Ok(available.max(minimum).min(preferred).max(minimum))
    }

    /// What a box that is laid out next has round it, `containing` wide: in a flow
    /// that is measured that is no width to be a percentage of, and nor is it round
    /// what a formula holds.
    fn holds(&self, containing: f64) -> Option<Holder> {
        Some(match self.measured.is_none() && containing < MAX_MEASURE {
            true => Holder::Wide(containing),
            false => Holder::Unknown,
        })
    }

    /// `node`'s style, as it counts for the width of the flow where that is what it
    /// is laid out to find.
    fn consumed(&self, node: &BoxNode) -> Consumed {
        let mut style = self.style_of(node);
        self.as_measured(node, &mut style);
        style
    }

    /// `node`'s style as the box has it that it is laid out as.
    ///
    /// A table whose borders are one has no border of its own and no padding (CSS 2.2
    /// §17.6.2): what it states is among what meets at the edges of its cells
    /// ([`Lines`]), and is its box's to draw where there is no cell.
    fn style_of(&self, node: &BoxNode) -> Consumed {
        let mut style = consume(&node.style);
        if style.is_table() && style.border_collapse == BorderCollapse::Collapse {
            // Cells that this part of it does not have are on the pages that are done.
            let goes_on = self.is_in_parts(node) && self.mark().is_some();
            if goes_on || table::has_cells(node) {
                style.border_width = Sides::all(0.0);
                style.padding = Sides::all(LengthPercentage::ZERO);
            }
        }
        style
    }

    /// The same on the heap, for what is laid out further with it held, for
    /// [`Builder::style_of_block`]'s reason.
    #[inline(never)]
    fn consumed_apart(&self, node: &BoxNode) -> Box<Consumed> {
        Box::new(self.consumed(node))
    }

    fn as_measured(&self, node: &BoxNode, style: &mut Consumed) {
        if let Some(measured) = &self.measured {
            let replaced = matches!(node.content, Content::Replaced(_));
            style.measured(measured.widest, replaced);
        }
    }

    /// How wide `node` is with its margins, laid out at `measure`: at
    /// [`MAX_MEASURE`] as wide as its content would be, and at zero as narrow as
    /// that can be ([`Measured`]).
    fn measure_content(
        &mut self,
        node: &BoxNode,
        measure: f64,
        depth: usize,
        avoid: bool,
    ) -> Result<f64, Refusal> {
        // A trial's warnings are not the book's. Setting a paragraph at a
        // measure of zero reports a line that overflowed on every word, and
        // reporting that to the caller would be reporting an answer this
        // function threw away.
        let warnings = std::mem::take(&mut self.warnings);
        let outer = std::mem::replace(&mut self.trial, true);
        self.measure = Some(Measured::new(measure > 0.0));
        let trial = self.sublayout(node, measure, depth, avoid);
        let measured = self.measure.take();
        self.trial = outer;
        self.warnings = warnings;
        trial?;
        Ok(measured.map_or(0.0, |measured| measured.width()))
    }

    /// Lays a subtree out in a formatting context of its own, at `x = 0`.
    ///
    /// Everything positional is swapped out and put back: the items, the block
    /// records, the cursor, the adjoining margins, the open boxes and — the one
    /// that would be a silent fault rather than a crash — **the float context**,
    /// because a float establishes a new block formatting context and floats
    /// outside it do not reach inside it.
    fn sublayout(
        &mut self,
        node: &BoxNode,
        measure: f64,
        depth: usize,
        avoid: bool,
    ) -> Result<Sublayout, Refusal> {
        self.outermost = true;
        self.subflow(node, None, None, measure, depth, avoid)
    }

    /// [`Builder::sublayout`], of what the lines of the text round it do not go with: a float,
    /// what is out of the flow and what stands in it as one box. CSS 2.2 §16.3.1: they *"are
    /// not propagated to floating and absolutely positioned descendants, nor to the contents
    /// of atomic inline-level descendants"*.
    fn apart(
        &mut self,
        node: &BoxNode,
        measure: f64,
        depth: usize,
        avoid: bool,
    ) -> Result<Sublayout, Refusal> {
        let round = std::mem::take(&mut self.decorations);
        let laid = self.sublayout(node, measure, depth, avoid);
        self.decorations = round;
        laid
    }

    /// The same, for a box whose **own** box model has already been paid.
    ///
    /// `inside` lays out only the node's children at the stated width, which is
    /// what a multi-column container needs: [`Builder::block`] has already
    /// applied its margins, border, padding and width, and laying the box out
    /// again would pay for every one of them twice. `run`, with `inside`, is
    /// the children to lay out in place of the node's own — see
    /// [`Builder::children`].
    fn subflow(
        &mut self,
        node: &BoxNode,
        inside: Option<&Consumed>,
        run: Option<&[BoxNode]>,
        measure: f64,
        depth: usize,
        avoid: bool,
    ) -> Result<Sublayout, Refusal> {
        let into = self.gap.take();
        let aside = self.put_aside();
        let result = match inside {
            None => self.block(node, measure, 0.0, depth, avoid, 0),
            Some(style) => {
                self.fence_column(measure, into.unwrap_or_default());
                // A record for the container itself, so the sub-flow's records
                // are numbered from zero exactly as `block` numbers them and
                // the line filler has an index to patch. **Not painted**: this
                // box's background and border belong to the flow that called
                // this one, and a second copy would draw them once per column.
                let mut record = decorate(node, 0.0, measure);
                record.painted = false;
                self.flow.blocks.push(record);
                self.open.push(0);
                self.children(node, run, style, 0.0, measure, depth, avoid, 0)
            }
        };
        if result.is_ok() {
            // The same reason `build` does it: without this the float's bottom
            // margin is not part of its height, and a float whose height is
            // short by a margin lets the line beside it start too high.
            self.commit_margin();
            self.end_loose();
        }

        let laid = self.take_up(aside);
        result?;
        Ok(laid)
    }

    /// Puts what is laid out aside for a flow of its own ([`Aside`]).
    #[inline(never)]
    fn put_aside(&mut self) -> Box<Aside> {
        self.aside += 1;
        Box::new(Aside {
            items: std::mem::take(&mut self.flow.items),
            blocks: std::mem::take(&mut self.flow.blocks),
            floats: std::mem::take(&mut self.flow.floats),
            placings: std::mem::take(&mut self.placings),
            repeats: std::mem::take(&mut self.flow.repeats),
            context: std::mem::take(&mut self.floats),
            y: std::mem::replace(&mut self.y, 0.0),
            pending: std::mem::take(&mut self.pending),
            opened: self.opened.take(),
            open: std::mem::take(&mut self.open),
            open_avoid: std::mem::take(&mut self.open_avoid),
            ceiling_box: std::mem::replace(&mut self.ceiling_box, f64::NEG_INFINITY),
            ceiling_line: std::mem::replace(&mut self.ceiling_line, f64::NEG_INFINITY),
            content_top: std::mem::replace(&mut self.content_top, 0.0),
            inside_marker: self.inside_marker.take(),
            embeddings: std::mem::take(&mut self.embeddings),
            measured: std::mem::replace(&mut self.measured, self.measure.take()),
            reached: self.reached.take(),
            fences: std::mem::take(&mut self.fences),
        })
    }

    /// Goes on with what was put aside, and hands out the flow that took its
    /// place.
    #[inline(never)]
    fn take_up(&mut self, aside: Box<Aside>) -> Sublayout {
        let aside = *aside;
        self.aside -= 1;
        self.flow.repeats = aside.repeats;
        self.floats = aside.context;
        self.pending = aside.pending;
        self.opened = aside.opened;
        self.open = aside.open;
        self.open_avoid = aside.open_avoid;
        self.ceiling_box = aside.ceiling_box;
        self.ceiling_line = aside.ceiling_line;
        self.content_top = aside.content_top;
        self.inside_marker = aside.inside_marker;
        self.embeddings = aside.embeddings;
        self.measure = std::mem::replace(&mut self.measured, aside.measured);
        self.reached = aside.reached;
        self.fences = aside.fences;
        Sublayout {
            items: std::mem::replace(&mut self.flow.items, aside.items),
            blocks: std::mem::replace(&mut self.flow.blocks, aside.blocks),
            floats: std::mem::replace(&mut self.flow.floats, aside.floats),
            placings: std::mem::replace(&mut self.placings, aside.placings),
            height: std::mem::replace(&mut self.y, aside.y),
        }
    }

    /// A `display: table` box's content, CSS 2.2 §17.
    ///
    /// The order below is the specification's and every step of it is
    /// separable:
    ///
    /// 1. §17.2.1 generates the boxes the document left out — [`table::generate`];
    /// 2. §17.4's captions say how narrow the table may be, and are laid out above
    ///    it once it is known how wide it is ([`Builder::captioned`]);
    /// 3. §17.5 places every cell in the grid, `colspan` and `rowspan` included;
    /// 4. §17.6.2 resolves the collapsing borders, which must happen **before**
    ///    any measuring because a collapsed border changes how much room a cell
    ///    has for its text;
    /// 5. §17.5.2.2's **first pass** measures a minimum and a maximum content
    ///    width per cell, or §17.5.2.1 skips it because a fixed layout does not
    ///    depend on the contents;
    /// 6. §17.5.2.2's **second pass** distributes the table's width over the
    ///    columns;
    /// 7. every cell is laid out at its column's width, **in document order**,
    ///    so the reading-order stamps ascend with the source;
    /// 8. the rows are emitted in **visual order** — header, bodies, footer —
    ///    which is not document order once a book writes `<tfoot>` first.
    ///
    /// Steps 7 and 8 being different orders is milestone 10's finding in two
    /// dimensions, and [`crate::TextRun::order`] is what makes it survivable.
    ///
    /// `edges` are the table's borders with its padding. Returns the record of the box
    /// that has them, which is `block` where there is no caption.
    #[allow(clippy::too_many_arguments)]
    fn table(
        &mut self,
        node: &BoxNode,
        style: &Consumed,
        content_x: f64,
        content_width: f64,
        depth: usize,
        avoid: bool,
        block: usize,
        edges: Sides<f64>,
    ) -> Result<usize, Refusal> {
        let mut tree = table::generate(node);
        for step in table::Step::ALL {
            for _ in 0..tree.generated.count(step) {
                self.budget.spend_box()?;
            }
        }
        let rows_of = tree.visual_rows();
        // Laid out in parts, it is what the mark of the last part says of the rows that
        // are not here ([`crate::part`]).
        let in_parts = self.is_in_parts(node);
        let mark = self.mark().filter(|_| in_parts);
        if in_parts {
            self.begin_parts(&tree, &rows_of)?;
        }
        // §17.4. HTML requires `<caption>` to be a table's first element child,
        // so for every conforming book this order is also document order --
        // which is what keeps the stamps ascending. `caption-side` is
        // `Unsupported` by name, so a caption asked for at the bottom is a
        // reported gap rather than a caption drawn in the wrong place.
        //
        // It is set in the table's width, which is not known yet, and has the table
        // no narrower than it can be itself: §17.5.2.2's CAPMIN, of which the table's
        // own edges are a part.
        let mut capmin = 0.0f64;
        for caption in &tree.captions {
            capmin = capmin.max(self.measure_content(caption, 0.0, depth + 1, avoid)?);
        }
        let capmin = (capmin - edges.left - edges.right).max(0.0);
        // **The first of the three places the layout total is charged.** A
        // `colspan` is a number in the file and the slots it occupies are the
        // work, so the charge is made before the slots are marked rather than
        // as they are marked -- `MAX_LINE_BREAK_WORK`'s posture, and the reason
        // a `colspan="4000000000"` costs a refusal and not a gigabyte.
        let mut grid = {
            let budget = &mut *self.budget;
            Grid::place(&tree, |slots| budget.spend_layout(slots))?
        };
        if in_parts {
            self.hold_columns(&tree, &rows_of, &mut grid)?;
        }
        if grid.clamped > 0 && !mark.is_some_and(|mark| mark.clamped) {
            self.warn(Warning::RowspanPastTheRowGroup);
        }
        if mark.is_none() && (grid.columns == 0 || grid.slots.is_empty()) {
            if in_parts {
                self.end_parts();
            }
            if let Some(measured) = &mut self.measured {
                measured.reach(content_x + capmin);
            }
            let within = (content_x, content_width);
            return self.captioned(&tree, None, block, within, edges, depth, avoid);
        }
        // **The second.** The grid is rows by columns and neither factor bounds
        // the other: five cells of `colspan="1000"` are five boxes and five
        // thousand slots.
        self.budget
            .spend_layout(grid.rows.saturating_mul(grid.columns))?;
        // A cell that a row has none for shows where the borders are one, whose lines go
        // round it as round the others, and where a box that it is in has a ground, which
        // goes on under it.
        let collapsing = style.border_collapse == BorderCollapse::Collapse;
        let apart = grid.rows_apart(style.border_spacing.horizontal > 0.0);
        let solid = match collapsing || tree.columns.iter().any(table::ColumnBox::has_ground) {
            true => {
                let solid = borders::solid_rows(&tree, &grid, &rows_of);
                grid.fill(&mut tree, node, &rows_of, &solid);
                solid
            }
            false => {
                let grounds = rows_with_grounds(&tree, &rows_of, &apart);
                if grounds.contains(&true) {
                    let solid = borders::solid_rows(&tree, &grid, &rows_of);
                    let both = solid
                        .iter()
                        .zip(&grounds)
                        .map(|(solid, own)| *solid && *own);
                    grid.fill(&mut tree, node, &rows_of, &both.collect::<Vec<_>>());
                }
                vec![true; grid.rows]
            }
        };
        let mut occupancy = vec![vec![None; grid.columns]; grid.rows];
        for (at, slot) in grid.slots.iter().enumerate() {
            for row in occupancy.iter_mut().skip(slot.top).take(slot.rows) {
                for column in row.iter_mut().skip(slot.left).take(slot.columns) {
                    *column = Some(at);
                }
            }
        }

        // The column boxes: §17.5.2's widths. Their backgrounds are §17.5.1's
        // second and third layers, painted per cell by [`Builder::band`]; their
        // borders are §17.6.2.1's to resolve in the collapsing model, and
        // §17.6.1 says to ignore them in the separated one.
        let mut declared: Vec<Option<f64>> = vec![None; grid.columns];
        for (at, width) in declared.iter_mut().enumerate() {
            let Some(column) = tree.columns.get(at) else {
                break;
            };
            let Some(described) = column.node.or(column.group) else {
                continue;
            };
            let consumed = self.consumed_apart(described);
            if let Size::Length(length) = consumed.width {
                *width = Some(resolve_length(length, content_width).max(0.0));
            }
        }

        // §17.5.2.1's own first sentence: *"a value of `auto` means use the
        // automatic table layout algorithm"*. A build that ran the fixed
        // algorithm whenever `table-layout: fixed` was declared divides the
        // containing block evenly among the columns and draws a table nobody
        // asked for.
        //
        // Of a table in parts nobody has all the contents that the automatic one is made
        // by. The same section lets one *"in normal flow"* be laid out by the fixed one
        // whatever its width says, as wide as §10.3.3 makes a block.
        let fixed_layout = in_parts
            || style.table_layout == TableLayout::Fixed && !matches!(style.width, Size::Auto);

        // The fixed algorithm is there so that a table can be drawn *"once the entire first
        // row has been received"*. So nothing that a page of such a table has turns on the
        // rows after it, and no more does the footer that other pages have again: its
        // borders are those that it has against the first row, and its places are its own.
        // The automatic algorithm has every row, and has it there as it is under the last.
        let mut ends = Ends::of(&tree, &rows_of, fixed_layout);
        let has_again = [0, ends.footer].map(|row| ends.asks(&tree, &rows_of, row));
        let has_again = [has_again[0] && ends.header > 0, has_again[1]];

        // §17.6.2, before anything is measured.
        let lines = Lines {
            table: node,
            tree: &tree,
            grid: &grid,
            occupancy: &occupancy,
            rows_of: &rows_of,
            solid: &solid,
        };
        let mut borders: Vec<Option<Collapsed>> = match collapsing {
            true => {
                let all = lines.around(0..grid.slots.len(), None);
                all.into_iter().map(Some).collect()
            }
            false => vec![None; grid.slots.len()],
        };
        let foot = grid.slots_of(ends.footer..grid.rows);
        let is_there_again = has_again[1] && fixed_layout && self.aside == 0;
        let first = (ends.header..ends.footer).find(|row| solid[*row]);
        let mut under_first = match first.filter(|_| collapsing && is_there_again) {
            Some(first) => lines.around(foot.clone(), Some((ends.footer, first))),
            None => Vec::new(),
        };
        if let Some(mark) = mark {
            for (own, first) in borders.iter_mut().zip(&mark.borders[0]) {
                *own = Some(*first);
            }
            under_first.clone_from(&mark.borders[1]);
        }

        // Document order over the slots, which is *not* the order they were
        // placed in: `Grid::place` walks the row groups in visual order.
        let mut document: Vec<usize> = (0..grid.slots.len()).collect();
        crate::sort::by_key(&mut document, |at| {
            let slot = &grid.slots[*at];
            (slot.group, slot.row, slot.cell)
        });

        let hspacing = style.border_spacing.horizontal;
        let vspacing = style.border_spacing.vertical;
        let spacing_total = hspacing * (grid.columns as f64 + 1.0);
        let available = (content_width - spacing_total).max(0.0);
        let mut specified: Vec<Option<f64>> = vec![None; grid.slots.len()];
        let mut cells: Vec<CellWidths> = Vec::with_capacity(grid.slots.len());
        for &at in &document {
            let slot = grid.slots[at];
            let cell = &tree.groups[slot.group].rows[slot.row].cells[slot.cell];
            let inner = cell.content.node();
            let consumed = self.consumed_apart(inner);
            specified[at] = match consumed.width {
                Size::Auto => None,
                Size::Length(length) => Some(resolve_length(length, content_width).max(0.0)),
            };
            let (min, max) = if fixed_layout {
                (0.0, 0.0)
            } else {
                // §17.5.2.2's **first pass**. The two trials are the same two
                // `float_width` runs for shrink-to-fit and for the same reason:
                // measuring from the breaker that will set the text is what
                // stops the width and the set text disagreeing about where a
                // word ends.
                self.cell = Some(CellPass {
                    width: None,
                    borders: borders[at],
                });
                self.holder = self.holds(content_width);
                let max = self.measure_content(inner, MAX_MEASURE, depth + 1, avoid)?;
                self.cell = Some(CellPass {
                    width: None,
                    borders: borders[at],
                });
                self.holder = self.holds(content_width);
                let min = self.measure_content(inner, 0.0, depth + 1, avoid)?;
                (min, max.max(min))
            };
            cells.push(CellWidths {
                left: slot.left,
                columns: slot.columns,
                min,
                max,
                specified: specified[at],
            });
        }

        // **The third.** §17.5.2.2 spreads every spanning cell over every
        // column it touches, which is the product a nested table multiplies:
        // the inner table's whole distribution runs once inside each of the
        // outer cell's three layouts.
        let mut spread = grid.columns;
        for slot in &grid.slots {
            spread = spread.saturating_add(slot.columns);
        }
        self.budget.spend_layout(spread)?;

        let columns: Vec<f64> = if let Some(mark) = mark {
            mark.columns.clone()
        } else if fixed_layout {
            let first: Vec<CellWidths> = grid
                .slots
                .iter()
                .enumerate()
                .filter(|(_, slot)| slot.top == 0)
                .map(|(at, slot)| CellWidths {
                    left: slot.left,
                    columns: slot.columns,
                    min: 0.0,
                    max: 0.0,
                    specified: specified[at],
                })
                .collect();
            table::fixed(grid.columns, &declared, &first, available)
        } else {
            let constraints = table::constraints(grid.columns, &cells, &declared);
            // §17.5.2.2's second pass, over the columns alone.
            let capmin = capmin - spacing_total;
            let used = match style.width {
                Size::Auto => table::automatic_width(&constraints, available, capmin),
                Size::Length(_) => available.max(capmin),
            };
            table::distribute(&constraints, used)
        };

        let table_width = columns.iter().sum::<f64>() + spacing_total;
        // The record was made at the containing block's width, because `block`
        // cannot know a table's used width until §17.5.2 has run over its
        // contents. This is the one place a block record is corrected after the
        // fact, and the alternative -- a table box painted the full width of
        // the page with its cells in the left half of it -- is a background
        // that is visibly wrong and a border that is silently in the wrong
        // place.
        let spare = content_width - table_width;
        self.flow.blocks[block].width -= spare;
        // And what it leaves of the containing block is its `auto` margins', which
        // for a width that is stated have had it ([`Builder::horizontal`]).
        let shift = match style.width {
            Size::Auto if !in_parts => spare.max(0.0) * leading_share(style),
            Size::Auto | Size::Length(_) => 0.0,
        };
        self.flow.blocks[block].x += shift;
        let content_x = content_x + shift;
        if style.position != Position::Static || style.transformed() {
            if let Some(Anchor { rect, .. }) = self.positioned.last_mut() {
                rect.left += shift;
                rect.width -= spare;
            }
        }
        if table_width > content_width + EPSILON {
            self.warn(Warning::ContentOverflowedPage);
        }
        if let Some(measured) = &mut self.measured {
            measured.reach(content_x + table_width);
        }
        let first = rows_of.first().copied();
        let within = (content_x, table_width);
        let own = self.captioned(&tree, first, block, within, edges, depth, avoid)?;

        let mut lefts = Vec::with_capacity(grid.columns);
        let mut x = content_x + hspacing;
        for width in &columns {
            lefts.push(x);
            x += width + hspacing;
        }
        let is_spaced = hspacing > 0.0 || vspacing > 0.0;
        let (grounds, column_boxes) = self.grounds(&tree, (&lefts, &columns), is_spaced, apart);
        // The rows of its body are where the last part had them, and the footer that pages
        // have before its place is known begins from itself.
        let bands = grid.bands();
        let known = mark.map_or(&[][..], |mark| &mark.bands);
        let is_body = |band: &&(usize, usize)| (ends.header..ends.footer).contains(&band.0);
        let body = bands.iter().filter(is_body).zip(known);
        let mut begins: Vec<(usize, f64)> = body.map(|(band, known)| (band.0, known.top)).collect();
        if is_there_again {
            begins.push((ends.footer, 0.0));
        }
        let table = Ruled {
            tree: &tree,
            grid: &grid,
            rows_of: &rows_of,
            solid: &solid,
            columns: &columns,
            lefts: &lefts,
            left: content_x,
            width: table_width,
            containing: content_width,
            hspacing,
            vspacing,
            depth,
            avoid,
            in_parts,
            begins: &begins,
            grounds: &grounds,
        };
        let mut set = self.set_rows(&table, &borders, 0..grid.rows)?;

        // The footer that other pages have, where its borders are not those of the one
        // under the last row.
        let mut against = borders.clone();
        for (at, border) in foot.zip(&under_first) {
            against[at] = Some(*border);
        }
        let mut copy = match against == borders {
            true => None,
            false => Some(self.set_again(&table, &against, ends.footer..grid.rows)?),
        };
        let footer = &copy.as_ref().unwrap_or(&set).tops;
        ends.give_room(
            has_again[0].then(|| set.under(ends.header - 1, vspacing)),
            has_again[1].then(|| (footer[ends.footer], footer[grid.rows])),
            vspacing,
            (edges.top, edges.bottom),
            self.page.1,
        );

        // Step 8: emit, in visual order. The margins standing at this position
        // are committed first -- CSS 2.2 §8.3.1 does not collapse a table's
        // margins through it, and the first thing emitted here is not a margin.
        self.commit_margin();
        let first_item = self.flow.items.len();
        // A column is as high as all the rows are, without the spacing over them and under
        // them (§17.5.1).
        let columns_of = column_boxes.len();
        self.flow
            .blocks
            .extend(column_boxes.into_iter().map(|mut record| {
                record.first = Some(first_item + 1);
                record.last = first_item + 2 * bands.len();
                record
            }));
        let mut groups = [None; 2];
        let mut open_group: Option<usize> = None;
        // Where the body's rows are that the last part knew of, one after the other.
        let mut known = known.iter();
        let mut body = None;
        let mut ys = Vec::new();
        let mut body_top = 0.0;
        for (at, &(from, to)) in bands.iter().enumerate() {
            if from == ends.header {
                body_top = self.y + vspacing;
            }
            let is_body = (ends.header..ends.footer).contains(&from);
            if is_body && in_parts {
                self.y = known.next().map_or(self.y, |band| band.y);
                ys.push(self.y);
                body = body.or(Some(first_item + 2 * at));
            }
            let group_index = rows_of[from].0;
            let is_next = open_group != Some(group_index);
            if is_next && open_group.take().is_some() {
                self.open.pop();
            }
            // §17.6.1's vertical spacing, above every band including the
            // first. It is a `Margin` item and not an `Edge`, so it is
            // §13.3.3's case (1) -- the break position a table between two
            // pages needs.
            let place = self.row_break(&tree, &rows_of, from, avoid, &ends);
            self.emit(vspacing, ItemKind::Margin(place), true);
            // A row group is from its first cell to its last (§17.5.1), and none of the
            // space round them.
            if let Some(group_node) = tree.groups[group_index].node.filter(|_| is_next) {
                self.budget.spend_box()?;
                let width = (table_width - 2.0 * hspacing).max(0.0);
                let record = self.record(group_node, content_x + hspacing, width);
                if grounds.split.get(group_index) == Some(&true) {
                    let own = &mut self.flow.blocks[record];
                    own.give_ground_up();
                    let number = grounds.groups.get(group_index).copied().flatten();
                    own.ground = number.map_or(Ground::None, Ground::Is);
                }
                self.open.push(record);
                open_group = Some(group_index);
                match tree.groups[group_index].kind {
                    GroupKind::Header => groups[0] = Some(record),
                    GroupKind::Body => {}
                    GroupKind::Footer => groups[1] = Some(record),
                }
            }
            for row in from + 1..to {
                if self.row_break(&tree, &rows_of, row, avoid, &ends).forced {
                    self.warn(Warning::BreakAcrossARowspan);
                    if let Some(seen) = set.seen.get_mut(row) {
                        tell(&mut seen.warnings, &[(Warning::BreakAcrossARowspan, 1)]);
                    }
                }
            }
            let band = self.band(&table, &mut set, from, to)?;
            self.emit(
                set.height(from, to, vspacing),
                ItemKind::Rows(Box::new(band)),
                true,
            );
        }
        if open_group.is_some() {
            self.open.pop();
        }
        // And below the last one, which is what makes the table's own content
        // height include §17.6.1's last spacing. A break in it is one after the
        // table, so it is the margin there that says whether there may be one:
        // over it with an edge between them, the edge would be left by itself.
        let last = MarginBreak {
            allowed_by_b: !avoid,
            ends_rows: true,
            ..MarginBreak::default()
        };
        self.emit(vspacing, ItemKind::Margin(last), true);
        let copy = match &mut copy {
            Some(copy) => Some(self.again(&table, copy, &bands, ends.footer)?),
            None => None,
        };
        let repeats = ends.placed(
            &self.flow,
            (own, columns_of),
            groups,
            (&bands, first_item),
            body_top,
            copy,
        );
        self.flow.repeats.extend(repeats);
        if in_parts {
            self.end_parts();
            if let Some(body) = body {
                let head = grid.slots_of(0..ends.header);
                let head = borders[head].iter().copied().flatten().collect();
                self.note_rows(
                    &table,
                    &ends,
                    (&bands, &ys),
                    body,
                    &set,
                    collapsing,
                    [head, under_first],
                );
            }
        }
        Ok(own)
    }

    /// Step 7: the cells of `rows`, each at its columns' width and in document order, and
    /// how high that makes their rows, `borders` being those of each slot of the grid.
    fn set_rows(
        &mut self,
        table: &Ruled<'_>,
        borders: &[Option<Collapsed>],
        rows: Range<usize>,
    ) -> Result<SetRows, Refusal> {
        let Ruled {
            tree,
            grid,
            rows_of,
            vspacing,
            ..
        } = *table;
        let slots = grid.slots_of(rows.clone());
        let mut document: Vec<usize> = slots.clone().collect();
        crate::sort::by_key(&mut document, |at| {
            let slot = &grid.slots[*at];
            (slot.group, slot.row, slot.cell)
        });
        let mut laid: Vec<Option<Sublayout>> = (0..grid.slots.len()).map(|_| None).collect();
        let mut seen: Vec<Seen> = Vec::new();
        for &at in &document {
            let slot = grid.slots[at];
            let group = &tree.groups[slot.group];
            let row = &group.rows[slot.row];
            let cell = &row.cells[slot.cell];
            let width = table.width_of(&slot);
            while table.in_parts && seen.len() <= slot.top {
                seen.push(self.begin_row(table, rows.start, seen.len()));
            }
            self.cell = Some(CellPass {
                width: Some(width),
                borders: borders[at],
            });
            self.holder = self.holds(table.containing);
            let round = self.decorate(group.node.into_iter().chain(row.node))?;
            let before = table.in_parts.then(|| std::mem::take(&mut self.warnings));
            let sub = self.sublayout(cell.content.node(), width, table.depth + 1, table.avoid)?;
            if let (Some(before), Some(row)) = (before, seen.last_mut()) {
                let said = std::mem::replace(&mut self.warnings, before);
                let said: Vec<(Warning, usize)> = said.into_iter().collect();
                for (warning, count) in &said {
                    *self.warnings.entry(warning.clone()).or_insert(0) += count;
                }
                tell(&mut row.warnings, &said);
            }
            laid[at] = Some(sub);
            self.undecorate(round);
        }
        while table.in_parts && seen.len() < rows.end {
            seen.push(self.begin_row(table, rows.start, seen.len()));
        }

        // **§17.5.3's `vertical-align`, which is where the property does most
        // of its work in a real book.** Four values apply to a cell -- `top`,
        // `middle`, `bottom` and `baseline` -- and §17.5.3 says the other four
        // *"behave as `baseline`"*, which is why the match below has no arm for
        // them rather than an arm that guesses.
        //
        // `baseline` is the initial value and it is **not** the same as `top`:
        // it puts every cell's first line on one row baseline, so a row holding
        // a large heading and small body text has them sitting on a line rather
        // than both starting at the row's top edge. It is also the one value
        // that changes how tall the row has to be, which is why it is settled
        // here, before the heights, and the other three below them.
        let slots = || slots.clone().map(|at| (at, &grid.slots[at]));
        let mut alignment = vec![VerticalAlign::Baseline; grid.slots.len()];
        for (at, slot) in slots() {
            let cell = &tree.groups[slot.group].rows[slot.row].cells[slot.cell];
            alignment[at] = consume(&cell.content.node().style).vertical_align;
        }
        //
        // A cell with no line in it has nothing to put there. The section gives it the
        // foot of its content for a baseline, which would set a picture on the line and
        // move the words beside it down to the picture's foot. It is at the top of its
        // row instead, and has no part in where the row's baseline is.
        let cell_baseline: Vec<Option<f64>> = laid
            .iter()
            .map(|sub| sub.as_ref().and_then(first_baseline))
            .collect();
        // How far each cell's content is pushed down inside its own box.
        let mut lead = vec![0.0f64; grid.slots.len()];
        let mut row_baseline = vec![0.0f64; grid.rows];
        for (at, slot) in slots() {
            // A spanning cell has no single row to share a baseline with, so
            // §17.5.3's alignment is taken over its whole box below instead.
            if slot.rows == 1 && matches!(alignment[at], VerticalAlign::Top) {
                continue;
            }
            if slot.rows == 1
                && !matches!(alignment[at], VerticalAlign::Middle | VerticalAlign::Bottom)
            {
                let own = cell_baseline[at].unwrap_or(0.0);
                row_baseline[slot.top] = row_baseline[slot.top].max(own);
            }
        }
        for (at, slot) in slots() {
            if slot.rows == 1
                && !matches!(
                    alignment[at],
                    VerticalAlign::Top | VerticalAlign::Middle | VerticalAlign::Bottom
                )
            {
                let down = cell_baseline[at].map_or(0.0, |own| row_baseline[slot.top] - own);
                lead[at] = down.max(0.0);
            }
        }

        // §17.5.3's row heights: the rows a cell does not span first, then the
        // ones it does. The order is the same as the width algorithm's and for
        // the same reason -- a spanning cell met first would put its whole
        // height into its top row.
        let mut heights = vec![0.0f64; grid.rows];
        for grid_row in rows.clone() {
            let (group, row) = rows_of[grid_row];
            if let Some(row_node) = tree.groups[group].rows[row].node {
                heights[grid_row] = definite_height(&consume(&row_node.style)).unwrap_or(0.0);
            }
        }
        for (at, slot) in slots() {
            if slot.rows == 1 {
                // The lead is part of the height: a cell pushed down to reach
                // its row's baseline needs the room it was pushed into, and a
                // build that added the two the other way round draws the last
                // line of the tallest-baselined cell over the row below.
                let height = laid[at].as_ref().map_or(0.0, |sub| sub.height) + lead[at];
                heights[slot.top] = heights[slot.top].max(height);
            }
        }
        for (at, slot) in slots() {
            if slot.rows <= 1 {
                continue;
            }
            let have: f64 = heights[slot.top..slot.top + slot.rows].iter().sum::<f64>()
                + (slot.rows - 1) as f64 * vspacing;
            let want = laid[at].as_ref().map_or(0.0, |sub| sub.height);
            if want > have {
                let extra = (want - have) / slot.rows as f64;
                for height in &mut heights[slot.top..slot.top + slot.rows] {
                    *height += extra;
                }
            }
        }
        let mut tops = vec![0.0; grid.rows + 1];
        let mut y = 0.0;
        let first = rows.start;
        let known = table.begins.iter().skip_while(|(at, _)| *at < first);
        let mut known = known.peekable();
        for row in rows {
            y = known
                .next_if(|(at, _)| *at == row)
                .map_or(y, |known| known.1);
            tops[row] = y;
            y += heights[row] + vspacing;
            tops[row + 1] = y;
        }
        let mut set = SetRows {
            laid,
            lead,
            heights,
            tops,
            seen,
        };
        // And now the three values that are measured against the cell's box
        // rather than against its row's baseline, which needs the heights.
        for (at, slot) in slots() {
            let alignment = alignment[at];
            if !matches!(
                alignment,
                VerticalAlign::Top | VerticalAlign::Middle | VerticalAlign::Bottom
            ) {
                continue;
            }
            let box_height = set.height(slot.top, slot.top + slot.rows, vspacing);
            let content = set.laid[at].as_ref().map_or(0.0, |sub| sub.height);
            let free = (box_height - content).max(0.0);
            set.lead[at] = match alignment {
                VerticalAlign::Bottom => free,
                VerticalAlign::Middle => free / 2.0,
                _ => 0.0,
            };
        }
        Ok(set)
    }

    /// The footer's `rows` as other pages have them, whose `borders` are not those that
    /// they have under the last row. They are the same rows: what was not honoured in them
    /// is told of already, and their text is read as theirs is.
    fn set_again(
        &mut self,
        table: &Ruled<'_>,
        borders: &[Option<Collapsed>],
        rows: Range<usize>,
    ) -> Result<SetRows, Refusal> {
        let warnings = std::mem::take(&mut self.warnings);
        let resume = self.sequence;
        let set = self.set_rows(table, borders, rows);
        self.sequence = resume;
        self.warnings = warnings;
        let mut set = set?;
        for sub in set.laid.iter_mut().flatten() {
            // What is out of the flow in it is on the page that has the footer itself.
            sub.placings.clear();
        }
        Ok(set)
    }

    /// The items of those rows, from the one at `first` on, one after the other.
    fn again(
        &mut self,
        table: &Ruled<'_>,
        set: &mut SetRows,
        bands: &[(usize, usize)],
        first: usize,
    ) -> Result<Vec<Item>, Refusal> {
        let spacing = || Item {
            y: 0.0,
            height: table.vspacing,
            kind: ItemKind::Margin(MarginBreak::default()),
        };
        let mut items = Vec::new();
        for &(from, to) in bands.iter().filter(|band| band.0 >= first) {
            items.push(spacing());
            let band = self.band(table, set, from, to)?;
            items.push(Item {
                y: 0.0,
                height: set.height(from, to, table.vspacing),
                kind: ItemKind::Rows(Box::new(band)),
            });
        }
        items.push(spacing());
        Ok(items)
    }

    /// What §13.3.3's rules say of a page break over the row `at` of a table.
    ///
    /// Between two rows, what meets there: rule A is over the break values of
    /// both, and of their groups where one group ends and another begins, and rule
    /// B over the group that both are in and over what the table is in. A header
    /// that each page has is on the page of the first row under it, and a footer on
    /// that of the last row over it, as `page-break-after: avoid` and `-before`
    /// would have them: the page it is not on has it again.
    #[inline(never)]
    fn row_break(
        &self,
        tree: &TableBox<'_>,
        rows_of: &[(usize, usize)],
        at: usize,
        avoid: bool,
        ends: &Ends,
    ) -> MarginBreak {
        let Some(above) = at.checked_sub(1) else {
            return self.break_before_first(avoid);
        };
        let (above, below) = (rows_of[above], rows_of[at]);
        let together = above.0 == below.0 && tree.groups[below.0].keeps_together();
        let ([a, b], [c, d]) = (tree.breaks_under(above), tree.breaks_over(below));
        let mut place = MarginBreak::of([a, b, c, d], avoid || together);
        if ends.kept(at) && !place.forced {
            place.allowed_by_a = false;
        }
        place
    }

    /// What §13.3.3's rules say of a page break over the first row of a table, or
    /// over the first line of a flex container: it is one over all of them, so it
    /// is the margin there that says whether there may be one. An edge between the
    /// two would be left by itself, and then there may be none.
    fn break_before_first(&self, avoid: bool) -> MarginBreak {
        MarginBreak {
            allowed_by_a: match self.flow.items.last().map(|item| &item.kind) {
                Some(ItemKind::Margin(over)) => over.allowed_by_a,
                _ => false,
            },
            allowed_by_b: !avoid,
            ..MarginBreak::default()
        }
    }

    /// A multi-column container in a flow that is measured: what is in its columns is
    /// laid out as one, and says how wide each of them has to be, and what spans them
    /// how wide they are together.
    ///
    /// It has the columns it asks for by number, but where it can be narrower than
    /// those are at the width it asks for as well, and then it has one.
    fn columns_measured(
        &mut self,
        node: &BoxNode,
        style: &Consumed,
        content_x: f64,
        content_width: f64,
        depth: usize,
        avoid: bool,
    ) -> Result<(), Refusal> {
        let block = self.open.last().copied().unwrap_or_default();
        let children: &[BoxNode] = match &node.content {
            Content::Children(children) => children,
            _ => &[],
        };
        let (mut column, mut across) = (0.0f64, 0.0f64);
        let mut rest = Some(children);
        while let Some(run) = rest {
            let to = run.iter().position(spans_columns).unwrap_or(run.len());
            // No children is text, which is laid out as the one run that it is.
            let set = (!children.is_empty()).then_some(&run[..to]);
            self.children(
                node,
                set,
                style,
                content_x,
                content_width,
                depth,
                avoid,
                block,
            )?;
            column = column.max(self.take_width());
            if let Some(spanner) = run.get(to) {
                self.block(spanner, content_width, content_x, depth + 1, avoid, 0)?;
                across = across.max(self.take_width());
            }
            rest = run.get(to + 1..);
        }
        let gap = style.gap_px(style.column_gap, content_width);
        let widest = self.measured.as_ref().is_some_and(|flow| flow.widest);
        let (count, least) = match (style.column_count, style.column_width) {
            (ColumnCount::Count(count), ColumnWidth::Auto) => (count, 0.0),
            (ColumnCount::Count(count), ColumnWidth::Px(px)) if widest => (count, px),
            (ColumnCount::Auto, ColumnWidth::Px(px)) if widest => (1, px),
            _ => (1, 0.0),
        };
        let count = f64::from(count.max(1));
        let across = across.max(self.columned.map_or(0.0, |columned| columned.across));
        if let Some(measured) = &mut self.measured {
            let columns = column.max(least) * count + gap * (count - 1.0);
            measured.reach(content_x + columns.max(across));
        }
        Ok(())
    }

    /// How wide what the innermost open box of a measured flow holds has been, which
    /// is then as if it held nothing.
    fn take_width(&mut self) -> f64 {
        let flow = self.measured.as_mut();
        let holding = flow.and_then(|measured| measured.open.last_mut());
        holding.map_or(0.0, |holding| std::mem::take(&mut holding.width))
    }

    /// A multi-column container's content, `css-multicol-1`.
    ///
    /// **One flow item, `N` columns inside it.** A column of a multi-column
    /// container reads to its bottom and then jumps back to the top of the next
    /// one, which is the one thing a flow whose `y` never goes backwards cannot
    /// say — so the container is an [`Abreast`], the same answer a table band
    /// and a flex line already are, and one of them for each page that it is on:
    /// [`crate::fragment`] cuts a band at one height over every column of it, and a
    /// set of columns that no page has room for would be read across them.
    ///
    /// The steps are §3's and §4's, and each has an answer of its own:
    ///
    /// 1. §3.4's pseudo-algorithm turns `column-count`, `column-width` and the
    ///    gap into a used count and a used width — [`column_geometry`];
    /// 2. the content is laid out **once**, at one column's width, in a flow of
    ///    its own;
    /// 3. §7's `column-fill: balance` finds the shortest height that still fits
    ///    the content in that many columns — [`balance`] over [`fill`] — and
    ///    `auto` fills them one after another to the height that the box states
    ///    ([`Filling`]), and either no higher than the page has room for ([`sets`]);
    /// 4. the flow is sliced at those heights and the slices are placed side by
    ///    side;
    /// 5. §5's rule is drawn down the middle of each gap.
    ///
    /// The content is laid out once and sliced, rather than laid out per
    /// column: a column is not a narrower rendering of the content, it is the
    /// **same** rendering cut in a different place, and a build that re-laid
    /// each column would break the same paragraph twice and lose the join.
    fn columns(
        &mut self,
        node: &BoxNode,
        style: &Consumed,
        content_x: f64,
        content_width: f64,
        depth: usize,
        avoid: bool,
    ) -> Result<(), Refusal> {
        if self.measured.is_some() {
            let outer = self.open_columns(content_width, 0);
            let laid = self.columns_measured(node, style, content_x, content_width, depth, avoid);
            self.columned = outer;
            return laid;
        }
        let outer = self.open_columns(content_width, 1);
        let laid = self.columns_laid(node, style, content_x, content_width, depth, avoid);
        self.columned = outer;
        laid
    }

    /// The same in a flow that is not measured.
    fn columns_laid(
        &mut self,
        node: &BoxNode,
        style: &Consumed,
        content_x: f64,
        content_width: f64,
        depth: usize,
        avoid: bool,
    ) -> Result<(), Refusal> {
        // §5.1's gap is `css-align-3` §8.1's, and `normal` is one em **because
        // this box turned out to be multi-column** — which is why the value is
        // carried unresolved as far as here.
        let gap = style.gap_px(style.column_gap, content_width);
        let (count, width) = column_geometry(style, content_width, gap);
        let geometry = (count, width, gap);
        // The container is the innermost box that is open, and what it holds is
        // counted from here where an edge of its own is above it.
        let block = self.open.last().copied().unwrap_or_default();
        let opened = self.flow.blocks[block].first.map(|_| self.y);
        // §6's `column-span: all`: a spanning box *"interrupts"* the columns,
        // is laid out across the container's whole width, and the columns
        // resume beneath it — so a container with spanning children is
        // several column sets, one per run of the children between them, each
        // balanced on its own, with the spanners as ordinary blocks between.
        // A spanner is an in-flow block-level **child** here; one deeper in
        // the tree interrupts the set that it is met in ([`Builder::spanner`]).
        let Content::Children(children) = &node.content else {
            let filling = Filling::of(style, 0.0);
            return self.column_set(
                node, None, style, content_x, depth, avoid, geometry, filling,
            );
        };
        if !children.iter().any(spans_columns) {
            let filling = Filling::of(style, 0.0);
            return self.column_set(
                node, None, style, content_x, depth, avoid, geometry, filling,
            );
        }
        // *"Content in the normal flow that appears before the element is
        // automatically balanced across all columns before the element
        // appears"*, whatever `column-fill` says. What is after the last one is
        // filled to what the container has left.
        let mut from = 0;
        for (at, child) in children.iter().enumerate() {
            if !spans_columns(child) {
                continue;
            }
            self.column_run(
                node,
                &children[from..at],
                style,
                content_x,
                depth,
                avoid,
                geometry,
                Filling::Balanced,
            )?;
            self.commit_margin();
            self.block(child, content_width, content_x, depth + 1, avoid, 0)?;
            self.commit_margin();
            from = at + 1;
        }
        let begins = opened.unwrap_or_else(|| self.content_start(block, None));
        self.column_run(
            node,
            &children[from..],
            style,
            content_x,
            depth,
            avoid,
            geometry,
            Filling::of(style, self.y - begins),
        )
    }

    /// One run of a multi-column container's children between two spanners,
    /// as a column set of its own: the container's box with only these
    /// children laid out in it, so [`Builder::column_set`] lays them out and
    /// balances them as it does a whole container's. A run of nothing is no
    /// set.
    ///
    /// **The run is borrowed, not copied.** A copy of the container holding a
    /// copy of the run was the first way of saying this, and it is a copy of
    /// the whole subtree, alive while that subtree is laid out — so nested
    /// multi-column containers each with a spanner held one copy per level at
    /// once, a few hundred kilobytes of markup becoming gigabytes.
    #[allow(clippy::too_many_arguments)]
    fn column_run(
        &mut self,
        node: &BoxNode,
        run: &[BoxNode],
        style: &Consumed,
        content_x: f64,
        depth: usize,
        avoid: bool,
        geometry: (usize, f64, f64),
        filling: Filling,
    ) -> Result<(), Refusal> {
        if run.iter().all(|child| child.style.display == Display::None) {
            return Ok(());
        }
        self.column_set(
            node,
            Some(run),
            style,
            content_x,
            depth,
            avoid,
            geometry,
            filling,
        )
    }

    /// A `display: flex` box's content, `css-flexbox-1` §9.
    ///
    /// §9's own numbered order, and every step is separable:
    ///
    /// 1. §4 generates the items, wrapping each run of child text in an
    ///    anonymous block container;
    /// 2. §9.2 sizes each item along the main axis — `flex-basis`, then the
    ///    main size property, then the content — and clamps it by §4.5's
    ///    automatic minimum;
    /// 3. §5.4 puts the items into order-modified document order;
    /// 4. §9.3 collects them into flex lines;
    /// 5. §9.7 resolves each line's flexible lengths;
    /// 6. every item is laid out at its used main size, **in document order**,
    ///    so the reading-order stamps ascend with the source;
    /// 7. §9.4 sizes the lines in the cross axis and stretches the items that
    ///    asked for it;
    /// 8. §8.2 and §8.3 position the items, §8.4 the lines, and the items are
    ///    emitted in **order-modified** order.
    ///
    /// Steps 6 and 8 being different orders is §5.4's own note — `order` *"does
    /// not affect ordering in non-visual media"* — and is the third time this
    /// crate has met the same shape: a float, a `<tfoot>`, and now this.
    fn flex(
        &mut self,
        node: &BoxNode,
        style: &Consumed,
        content_x: f64,
        content_width: f64,
        depth: usize,
        avoid: bool,
    ) -> Result<(), Refusal> {
        let row = style.flex_direction.is_row();
        let wrap = style.flex_wrap;
        let (boxes, apart) = flex_boxes(node);
        if boxes.is_empty() && apart.is_empty() {
            return Ok(());
        }
        // The layout total, charged before the loop on what the items have
        // undertaken to cost: three trials and up to two layouts each, which is
        // `MAX_LINE_BREAK_WORK`'s posture and the reason a container with four
        // million items is a refusal rather than a memory graph.
        self.budget.spend_layout(boxes.len().saturating_mul(5))?;
        for item in &boxes {
            if matches!(item, ItemBox::Anonymous(_)) {
                self.budget.spend_box()?;
            }
        }

        // A column container's cross axis is the inline one, so its cross size
        // is the measure and is always definite; a row container's is the block
        // one, and is definite only where the container states a height. What it
        // states is held to its `min-height` and `max-height` (CSS 2.2 §10.7), as
        // what its items come to is.
        let least = crate::style::min_length(style.min_height, None);
        let most = crate::style::max_length(style.max_height, None);
        let stated_height = definite_height(style).map(|height| clamp_size(height, least, most));
        let (container_main_definite, container_cross_definite) = if row {
            (Some(content_width), stated_height)
        } else {
            (stated_height, Some(content_width))
        };
        // What is out of the flow is laid out where the document has it among the items,
        // for its text to be read there, and is placed once it is known how large the
        // container is.
        let mut apart = apart.into_iter().peekable();
        let mut met: Vec<(usize, AlignItems)> = Vec::new();
        if boxes.is_empty() {
            self.flex_apart(
                &mut apart,
                0,
                style,
                content_x,
                (depth + 1, avoid),
                &mut met,
            )?;
            let own = |definite: Option<f64>| definite.unwrap_or(clamp_size(0.0, least, most));
            let (main, cross) = (own(container_main_definite), own(container_cross_definite));
            self.stand_as_items(&met, style, main, cross);
            return Ok(());
        }

        // `css-align-3` §8.1's two gaps, sorted onto the two axes — and the
        // mapping is the **axis** and not the direction: `column-gap` is always
        // the inline-axis gap, so it separates the *items* of a row container
        // and the *lines* of a column one, and `row-gap` is the other way. A
        // build that read `column-gap` as "the gap between flex items" gets
        // every row container right and every column container wrong.
        //
        // A percentage is of the container's own content box in that axis, and
        // its block size is `auto` until its content is laid out — so a
        // percentage `row-gap` here resolves against nothing and is zero, which
        // is §8.1's answer for an indefinite size rather than a guess.
        let inline_gap = style.gap_px(style.column_gap, content_width);
        let block_gap = style.gap_px(style.row_gap, stated_height.unwrap_or(0.0));
        let (main_gap, cross_gap) = if row {
            (inline_gap, block_gap)
        } else {
            (block_gap, inline_gap)
        };

        // ---- steps 1 and 2: the items, sized along the main axis ------------
        let mut items: Vec<FlexItem> = Vec::with_capacity(boxes.len());
        let mut cross_inner: Vec<f64> = Vec::with_capacity(boxes.len());
        // What each counts for in the width of the container, where that is measured.
        let widest = self.measured.as_ref().map(|measured| measured.widest);
        let mut counted: Vec<f64> = Vec::with_capacity(boxes.len());
        for item in &boxes {
            let inner = item.node();
            let consumed = self.consumed_apart(inner);
            // CSS 2.2 §8.3: a percentage margin or padding is a percentage of
            // the containing block's **width**, on all four sides. §9 changes
            // nothing about that, so a `margin-top: 10%` on an item in a column
            // container is still ten per cent of the container's width.
            let (main_lead, main_trail, cross_lead, cross_trail) = if row {
                (Side::Left, Side::Right, Side::Top, Side::Bottom)
            } else {
                (Side::Top, Side::Bottom, Side::Left, Side::Right)
            };
            let margin = |side| consumed.margin_px(side, content_width);
            let inset =
                |side| consumed.padding_px(side, content_width) + consumed.border_width.get(side);
            let autos = |lead, trail, turned: bool| {
                let auto = |side| consumed.margin.get(side) == MarginValue::Auto;
                match turned {
                    true => [auto(trail), auto(lead)],
                    false => [auto(lead), auto(trail)],
                }
            };
            let main_auto = autos(main_lead, main_trail, style.flex_direction.is_reversed());
            let turned = flex::cross_position(wrap, 0.0, 0.0, 1.0) > 0.0;
            let cross_autos = autos(cross_lead, cross_trail, turned);
            let margin_main = margin(main_lead) + margin(main_trail);
            let margin_cross = margin(cross_lead) + margin(cross_trail);
            let inset_main = inset(main_lead) + inset(main_trail);
            let inset_cross = inset(cross_lead) + inset(cross_trail);

            let (main_property, cross_property) = if row {
                (consumed.width, consumed.height)
            } else {
                (consumed.height, consumed.width)
            };
            // A percentage of an indefinite main size behaves as `auto`, which
            // is CSS 2.2 §10.5's rule for a height against an `auto` containing
            // block and `css-flexbox-1` §9.2's for a percentage `flex-basis`.
            let definite_main = |size: Size| -> Option<f64> {
                match size {
                    Size::Length(LengthPercentage::Px(px)) => Some(px),
                    Size::Length(LengthPercentage::Percent(percent)) => {
                        container_main_definite.map(|main| main * percent / 100.0)
                    }
                    Size::Auto => None,
                }
            };
            // `box-sizing: border-box` measures `width` — and `flex-basis`,
            // which §7.2.3 sizes *"as for `width`"* — from the border box, and
            // every size in §9 is a content one. `css-ui-3` §5.1 puts the
            // min/max properties in the same sentence as `width`, so the two
            // conversions below are the same closure at two insets rather than
            // a special case for the size property.
            let to_content = |value: f64| match consumed.box_sizing {
                BoxSizing::ContentBox => value.max(0.0),
                BoxSizing::BorderBox => (value - inset_main).max(0.0),
            };
            // The two main-axis sizing properties, which are **not** the same
            // pair in the two directions: `min-width` is a main minimum in a
            // row container and a cross one in a column container. A build that
            // read `min_width` on the main axis of both honours half the books
            // and silently ignores the other half.
            let (min_main_size, max_main_size) = if row {
                (consumed.min_width, consumed.max_width)
            } else {
                (consumed.min_height, consumed.max_height)
            };
            let stated_min_main =
                crate::style::min_length(min_main_size, container_main_definite).map(to_content);
            let stated_max_main =
                crate::style::max_length(max_main_size, container_main_definite).map(to_content);
            let specified_main = definite_main(main_property).map(to_content);
            // §9.2 step 3: `flex-basis` first, and the main size property only
            // where it is `auto`. The two are read in that order rather than
            // the other because that is the whole point of the property: an
            // item with `width: 200px; flex-basis: 0` is flexed from zero.
            let basis = match consumed.flex_basis {
                Size::Auto => specified_main,
                other => definite_main(other).map(to_content),
            };

            let available_cross = (content_width - margin_cross - inset_cross).max(0.0);
            let (min_main, max_main, item_cross) = if row {
                self.flex_pass = Some(FlexPass::Measure);
                self.holder = self.holds(content_width);
                let min = self.measure_content(inner, 0.0, depth + 1, avoid)?;
                self.flex_pass = Some(FlexPass::Measure);
                self.holder = self.holds(content_width);
                let max = self.measure_content(inner, MAX_MEASURE, depth + 1, avoid)?;
                // A row container's cross size is a height, which is not known
                // until the item has been laid out at its used main size. Zero
                // is a placeholder the layout below replaces.
                (min, max, 0.0)
            } else {
                // A column container's main size is a **height**, so the two
                // content sizes §9.2 asks for are the same number: a box's
                // height at a stated width is not a range. What is a range is
                // the cross axis, and that is what the two trials measure here.
                self.flex_pass = Some(FlexPass::Measure);
                self.holder = self.holds(content_width);
                let min_cross = self.measure_content(inner, 0.0, depth + 1, avoid)?;
                self.flex_pass = Some(FlexPass::Measure);
                self.holder = self.holds(content_width);
                let max_cross = self.measure_content(inner, MAX_MEASURE, depth + 1, avoid)?;
                // `css-sizing-3`'s fit-content: the max-content size, floored
                // by the min-content size and capped by what there is room for.
                let fit = max_cross.min(available_cross.max(min_cross));
                let stretched = consumed.align_self.resolve(style.align_items)
                    == AlignItems::Stretch
                    && matches!(cross_property, Size::Auto)
                    && cross_autos == [false, false]
                    && !wrap.wraps()
                    && widest.is_none();
                // §9.4 step 11's stretch and `css-sizing-3`'s fit-content are
                // both *"clamped by the used min and max cross sizes"*, and
                // **the clamp is not written here**, which is a finding and not
                // an omission. Every flex item is laid out again through
                // [`Builder::block`], which applies §10.4 to the width it is
                // given; a column container's cross size is always definite, so
                // the line's own cross extent is the container's either way;
                // and the two content measurements above go through the same
                // block path and come back clamped. A clamp added here was
                // reverted when its counted injection fired **zero** — there is
                // no fixture that can tell the two builds apart, which is the
                // definition of code that is not doing anything.
                //
                // Its own `width` comes before both (§9.4 step 7), and is clamped,
                // being what the item is aligned by.
                let stated = match cross_property {
                    Size::Auto => None,
                    Size::Length(length) => {
                        let inside = |width: f64| match consumed.box_sizing {
                            BoxSizing::ContentBox => width.max(0.0),
                            BoxSizing::BorderBox => (width - inset_cross).max(0.0),
                        };
                        let of = Some(content_width);
                        Some(clamp_size(
                            inside(resolve_length(length, content_width)),
                            crate::style::min_length(consumed.min_width, of).map(inside),
                            crate::style::max_length(consumed.max_width, of).map(inside),
                        ))
                    }
                };
                let cross = match stated {
                    Some(width) => width,
                    None if stretched => available_cross,
                    None => fit,
                };
                self.holder = self.holds(content_width);
                let height = self.trial_height(inner, cross, depth + 1, avoid)?;
                (height, height, cross)
            };
            let base = basis.unwrap_or(max_main);
            // §4.5 applies to `min-width: auto` and to nothing else, so a
            // stated minimum **replaces** the automatic one rather than losing
            // to it. Where the value is `auto`: §4.5's content-based minimum,
            // *"further clamped by"* the item's own specified size where it has
            // one — without which a `flex: 0 0 40px` item holding one long word
            // could not be made narrower than the word, which is not what the
            // declaration says.
            let min = match stated_min_main {
                Some(stated) => stated,
                // §4.5 again: the content-based minimum is for an item *"that
                // is not a scroll container"*; *"for scroll containers the
                // automatic minimum size is zero, as usual"*. So a `pre {
                // overflow: auto }` in a row shrinks below its longest line
                // and clips it, which is what the declaration is for.
                None if consumed.is_scroll_container() => 0.0,
                None => match specified_main {
                    Some(specified) => min_main.min(specified),
                    None => min_main,
                },
            };
            // §9.2 step 4: the hypothetical main size is the base size clamped
            // by the used minimum **and maximum**, which is what makes `flex: 1`
            // on three items of different content lengths still wrap where they
            // must — and what stops a `max-width` item claiming a line's worth
            // of space at §9.3 step 5 and then shrinking away from it.
            let hypothetical = crate::style::clamp_size(base, Some(min), stated_max_main);

            items.push(FlexItem {
                sizes: flex::Item {
                    grow: consumed.flex_grow,
                    shrink: consumed.flex_shrink,
                    base,
                    hypothetical,
                    min,
                    max: stated_max_main.unwrap_or(f64::INFINITY),
                    extra: margin_main + inset_main,
                },
                order: consumed.order,
                align: flex::self_alignment(consumed.align_self, style.align_items),
                cross_auto: matches!(cross_property, Size::Auto),
                cross_extra: margin_cross + inset_cross,
                cross_margins: margin_cross,
                cross_lead: margin(cross_lead),
                main_inset: inset_main,
                main_margins: margin_main,
                main_lead: margin(main_lead),
                main_auto,
                cross_autos,
            });
            cross_inner.push(item_cross);
            // §9.9.3: its content, or the width it states where that is more.
            let content = match widest {
                Some(true) => max_main,
                _ => min_main,
            };
            let content = content.max(specified_main.unwrap_or(0.0));
            counted.push(match (row, items.last()) {
                (true, Some(item)) => item.sizes.contribution(content),
                _ => item_cross + margin_cross + inset_cross,
            });
        }

        // ---- steps 3, 4 and 5: order, lines, flexible lengths ---------------
        let orders: Vec<i32> = items.iter().map(|item| item.order).collect();
        let placement = flex::ordered(&orders);
        let sizes: Vec<flex::Item> = placement.iter().map(|at| items[*at].sizes).collect();
        // An indefinite main size has no free space in it: §9.7 against a
        // container sized to its own content distributes nothing, which is what
        // using the sum of the hypothetical sizes as the measure produces, with the
        // gaps between them, which are no room to give way to. Its `min-height`
        // makes some, and its `max-height` leaves less: what does not give way to
        // that goes on past the container, as it does past a height that is stated.
        let own_main = sizes
            .iter()
            .map(flex::Item::outer_hypothetical)
            .sum::<f64>()
            + gaps_between(sizes.len(), main_gap);
        let available_main =
            container_main_definite.unwrap_or_else(|| clamp_size(own_main, least, most));
        let ranges = flex::lines(&sizes, available_main, wrap, main_gap);
        let mut used_main = vec![0.0f64; sizes.len()];
        for &(from, to) in &ranges {
            // §9.7 distributes what is left **after** the gaps: they are not
            // free space, and an item that grew into one would close it.
            let room = available_main - gaps_between(to - from, main_gap);
            for (offset, size) in flex::resolve(&sizes[from..to], room)
                .into_iter()
                .enumerate()
            {
                used_main[from + offset] = size;
            }
        }
        // How long each line comes to.
        let used: Vec<f64> = ranges
            .iter()
            .map(|&(from, to)| {
                (from..to)
                    .map(|position| used_main[position] + sizes[position].extra)
                    .sum::<f64>()
                    + gaps_between(to - from, main_gap)
            })
            .collect();
        // Position in `placement` for each item, so the two loops below can
        // walk the same items in their two different orders.
        let mut slot = vec![0usize; items.len()];
        for (position, at) in placement.iter().enumerate() {
            slot[*at] = position;
        }

        // ---- step 6: laid out in document order -----------------------------
        let mut laid: Vec<Option<Sublayout>> = (0..items.len()).map(|_| None).collect();
        let mut outer_cross = vec![0.0f64; items.len()];
        let mut baseline = vec![0.0f64; items.len()];
        // Where each item's document-order stamps began, so step 11's second
        // layout of a stretched item numbers its text where the first did.
        let mut stamp_from = vec![0usize; items.len()];
        for at in 0..items.len() {
            self.flex_apart(
                &mut apart,
                at,
                style,
                content_x,
                (depth + 1, avoid),
                &mut met,
            )?;
            let main = used_main[slot[at]];
            let item = &items[at];
            let pass = if row {
                FlexPass::Used {
                    width: Some(main + item.main_inset),
                    height: None,
                }
            } else {
                FlexPass::Used {
                    width: Some(cross_inner[at] + item.cross_extra - item.cross_margins),
                    height: Some(main),
                }
            };
            self.flex_pass = Some(pass);
            stamp_from[at] = self.sequence;
            let sub = self.sublayout(boxes[at].node(), content_width, depth + 1, avoid)?;
            outer_cross[at] = if row {
                sub.height
            } else {
                cross_inner[at] + item.cross_extra
            };
            baseline[at] = first_baseline(&sub).unwrap_or(outer_cross[at]);
            laid[at] = Some(sub);
        }
        let after = items.len();
        self.flex_apart(
            &mut apart,
            after,
            style,
            content_x,
            (depth + 1, avoid),
            &mut met,
        )?;

        // ---- step 7: the lines' cross sizes, and §9.4 step 11's stretch -----
        let single = ranges.len() == 1;
        let mut line_cross: Vec<f64> = Vec::with_capacity(ranges.len());
        let mut line_baseline: Vec<f64> = Vec::with_capacity(ranges.len());
        for &(from, to) in &ranges {
            let mut ascent = 0.0f64;
            let mut descent = 0.0f64;
            let mut plain = 0.0f64;
            for &at in &placement[from..to] {
                if items[at].align == AlignItems::Baseline {
                    ascent = ascent.max(baseline[at]);
                    descent = descent.max(outer_cross[at] - baseline[at]);
                } else {
                    plain = plain.max(outer_cross[at]);
                }
            }
            let content = plain.max(ascent + descent);
            // §9.4 step 8's own exception: a **single-line** container with a
            // definite cross size gives its line that size, whatever the items
            // came to. A build without it makes `align-items: center` in a
            // `height: 300px` container centre nothing, because the line is
            // exactly as tall as its tallest item. One with a `min-height` alone
            // gives it no less than that, and one with a `max-height` no more.
            let cross = match (single, container_cross_definite) {
                (true, Some(definite)) => definite,
                (true, None) => clamp_size(content, least, most),
                _ => content,
            };
            line_cross.push(cross);
            line_baseline.push(ascent);
        }

        // §8.4: the lines in the cross axis. `free` is zero unless the
        // container's cross size is definite or its `min-height` more than they
        // come to, which is §8.4's *"has no effect on a single-line flex
        // container"* arriving as arithmetic rather than as a special case.
        let lines_total: f64 =
            line_cross.iter().sum::<f64>() + gaps_between(ranges.len(), cross_gap);
        if let Some(measured) = &mut self.measured {
            // §9.9.1 and §9.9.2: the items beside one another count together, and those
            // that a line each may hold count for the widest of them.
            let sum = counted.iter().sum::<f64>() + gaps_between(counted.len(), main_gap);
            let most = counted.iter().copied().fold(0.0, f64::max);
            measured.reach(
                content_x
                    + match (row, measured.widest) {
                        (true, true) => sum,
                        (true, false) if !wrap.wraps() => sum,
                        (false, true) if ranges.len() > 1 => lines_total,
                        _ => most,
                    },
            );
        }
        let container_cross =
            container_cross_definite.unwrap_or_else(|| clamp_size(lines_total, least, most));
        let (lead, gap, extra) = flex::align_content(
            style.align_content,
            container_cross - lines_total,
            ranges.len(),
        );
        for cross in &mut line_cross {
            *cross += extra;
        }

        // §9.4 step 11: an item whose cross size property is `auto` and whose
        // resolved alignment is `stretch` takes its line's cross size. It is a
        // **size** change and therefore a second layout, which is why it is
        // here and not folded into the positions below.
        for (line, &(from, to)) in ranges.iter().enumerate() {
            for (position, &at) in placement.iter().enumerate().take(to).skip(from) {
                let item = &items[at];
                if item.align != AlignItems::Stretch
                    || !item.cross_auto
                    || item.cross_autos != [false, false]
                {
                    continue;
                }
                // Of a line that a stated height has be lower than the item it is
                // less, and what the item holds goes on past it.
                let wanted = line_cross[line];
                if (wanted - outer_cross[at]).abs() <= EPSILON {
                    continue;
                }
                let inner = (wanted - item.cross_extra).max(0.0);
                let pass = if row {
                    FlexPass::Used {
                        width: Some(used_main[position] + item.main_inset),
                        height: Some(inner),
                    }
                } else {
                    FlexPass::Used {
                        width: Some(inner + item.cross_extra - item.cross_margins),
                        height: Some(used_main[position]),
                    }
                };
                self.flex_pass = Some(pass);
                // The second layout reuses the stamps the first began at:
                // numbered afresh, the item's text was read after every item
                // laid out before it was stretched (`a` beside a taller
                // `bbbb cccc dddd` read `bbbb cccc dddd a`).
                let resume = self.sequence;
                self.sequence = stamp_from[at];
                let sub = self.sublayout(boxes[at].node(), content_width, depth + 1, avoid)?;
                self.sequence = self.sequence.max(resume);
                baseline[at] = first_baseline(&sub).unwrap_or(wanted);
                // Held to its own `min-height` and `max-height`, it is as high as they
                // have it.
                outer_cross[at] = match row && (sub.height - wanted).abs() > EPSILON {
                    true => sub.height,
                    false => wanted,
                };
                laid[at] = Some(sub);
            }
        }

        // ---- step 8: positions ---------------------------------------------
        let mut main_at = vec![0.0f64; items.len()];
        let mut cross_at = vec![0.0f64; items.len()];
        let mut line_top = vec![0.0f64; ranges.len()];
        let mut logical = lead;
        for (line, &(from, to)) in ranges.iter().enumerate() {
            // §9 has no `overflow` in it: a line whose items do not fit is
            // drawn where they were put. Saying so is the difference between a
            // known gap and a figure that quietly runs off the page. One that goes
            // down the page goes on over as many as it takes.
            let used = used[line];
            if row && used > available_main + EPSILON {
                self.warn(Warning::ContentOverflowedPage);
            }
            // §8.1: the `auto` margins on a line take what is left on it in equal parts,
            // and there is nothing for `justify-content` then.
            let free = available_main - used;
            let line_items = placement[from..to].iter().map(|at| &items[*at]);
            let autos = line_items.flat_map(|item| item.main_auto);
            let share = match autos.filter(|auto| *auto).count() {
                0 => 0.0,
                count => free.max(0.0) / count as f64,
            };
            let taken = |auto: bool| if auto { share } else { 0.0 };
            let (offset, between) = match share > 0.0 {
                true => (0.0, 0.0),
                false => flex::justify(style.justify_content, free, to - from),
            };
            let mut running = offset;
            for position in from..to {
                let at = placement[position];
                let outer = used_main[position] + sizes[position].extra;
                let [lead, trail] = items[at].main_auto.map(taken);
                running += lead;
                main_at[at] =
                    flex::main_position(style.flex_direction, running, outer, available_main);
                running += outer + trail + between + main_gap;
                let left = (line_cross[line] - outer_cross[at]).max(0.0);
                let inside = match items[at].cross_autos {
                    [false, false] => flex::align(
                        items[at].align,
                        line_cross[line],
                        outer_cross[at],
                        baseline[at],
                        line_baseline[line],
                    ),
                    [true, true] => left / 2.0,
                    [true, false] => left,
                    [false, true] => 0.0,
                };
                cross_at[at] =
                    flex::cross_position(wrap, inside, outer_cross[at], line_cross[line]);
            }
            line_top[line] = flex::cross_position(wrap, logical, line_cross[line], container_cross);
            logical += line_cross[line] + gap + cross_gap;
        }
        self.stand_as_items(&met, style, available_main, container_cross);

        if row {
            self.emit_flex_rows(
                &items,
                &ranges,
                &placement,
                &mut laid,
                &line_cross,
                &line_top,
                &main_at,
                &cross_at,
                &outer_cross,
                content_x,
                avoid,
            );
        } else {
            self.emit_flex_column(
                &items, &placement, &mut laid, &main_at, &cross_at, &used_main, &sizes, content_x,
            );
        }
        Ok(())
    }

    /// Whether a table has a caption that is laid out over it. A flow that is measured
    /// has none: it is as wide as it has the table be ([`Builder::table`]).
    fn is_captioned(&self, table: &BoxNode) -> bool {
        self.measured.is_none() && table::has_captions(table)
    }

    /// §17.4: a table with captions is a block box round them and round the table's own
    /// box, *"rendered as normal block boxes inside the table wrapper box"* one under the
    /// other. The outer one is the record `block`, which the table's margins, its
    /// `position` and its insets are of, and it is a formatting context. The other has all
    /// else that the table states, and `edges`; between them its content is, from `x` on
    /// and `width` wide.
    ///
    /// Lays out the captions, opens the table's own box, whose `first` row meets what is
    /// under them, and returns its record: `block` for a table that has no caption.
    #[allow(clippy::too_many_arguments)]
    fn captioned(
        &mut self,
        tree: &TableBox<'_>,
        first: Option<(usize, usize)>,
        block: usize,
        (x, width): (f64, f64),
        edges: Sides<f64>,
        depth: usize,
        avoid: bool,
    ) -> Result<usize, Refusal> {
        if self.measured.is_some() || tree.captions.is_empty() {
            return Ok(block);
        }
        let round = &mut self.flow.blocks[block];
        let mut table = round.clone();
        // It is what the table turns about, where it is transformed (`css-transforms-1`
        // §3), and draws nothing.
        round.painted &= round.paint.as_ref().is_some_and(|paint| paint.transformed);
        round.paint = None;
        round.background = Color::TRANSPARENT;
        round.border_width = Sides::all(0.0);

        self.open_edge(0.0);
        let (x, width) = (x - edges.left, width + edges.left + edges.right);
        for caption in &tree.captions {
            // A caption is a formatting context as well (§9.4.1).
            self.outermost = true;
            self.block(caption, width, x, depth + 1, avoid, 0)?;
        }

        table.order = Some(self.order());
        let own = self.flow.blocks.len();
        self.flow.blocks.push(table);
        self.open.push(own);
        // The break values over the first row meet the last caption's
        // ([`table::breaks_outside`]).
        if let Some(first) = first {
            let over = tree.breaks_over(first);
            let over = over.map(|value| (Meets::Begins, value));
            self.pending.breaks.extend(over);
        }
        if edges.top > 0.0 {
            self.open_edge(edges.top);
        }
        Ok(own)
    }

    /// One trial layout's height, with the item's own box stripped — §9.2's
    /// content size along a **block** axis, which [`Builder::measure_content`]
    /// cannot give because it answers about widths.
    fn trial_height(
        &mut self,
        node: &BoxNode,
        measure: f64,
        depth: usize,
        avoid: bool,
    ) -> Result<f64, Refusal> {
        // A trial's warnings are not the book's, for `measure_content`'s
        // reason: a paragraph set at a measure of nothing reports a line that
        // overflowed on every word.
        let warnings = std::mem::take(&mut self.warnings);
        let outer = std::mem::replace(&mut self.trial, true);
        self.flex_pass = Some(FlexPass::Measure);
        let trial = self.sublayout(node, measure, depth, avoid);
        self.trial = outer;
        self.warnings = warnings;
        Ok(trial?.height)
    }

    /// A row container's lines, emitted one flow item each.
    ///
    /// **In physical top-to-bottom order and not in line order**, because
    /// `flex-wrap: wrap-reverse` stacks the lines the other way and the page
    /// cutter walks a column whose `y` never goes backwards.
    #[allow(clippy::too_many_arguments)]
    fn emit_flex_rows(
        &mut self,
        items: &[FlexItem],
        ranges: &[(usize, usize)],
        placement: &[usize],
        laid: &mut [Option<Sublayout>],
        line_cross: &[f64],
        line_top: &[f64],
        main_at: &[f64],
        cross_at: &[f64],
        outer_cross: &[f64],
        content_x: f64,
        avoid: bool,
    ) {
        let mut order: Vec<usize> = (0..ranges.len()).collect();
        crate::sort::by(&mut order, |a, b| line_top[*a].total_cmp(&line_top[*b]));
        self.commit_margin();
        let mut separator = self.break_before_first(avoid);
        let mut y = 0.0f64;
        for line in order {
            let (from, to) = ranges[line];
            // The space above this line is a `Margin` item and not an `Edge`,
            // so §13.3.3's case (1) applies to it: a container of several lines
            // may be broken between two of them, which is what `css-break-3` §5
            // says of a row flex container and is where a real page break in
            // one goes.
            let above = (line_top[line] - y).max(0.0);
            self.emit(above, ItemKind::Margin(separator.clone()), true);
            separator.allowed_by_a = true;
            y = line_top[line] + line_cross[line];
            let mut band = Abreast {
                items: Vec::new(),
                blocks: Vec::new(),
            };
            // An item may be higher than the line where that is as high as the container
            // says, and a set of columns higher than it is told to be. Then the container's
            // content is that high, and goes on past it.
            let mut height = line_cross[line];
            for &at in &placement[from..to] {
                let bottom = cross_at[at] + outer_cross[at].max(height_of(&laid[at]));
                if bottom > height + EPSILON {
                    height = bottom;
                }
                self.adopt_from(&mut laid[at], (content_x + main_at[at], cross_at[at]));
                place_flex_item(
                    &mut band,
                    laid[at].take(),
                    (content_x + main_at[at], cross_at[at]),
                    (
                        cross_at[at] + items[at].cross_lead,
                        (outer_cross[at] - items[at].cross_margins).max(0.0),
                    ),
                    line_cross[line],
                );
            }
            self.emit(height, ItemKind::FlexLine(Box::new(band)), true);
        }
    }

    /// A column container's whole content, as one flow item.
    ///
    /// One and not one per line: a column container's lines sit **beside** each
    /// other, so there is no position between two of them the page cutter could
    /// order — which is [`Abreast`]'s own reason, met from the other direction.
    #[allow(clippy::too_many_arguments)]
    fn emit_flex_column(
        &mut self,
        items: &[FlexItem],
        placement: &[usize],
        laid: &mut [Option<Sublayout>],
        main_at: &[f64],
        cross_at: &[f64],
        used_main: &[f64],
        sizes: &[flex::Item],
        content_x: f64,
    ) {
        let mut band = Abreast {
            items: Vec::new(),
            blocks: Vec::new(),
        };
        self.commit_margin();
        let outer = |position: usize| used_main[position] + sizes[position].extra;
        let ends = placement.iter().enumerate();
        let ends = ends.map(|(position, &at)| {
            let outer = outer(position).max(height_of(&laid[at]));
            main_at[at] + outer
        });
        let height = ends.fold(0.0, f64::max);
        for (position, &at) in placement.iter().enumerate() {
            let outer_main = outer(position);
            self.adopt_from(&mut laid[at], (content_x + cross_at[at], main_at[at]));
            place_flex_item(
                &mut band,
                laid[at].take(),
                (content_x + cross_at[at], main_at[at]),
                (
                    main_at[at] + items[at].main_lead,
                    (outer_main - items[at].main_margins).max(0.0),
                ),
                height,
            );
        }
        self.emit(height, ItemKind::FlexLine(Box::new(band)), true);
    }

    /// One band of rows, as one flow item's worth of content.
    fn band(
        &mut self,
        table: &Ruled<'_>,
        set: &mut SetRows,
        from: usize,
        to: usize,
    ) -> Result<Abreast, Refusal> {
        let Ruled {
            tree,
            grid,
            lefts,
            vspacing,
            ..
        } = *table;
        let mut items: Vec<Item> = Vec::new();
        let mut blocks: Vec<BlockRecord> = Vec::new();
        let band_top = set.tops[from];
        let slots = grid.slots_of(from..to);

        // CSS 2.2 §17.5.1's second and third layers, under everything else in
        // the band: a column group's and a column's background *"covers
        // exactly the full area of all cells that originate in"* it, so each
        // is painted once per such cell, over that cell's box.
        //
        // **Only where nothing above it hides it.** A cell, its row or its
        // row group with an opaque background covers the cell's whole area,
        // and painting the column under it would leave the column's colour in
        // the anti-aliased seam where the two rectangles' edges meet — a
        // hairline round every cell that the same table without the column
        // does not have. Where the layers above are transparent the column
        // shows, as §17.5.1 says.
        for slot in &grid.slots[slots.clone()] {
            let column = tree.columns.get(slot.left);
            let layers = [
                column.and_then(|column| column.group),
                column.and_then(|column| column.node),
            ];
            if !layers.into_iter().any(table::has_ground) {
                continue;
            }
            let group = &tree.groups[slot.group];
            let above = [
                Some(table.cell(slot)),
                group.rows[slot.row].node,
                group.node,
            ];
            if above.into_iter().any(is_opaque) {
                continue;
            }
            let numbers = table.grounds.columns.get(slot.left);
            let area = table.area(set, slot);
            for (node, number) in layers.into_iter().zip(numbers.copied().unwrap_or_default()) {
                if let Some(node) = node.filter(|node| table::has_ground(Some(node))) {
                    self.budget.spend_box()?;
                    let of = number.map_or(Ground::None, Ground::In);
                    paint_ground(node, of, (area, band_top), (&mut items, &mut blocks));
                }
            }
        }

        // The row boxes next, so a cell's background covers a row's rather
        // than the other way round -- CSS 2.2 §17.5.1's layer order, and the
        // reason these records come before the cells' in this vector.
        for row in from..to {
            self.row_box(table, set, (row, band_top), &mut items, &mut blocks)?;
        }

        for at in slots {
            let slot = &grid.slots[at];
            let Some(sub) = set.laid[at].take() else {
                continue;
            };
            let cell_x = lefts[slot.left];
            let cell_top = set.tops[slot.top] - band_top;
            let cell_width = table.width_of(slot);
            let cell_height = set.height(slot.top, slot.top + slot.rows, vspacing);
            let lead = set.lead[at];
            let Sublayout {
                items: mut inner,
                blocks: mut records,
                floats,
                placings,
                height: _,
            } = sub;
            // §17.5.3: the content moves inside the cell and the cell's
            // own box does not. The spacer below is the box, which is why
            // it is pushed at `cell_top` and this at `cell_top + lead`.
            translate(&mut inner, &mut records, cell_x, cell_top + lead);
            if let (Some(record), false) = (records.first_mut(), placings.is_empty()) {
                // The band begins where the flow has come to.
                let from = self.placings.len();
                let top = self.y + cell_top;
                self.adopt(placings, cell_x, top + lead);
                self.settle_cell(
                    from,
                    &record.border_width,
                    (cell_x, top),
                    (cell_width, cell_height),
                );
            }
            // §17.5.3: a cell's box is its row's height, whatever its
            // content came to. The spacer is what says so; without it a
            // one-line cell in a five-line row is painted one line tall,
            // which is a table with ragged backgrounds.
            let spacer = items.len();
            items.push(Item {
                y: cell_top,
                height: cell_height,
                kind: ItemKind::Edge,
            });
            let base = items.len();
            let tail = inner.len() + items_of(&floats);
            for (index, mut record) in records.into_iter().enumerate() {
                if index == 0 {
                    record.x = cell_x;
                    record.width = cell_width;
                    record.first = Some(spacer);
                    record.last = spacer + 1;
                    record.tail = tail;
                } else if let Some(first) = record.first {
                    record.first = Some(first + base);
                    record.last += base;
                }
                blocks.push(record);
            }
            items.append(&mut inner);
            // A float inside a cell stays inside the band: its own
            // formatting context is the cell's, so it cannot reach past the
            // row it is in.
            let corner = (cell_x, cell_top + lead);
            beyond::fold(floats, (&mut items, &mut blocks), corner, f64::INFINITY);
        }
        Ok(Abreast { items, blocks })
    }

    /// How the table's grounds are painted, and the boxes of the columns of its grid and of
    /// their groups that have an image to be seen under the cells. `lefts` and `widths` are
    /// the columns', and `is_spaced` says whether there is space between the cells.
    #[inline(never)]
    fn grounds(
        &mut self,
        tree: &TableBox<'_>,
        (lefts, widths): (&[f64], &[f64]),
        is_spaced: bool,
        apart: Vec<bool>,
    ) -> (Grounds, Vec<BlockRecord>) {
        let is_under = tree.columns.iter().any(table::ColumnBox::has_ground);
        let split = |group: &table::RowGroup<'_>| {
            table::has_ground(group.node) && (is_spaced || is_under && !is_opaque(group.node))
        };
        let mut grounds = Grounds {
            split: tree.groups.iter().map(split).collect(),
            apart,
            ..Grounds::default()
        };
        let mut boxes: Vec<BlockRecord> = Vec::new();
        if !is_under && !grounds.split.contains(&true) {
            return (grounds, boxes);
        }
        // They are not of the reading order, whose numbers are the same in each part of a
        // table, and a part has not all of its row groups.
        let count = &mut self.grounds;
        let mut next = || {
            *count += 1;
            *count
        };
        let mut numbered = |node: &BoxNode, x: f64, width: f64| {
            let number = next();
            let mut record = layer(node, x, width);
            (record.painted, record.paint) = (false, None);
            record.ground = Ground::Is(number);
            boxes.push(record);
            number
        };
        let mut group: Option<&BoxNode> = None;
        for (at, column) in tree.columns.iter().enumerate().take(lefts.len()) {
            let same = match (group, column.group) {
                (Some(before), Some(this)) => std::ptr::eq(before, this),
                _ => false,
            };
            group = column.group;
            let of_group = match (group.filter(|node| has_image(node)), same) {
                (Some(_), true) => grounds.columns.last().and_then(|last| last[0]),
                (Some(node), false) => {
                    // As wide as the columns after it that are in it too.
                    let rest = tree.columns.iter().take(lefts.len()).skip(at + 1);
                    let is_in = |column: &&table::ColumnBox<'_>| {
                        column.group.is_some_and(|other| std::ptr::eq(other, node))
                    };
                    let last = at + rest.take_while(is_in).count();
                    let right = lefts[last] + widths[last];
                    Some(numbered(node, lefts[at], right - lefts[at]))
                }
                (None, _) => None,
            };
            let own = column.node.filter(|node| has_image(node));
            let own = own.map(|node| numbered(node, lefts[at], widths[at]));
            grounds.columns.push([of_group, own]);
        }
        let groups = tree.groups.iter().zip(&grounds.split);
        let groups = groups.map(|(group, is_split)| {
            let node = group.node.filter(|node| *is_split && has_image(node));
            node.map(|_| next())
        });
        grounds.groups = groups.collect();
        (grounds, boxes)
    }

    /// The box of one row of the grid, in a band whose first row begins at the second place,
    /// with what is seen under the cells that begin in the row: its own ground, and over the
    /// columns' that of its row group, where that is not painted with the group's box.
    ///
    /// *"The background covers exactly the full area of all cells that originate in the row,
    /// even if they span outside the row"* (§17.5.1), and in the space between cells that are
    /// apart *"the row, column, row group, and column group backgrounds are invisible, allowing
    /// the table background to show through"* (§17.6.1). So where there is such space, or a
    /// cell is in more rows than one, it is painted in each cell by itself, but in none that
    /// hides it, for it would be seen at the edges of that. Elsewhere the cells are the row,
    /// which is painted in one piece.
    fn row_box(
        &mut self,
        table: &Ruled<'_>,
        set: &SetRows,
        (row, band_top): (usize, f64),
        items: &mut Vec<Item>,
        blocks: &mut Vec<BlockRecord>,
    ) -> Result<(), Refusal> {
        let (group, at) = table.rows_of[row];
        let round = &table.tree.groups[group];
        let node = round.rows[at].node;
        let of_group = round
            .node
            .filter(|_| table.grounds.split.get(group) == Some(&true));
        let own = node.filter(|node| table::has_ground(Some(node)));
        let is_apart = table.grounds.apart.get(row) == Some(&true);
        let whole = Area {
            x: table.left + table.hspacing,
            width: (table.width - 2.0 * table.hspacing).max(0.0),
            top: set.tops[row],
            height: set.heights[row],
        };
        let mut cells = vec![whole];
        if is_apart && (of_group.is_some() || own.is_some()) {
            let begins = &table.grid.slots[table.grid.slots_of(row..row + 1)];
            let seen = begins
                .iter()
                .filter(|slot| !is_opaque(Some(table.cell(slot))));
            cells = seen.map(|slot| table.area(set, slot)).collect();
            self.budget.spend_layout(begins.len())?;
        }
        if let Some(node) = of_group.filter(|_| !(is_apart && is_opaque(own))) {
            let number = table.grounds.groups.get(group).copied().flatten();
            let of = number.map_or(Ground::None, Ground::In);
            for area in &cells {
                paint_ground(node, of, (*area, band_top), (&mut *items, &mut *blocks));
            }
        }
        let Some(node) = node else {
            return Ok(());
        };
        self.budget.spend_box()?;
        let mut record = layer(node, whole.x, whole.width);
        let split = own.filter(|_| is_apart);
        if split.is_some() {
            record.give_ground_up();
            if has_image(node) {
                self.grounds += 1;
                record.ground = Ground::Is(self.grounds);
            }
        }
        let number = record.ground;
        if record.painted || self.framed || number != Ground::None {
            record.order = Some(self.order());
            // A spacer with the row's exact geometry, so the record's fragment
            // is the row's border box and not the extent of whatever text
            // happened to be in it. A row holding one short cell and one tall
            // one would otherwise be painted the height of the tall one in one
            // build and the short one in another, and both look like a row.
            record.over_spacer(items, (whole.top - band_top, whole.height));
            blocks.push(record);
        }
        if let Some(node) = split {
            let of = match number {
                Ground::Is(number) => Ground::Beside(number),
                _ => Ground::None,
            };
            for area in cells {
                paint_ground(node, of, (area, band_top), (&mut *items, &mut *blocks));
            }
        }
        Ok(())
    }

    /// A block record for a box this module lays out itself — a row or a row
    /// group, neither of which goes through [`Builder::block`].
    fn record(&mut self, node: &BoxNode, x: f64, width: f64) -> usize {
        let mut record = layer(node, x, width);
        record.order = Some(self.order());
        let index = self.flow.blocks.len();
        self.flow.blocks.push(record);
        index
    }

    /// A marker no line took — an item with no inline content anywhere in it —
    /// is not carried into the next item's first line.
    ///
    /// **A method that is never inlined, for the sake of one assignment.** The
    /// slot holds a [`Piece`], and a [`Consumed`] inside that is hundreds of
    /// bytes: assigning to it in [`Builder::block`] put the old value's drop in
    /// `block`'s frame, and `a_tree_of_blocks_past_the_depth_cap_is_refused_by_name`
    /// overflowed its stack the first time this was written that way.
    #[inline(never)]
    fn disarm_marker(&mut self) {
        self.inside_marker = None;
    }

    /// An `inside` list marker, armed for the item's first line. A method and
    /// not lines in [`Builder::block`], for [`Builder::fill_height`]'s reason,
    /// and never inlined for [`Builder::disarm_marker`]'s.
    #[inline(never)]
    fn arm_marker(&mut self, node: &BoxNode, style: &Consumed, ordinal: usize) {
        if style.display != Display::ListItem
            || style.list_style_position != ListStylePosition::Inside
        {
            return;
        }
        let mut text = marker_of(node, style, ordinal);
        if text.is_empty() {
            return;
        }
        // `css-counter-styles-3` §6's suffix ends in a space, which an
        // `outside` marker replaces with its own gap and an `inside` one sets.
        text.push(' ');
        let order = self.order();
        self.inside_marker = Some(Piece {
            text,
            style: style.clone(),
            // The item's own, so that whatever the painter applies to the item
            // — its `opacity` — reaches its marker. Generated text stays out of
            // the structure tree and out of conservation by `generated`, not by
            // having no anchor.
            anchor: node.anchor,
            order,
            atomic: None,
            generated: true,
            embeddings: Arc::default(),
            level: Level::default(),
            enclosing: None,
            decorations: Arc::default(),
        });
    }

    /// The armed `inside` marker, at the head of an inline formatting context, with whose
    /// first line the lines of the blocks round it go as well.
    fn lead_with_marker(&mut self, pieces: &mut Vec<Piece>) {
        if let Some(mut marker) = self.inside_marker.take() {
            marker.decorations = Arc::clone(&self.decorations);
            pieces.insert(0, marker);
        }
    }

    /// The armed `inside` marker on an anonymous line of its own, where the
    /// item's first content is a block.
    fn marker_line(
        &mut self,
        style: &Consumed,
        block: usize,
        content_x: f64,
        content_width: f64,
    ) -> Result<(), Refusal> {
        let mut pieces = Vec::new();
        let round = self.decorate_lines(style)?;
        self.lead_with_marker(&mut pieces);
        self.decorations = round;
        self.lines(&pieces, &[], style, block, content_x, content_width)
    }

    /// A `list-item`'s marker, on the first line of its own box.
    #[inline(never)]
    fn marker(
        &mut self,
        node: &BoxNode,
        style: &Consumed,
        block: usize,
        (content_x, content_width): (f64, f64),
        ordinal: usize,
    ) {
        let text = marker_of(node, style, ordinal);
        if text.is_empty() {
            return;
        }
        let Some(first) = self.flow.blocks[block].first else {
            return;
        };
        let font = style.font();
        let width = self.advance_of(&text, &font);
        let held = first..self.flow.blocks[block].last;
        let held = self.flow.items.get_mut(held).unwrap_or_default();
        let Some(line) = beyond::line_in(held) else {
            return;
        };
        // The marker reads before the first word of its own item, and
        // the stamp says so: sorting a page's runs into document order
        // is a **stable** sort, so a marker sharing the first run's
        // number stays in front of it.
        let order = line.runs.first().map_or(0, |run| run.order);
        line.runs.insert(
            0,
            TextRun {
                // Outside the content box, half an em clear of it,
                // which is `list-style-position: outside`'s initial
                // value.
                // On the item's start side: the left in a
                // left-to-right item and the right in a right-to-left
                // one (`css-lists-3` §3.1's marker box stands outside
                // the principal box on its inline-start side).
                x: if style.direction == Direction::Rtl {
                    content_x + content_width + style.font_size * 0.5
                } else {
                    content_x - width - style.font_size * 0.5
                },
                y: 0.0,
                rise: 0.0,
                width,
                text,
                font_size: style.font_size,
                families: style.families.clone(),
                weight: style.font_weight,
                style: style.font_style,
                variant: style.font_variant,
                kerning: style.font_kerning,
                features: style.font_features.clone(),
                variations: style.font_variations.clone(),
                optical_sizing: style.font_optical_sizing,
                language: style.language.clone(),
                paragraph_rtl: Some(style.direction == Direction::Rtl),
                paragraph: 0,
                embeddings: Arc::default(),
                bidi_level: None,
                bidi_gap: None,
                bidi_line_rtl: false,
                hyphenated: false,
                color: style.color,
                decorations: own_decoration(style),
                painted: style.visible,
                letter_spacing: 0.0,
                word_spacing: 0.0,
                justified: None,
                generated: true,
                // The item's, for the painter; see `arm_marker`.
                anchor: node.anchor,
                order,
                math: None,
            },
        );
    }

    /// The inline formatting context: pieces in, line boxes out. The boxes in `apart`
    /// are out of the flow and stand on those, or under them.
    fn lines(
        &mut self,
        pieces: &[Piece],
        apart: &[InLine<'_>],
        container: &Consumed,
        block: usize,
        content_x: f64,
        content_width: f64,
    ) -> Result<(), Refusal> {
        if pieces.is_empty() {
            return Ok(());
        }
        // One string for the whole context, because UAX #14 is about text and
        // not about elements: a break opportunity between `<em>a</em>` and
        // `<em>b</em>` is decided by the characters either side of it, and a
        // breaker run per element would never see the pair.
        let mut content = String::new();
        let mut spans: Vec<(usize, usize, usize)> = Vec::new();
        for (index, piece) in pieces.iter().enumerate() {
            let start = content.len();
            content.push_str(&piece.text);
            spans.push((start, content.len(), index));
        }
        if content.is_empty() {
            return Ok(());
        }
        // One charge a character for deciding where the context may break:
        // UAX #14's decision at each and the typographic character unit's
        // below, each a constant step a character.
        self.budget.spend_breaks(content.chars().count())?;
        // `css-text-3` §5.5: *"CSS never allows soft wrap opportunities
        // within typographic character units"* — UAX #29's extended grapheme
        // clusters (§1.4, `grapheme`). Every opportunity below is held to
        // these boundaries: UAX #14's under every `line-break` and
        // `word-break`, which break between its LB9 units and not between
        // clusters (`anywhere` and `break-all` would part a Hangul syllable,
        // an emoji's modifier or a flag's pair), `hyphens: auto`'s points,
        // and `overflow-wrap`'s break inside a word ([`Builder::break_inside`]).
        let units = grapheme::units(&content);
        let mut opportunities = uax14::opportunities(&content, container.tailoring);
        let mut unit = 0usize;
        opportunities.retain(|opportunity| {
            while units.get(unit).is_some_and(|&at| at < opportunity.at) {
                unit += 1;
            }
            units.get(unit) == Some(&opportunity.at)
        });
        // `css-text-3` §5.3: under `hyphens: none` a soft hyphen is no place
        // to break a word, though UAX #14 makes it one (class `BA`).
        opportunities.retain(|opportunity| {
            soft_hyphen_before(&content, opportunity.at).is_none()
                || ends_in_hyphen(&content, &spans, pieces, &[], opportunity.at)
        });
        // §5.3's `auto`: the words of the pieces set in it whose language has
        // a table, each looked up once for this context, their points joining
        // the opportunities as breaks that end a line in a hyphen.
        let automatic = self.automatic_points(&content, &spans, pieces, &opportunities, &units)?;
        if !automatic.is_empty() {
            opportunities.extend(automatic.iter().map(|&at| uax14::Opportunity {
                at,
                mandatory: false,
            }));
            crate::sort::by_key(&mut opportunities, |opportunity| opportunity.at);
        }

        let indent = match container.text_indent {
            LengthPercentage::Px(px) => px,
            LengthPercentage::Percent(percent) => content_width * percent / 100.0,
        };

        let mut start = 0usize;
        let mut first_line = true;
        let mut lines_here = 0usize;
        let mut cursor = 0usize;
        let first_item = self.flow.items.len();
        // A paragraph separator ends a bidi paragraph as well as a line, so a
        // `plaintext` container's direction is asked again of the text after
        // each one. **Only a separator**: `css-writing-modes-3` §2.4 bounds a
        // bidi paragraph by a block boundary or a *"bidi type B"* forced
        // break, and three of UAX #14's seven forced breaks are not one
        // ([`separates_paragraphs`]). A U+2028 LINE SEPARATOR ends the line
        // and not the paragraph, and a paragraph started after one asked its
        // direction of everything to the next separator — so a block of
        // line separators was asked `O(n^2)` characters, and each line after
        // one could take a direction its paragraph did not have (review of
        // lane 8C).
        let mut paragraph = None;
        let mut paragraph_starts = true;
        let mut paragraph_number = 0usize;
        let begins_at =
            |one: &InLine<'_>| spans.get(one.piece).map_or(content.len(), |span| span.0);
        // Where there is something to stand after.
        let first = content.find(|c: char| !c.is_whitespace());
        let mut apart = apart.iter().peekable();
        // What a trial asks is how wide the text is, and not how it is broken.
        let is_optimal = self.breaking == LineBreaking::Optimal && self.measured.is_none();
        let mut plan = optimal::Plan::default();
        let text = Text {
            content: &content,
            spans: &spans,
            pieces,
        };
        let mut edges = self.edges((content_x, content_width));
        while start < content.len() {
            if paragraph_starts {
                paragraph = self.paragraph_direction(container, &content, &spans, pieces, start);
                self.paragraphs += 1;
                paragraph_number = self.paragraphs;
            }
            // `cursor` is where the previous line stopped looking, and it is
            // not an optimisation. Restarting the scan at zero for every line
            // makes filling a paragraph `O(lines x opportunities)`, which for a
            // page one point wide is `O(characters^2)` -- and a paragraph is
            // exactly the input a hostile book has an unlimited supply of.
            // `5adf502`'s finding, in the loop rather than in the recursion.
            while cursor < opportunities.len() && opportunities[cursor].at <= start {
                cursor += 1;
            }
            let indent_here = if first_line { indent } else { 0.0 };
            // `css-text-3` §8.1: the indent is a margin on the line box's
            // **start** edge, which is the right in a right-to-left
            // paragraph — the side `line` aligns `start` to, by the same
            // test.
            let rtl = paragraph.unwrap_or(container.direction == Direction::Rtl)
                && self.measured.is_none();
            if paragraph_starts && !edges.is_none() {
                let rest = content.get(start..).unwrap_or_default();
                let end = rest.find(separates_paragraphs).unwrap_or(rest.len());
                self.begin_edges(&mut edges, text, (start, start + end), rtl);
            }
            // §9.5's other half: the measure is what the floats beside this
            // line have left of it, and where nothing is left the line goes
            // under them. Both are decided **before** the line is filled,
            // because the width is what decides where it breaks.
            let (line_x, available) = self.beside(
                container,
                content_x,
                content_width,
                (indent_here, rtl),
                &content,
                &spans,
                pieces,
                &opportunities[cursor..],
                start,
            )?;
            let left = &opportunities[cursor..];
            let measure = (content_x, content_width);
            let room = edges.room((line_x, available), measure, (indent_here, rtl));
            let planned = match is_optimal {
                true => {
                    let context = optimal::Context {
                        text,
                        container,
                        automatic: &automatic,
                        edges: &edges,
                        rtl,
                        left: content_x,
                        width: content_width,
                    };
                    self.planned(&mut plan, &context, left, start, room)?
                }
                false => None,
            };
            let (end, hard) = match planned {
                Some(end) => end,
                None => {
                    let breaks = (left, &automatic[..], &units[..]);
                    self.fit(text, breaks, start, (room, &edges))
                }
            };
            let (trim_start, trim_end) = self.trim(&content, &spans, pieces, start, end);
            // §6: the last line of a paragraph is not justified, and a
            // preserved newline ends a paragraph exactly as the end of the
            // text does. The test is on `end` rather than on the trimmed end,
            // because a last line with a trailing space would otherwise be
            // stretched to fill the measure and nothing about it would look
            // wrong until somebody counted.
            let justify =
                container.text_align == TextAlign::Justify && !hard && end < content.len();
            // §5.3: a line that breaks at a soft hyphen or at an automatic
            // point ends in a hyphen. The end of the text is not a break at
            // one, and nor is a break inside a word (`overflow-wrap`) that
            // lands after a soft hyphen `hyphens: none` holds: under `none` it
            // is never a hyphen.
            let hyphenated = !hard
                && end < content.len()
                && ends_in_hyphen(&content, &spans, pieces, &automatic, end);
            let out = self.past_edges(&edges, text, (start, end), hyphenated, room);
            let (set_x, set_width) = widened((line_x, available), out, rtl);
            let beyond = self.line(
                &content,
                &spans,
                pieces,
                container,
                block,
                set_x,
                set_width,
                (trim_start, trim_end),
                (justify, (paragraph, paragraph_number), hyphenated),
                lines_here,
            );
            self.budget.spend_layout(beyond)?;
            if apart.peek().is_some() {
                let on = self.on_line((content_x, line_x, available), rtl);
                // The end of the text is no break, though a line would begin after one there.
                let last = content
                    .get(..end)
                    .and_then(|before| before.chars().next_back());
                let hard = hard || last.is_some_and(breaks_lines);
                while let Some(one) = apart.next_if(|one| {
                    let at = begins_at(one);
                    at < end || at == end && !hard
                }) {
                    let is_after = first.is_some_and(|first| begins_at(one) > first);
                    self.stand_on(one, &on, is_after)?;
                }
            }
            lines_here += 1;
            first_line = false;
            paragraph_starts = hard
                && content
                    .get(..end)
                    .and_then(|before| before.chars().next_back())
                    .is_some_and(separates_paragraphs);
            start = end;
        }
        // What is after a break that nothing is under would begin a line there.
        for one in apart {
            let on = Standing::under(content_x, self.y);
            self.stand_on(one, &on, true)?;
        }
        // `lines_in_block` cannot be known when a line is made, so it is
        // patched here. Rule C is about *"the number of line boxes between the
        // break and the end of the box"*, which is a fact about the finished
        // block and not about the line.
        for index in first_item..self.flow.items.len() {
            if let ItemKind::Line(line) = &mut self.flow.items[index].kind {
                line.lines_in_block = lines_here;
            }
        }
        Ok(())
    }

    /// The base direction of the paragraph that starts at `from`: the block
    /// container's `direction`, or, under `unicode-bidi: plaintext`, what P2
    /// and P3 find in the paragraph's own text (`css-writing-modes-3` §2.2).
    ///
    /// The text is asked a box at a time, and what an inline box isolates is
    /// skipped rather than asked: P2 does not look inside an isolate. A
    /// separator inside one — any of the seven ([`separates_paragraphs`]) —
    /// still ends the paragraph, since P1 splits the text before any isolate
    /// is opened. The separator is what keeps the scan to this paragraph
    /// rather than the rest of the container, so a container of a thousand
    /// preserved newlines is not scanned a thousand times over; and since
    /// [`Builder::lines`] starts a paragraph only after a separator, a
    /// thousand line separators are one paragraph, scanned once (review of
    /// lane 8C). `None` is a provider with no UAX #9
    /// ([`Metrics::first_strong`]).
    fn paragraph_direction(
        &self,
        container: &Consumed,
        content: &str,
        spans: &[(usize, usize, usize)],
        pieces: &[Piece],
        from: usize,
    ) -> Option<bool> {
        if container.unicode_bidi != UnicodeBidi::Plaintext {
            return Some(container.direction == Direction::Rtl);
        }
        let first = spans.partition_point(|&(_, end, _)| end <= from);
        for &(start, end, index) in spans.get(first..).unwrap_or_default() {
            let Some(slice) = content.get(start.max(from)..end) else {
                continue;
            };
            let isolated = pieces.get(index).is_some_and(|piece| {
                piece
                    .embeddings
                    .iter()
                    .any(|e| e.kind != EmbeddingKind::Embed)
            });
            if isolated {
                if slice.contains(separates_paragraphs) {
                    return Some(false);
                }
                continue;
            }
            match self.metrics.first_strong(slice)? {
                FirstStrong::Left | FirstStrong::Separator => return Some(false),
                FirstStrong::Right => return Some(true),
                FirstStrong::Neither => {}
            }
        }
        Some(false)
    }

    /// Where the next line box starts and how wide it is, given the floats.
    ///
    /// CSS 2.2 §9.5: *"line boxes are shortened to make room for the float"* —
    /// and §9.5's other sentence, the one an implementation leaves out:
    /// *"if a shortened line box is too small to contain any content, then it
    /// is shifted downward until either it fits or there are no more floats
    /// present."* A build with only the first sentence sets one word per line
    /// down the side of a wide figure and never recovers.
    ///
    /// **The height it asks the band about is the strut's**, not the line's.
    /// The line's own height is not known until it has been filled and it
    /// cannot be filled until its width is known, so something has to be
    /// assumed; the container's own `line-height` is the assumption every
    /// line in a book of uniform text meets exactly, and the case it gets
    /// wrong — one oversized inline in the last line beside a float — is worth
    /// less than the circularity it avoids.
    ///
    /// `indent` is the line's `text-indent` and whether the line reads right
    /// to left, which decides the side it is taken from (`css-text-3` §8.1:
    /// the line box's start edge).
    #[allow(clippy::too_many_arguments)]
    fn beside(
        &mut self,
        container: &Consumed,
        content_x: f64,
        content_width: f64,
        (indent, rtl): (f64, bool),
        content: &str,
        spans: &[(usize, usize, usize)],
        pieces: &[Piece],
        opportunities: &[uax14::Opportunity],
        start: usize,
    ) -> Result<(f64, f64), Refusal> {
        let full = (content_width - indent).max(0.0);
        // The indent's place is the start edge: a right-to-left line keeps
        // its left edge and gives the indent up from its right.
        let shift = if rtl { 0.0 } else { indent };
        if self.floats.is_empty() {
            return Ok((content_x + shift, full));
        }
        let left = content_x;
        let right = content_x + content_width;
        let height = container.line_height.max(0.0);
        // What has to fit for the line to be worth setting here: the first
        // unbreakable run of it. A word longer than the whole measure would
        // never fit anywhere, so it is not a reason to go looking below a
        // float — that line overflows wherever it is put.
        let first = opportunities.first().map_or(content.len(), |o| o.at);
        let word = self.measure(content, spans, pieces, start, first, start)
            - self.trailing(content, spans, pieces, start, first);
        let (band_left, band_right) = self.band_with_room(height, left, right, |band| {
            word > full + EPSILON || band.1 - band.0 - indent >= word - EPSILON
        })?;
        Ok((
            band_left + shift,
            (band_right - band_left - indent).max(0.0),
        ))
    }

    /// The measure between `left` and `right` that the floats leave a line
    /// `height` tall: at the cursor, or below as many floats as it takes for
    /// what is left to have `room`, the flow moved down to there.
    fn band_with_room(
        &mut self,
        height: f64,
        left: f64,
        right: f64,
        room: impl Fn((f64, f64)) -> bool,
    ) -> Result<(f64, f64), Refusal> {
        if self.floats.is_empty() {
            return Ok((left, right));
        }
        let top = self.cursor();
        let mut chosen = top;
        let found = loop {
            // Two scans for the band and one for the step below it, each over
            // every float in this context.
            //
            // **One charge and one band.** This loop used to leave its band
            // behind and a second call recomputed it afterwards, at the same
            // height, over the same list, for the same answer — and the charge
            // for that second scan was one no book could ever reach, because
            // this one fires first. The injection campaign is what said so.
            self.budget.spend_layout(3 * self.floats.len())?;
            let band = self.floats.band(chosen, chosen + height, left, right);
            if room(band) {
                break band;
            }
            match self.floats.next_bottom(chosen) {
                Some(next) => chosen = next,
                None => break band,
            }
        };
        if chosen > top {
            // The line goes below the float, and the space it left is part of
            // this block: a background painted behind a paragraph is painted
            // behind the gap beside the figure too.
            self.commit_margin();
            self.emit(chosen - top, ItemKind::Edge, true);
        }
        Ok(found)
    }

    /// `hyphens: auto`'s points over one context's text (`css-text-3` §5.3,
    /// `docs/design/hyphenation.md`), in order.
    ///
    /// A piece is asked about where it is set in `auto`, holds text that
    /// wraps, and has a content language a table is found for; its table is
    /// found once for the context. Each word ([`words`]) is looked up once,
    /// its letters charged to the break budget beside the characters UAX #14
    /// was charged for. A point is kept where the character before it is in a
    /// piece of the word's own table — a word that runs on into a piece in
    /// another setting breaks only in the first — where UAX #14 has no
    /// opportunity of its own, which stays a break that draws no hyphen, and
    /// where a typographic character unit of the context's ends (`units`,
    /// `css-text-3` §5.5), as each point the table gives does within its word.
    fn automatic_points(
        &mut self,
        content: &str,
        spans: &[(usize, usize, usize)],
        pieces: &[Piece],
        opportunities: &[uax14::Opportunity],
        units: &[usize],
    ) -> Result<Vec<usize>, Refusal> {
        if !pieces
            .iter()
            .any(|piece| piece.style.hyphens == Hyphens::Auto)
        {
            return Ok(Vec::new());
        }
        let tables: Vec<Option<&'static Dictionary>> = pieces
            .iter()
            .map(|piece| {
                let asked = piece.style.hyphens == Hyphens::Auto
                    && piece.atomic.is_none()
                    && text::wraps(piece.style.white_space);
                if !asked {
                    return None;
                }
                piece
                    .style
                    .language
                    .as_ref()
                    .and_then(|language| hyphenate::dictionary(language.as_str()))
            })
            .collect();
        if tables.iter().all(Option::is_none) {
            return Ok(Vec::new());
        }
        let words = words(content, spans, &tables);
        let letters: usize = words
            .iter()
            .map(|&(start, end, _)| {
                content
                    .get(start..end)
                    .map_or(0, |word| word.chars().count())
            })
            .sum();
        self.budget.spend_breaks(letters)?;
        let mut points = Vec::new();
        let mut found = Vec::new();
        for (start, end, table) in words {
            let Some(word) = content.get(start..end) else {
                continue;
            };
            found.clear();
            table.points(word, &mut found);
            for &offset in &found {
                let at = start + offset;
                let own = content
                    .get(..at)
                    .and_then(|before| before.chars().next_back())
                    .and_then(|last| piece_at(spans, at - last.len_utf8()))
                    .and_then(|piece| tables.get(piece).copied().flatten())
                    .is_some_and(|before| std::ptr::eq(before, table));
                let taken = opportunities
                    .binary_search_by_key(&at, |opportunity| opportunity.at)
                    .is_ok();
                let whole = units.binary_search(&at).is_ok();
                if own && !taken && whole {
                    points.push(at);
                }
            }
        }
        Ok(points)
    }

    /// Where the next line ends: the last break opportunity that fits, or the
    /// first one if none does.
    ///
    /// The second half of the answer is whether the line ended at a **hard**
    /// break — a preserved newline — because §6 does not justify the last line
    /// of a paragraph and a paragraph ends at a hard break as well as at the
    /// end of the text.
    ///
    /// The order of the two tests below is the whole function. UAX #14's LB3
    /// makes the end of the text a mandatory break, so a build that asked *is
    /// this mandatory?* before *does this fit?* takes the end of the text on
    /// the first iteration and sets every paragraph as one line — which is a
    /// book with no line breaking at all, and every English fixture that
    /// happens to be shorter than a line still passes.
    ///
    /// `breaks` is the context's opportunities from the line's, its sorted
    /// automatic points, and its typographic character units' boundaries,
    /// which a break inside a word keeps to.
    ///
    /// What is `past` the edges of the line is in no room of it.
    fn fit(
        &mut self,
        text: Text<'_>,
        (opportunities, automatic, units): (&[uax14::Opportunity], &[usize], &[usize]),
        start: usize,
        (room, edges): (Room, &Edges),
    ) -> (usize, bool) {
        let Text {
            content,
            spans,
            pieces,
        } = text;
        let available = room.width;
        let mut cursor = start;
        let mut width = 0.0;
        let mut best: Option<usize> = None;
        for opportunity in opportunities.iter() {
            let hard = opportunity.mandatory && opportunity.at < content.len();
            if !self.wrappable(spans, pieces, opportunity.at) && !hard {
                continue;
            }
            width += self.measure(content, spans, pieces, cursor, opportunity.at, start);
            cursor = opportunity.at;
            let trailing = self.trailing(content, spans, pieces, start, opportunity.at);
            // A break at a soft hyphen or an automatic point sets a hyphen at
            // the line's end, and the line has to have room for it (§5.3).
            let hyphen = if hard || opportunity.at >= content.len() {
                0.0
            } else {
                self.hyphen_width(content, spans, pieces, automatic, opportunity.at)
            };
            // A line that fits to within `EPSILON` fits. The width a line is
            // filled to can be the sum of the same advances taken in another
            // order — a cell's max-content width is its trial line's runs,
            // each measured whole ([`Builder::measure_content`]), where this
            // sums from one opportunity to the next — and a rounding error is
            // no reason to break a line there.
            let line = (start, opportunity.at);
            let (opening, closing) = self.past_edges(edges, text, line, hyphen > 0.0, room);
            if width - trailing + hyphen - (opening + closing) <= available + EPSILON {
                if hard {
                    return (opportunity.at, true);
                }
                best = Some(opportunity.at);
                continue;
            }
            if let Some(at) = best {
                return (at, false);
            }
            // Nothing fits and this is the first opportunity: the word is
            // longer than the line. `css-text-3` §5.4 is what decides between
            // setting it anyway and breaking inside it.
            if matches!(
                self.overflow_wrap(spans, pieces, start),
                OverflowWrap::BreakWord | OverflowWrap::Anywhere
            ) {
                if let Some(at) = self.break_inside(
                    content,
                    spans,
                    pieces,
                    units,
                    (start, opportunity.at),
                    available,
                ) {
                    return (at, false);
                }
            }
            self.warn(Warning::LineOverflowed);
            return (opportunity.at, hard);
        }
        (best.unwrap_or(content.len()), false)
    }

    /// `overflow-wrap`'s last resort: the largest prefix of one unbreakable
    /// word, from `start` to `limit`, that fits, at least one typographic
    /// character unit — `units` are the context's unit boundaries — and
    /// never part of one: *"grapheme clusters must stay together as one
    /// unit"* (`css-text-3` §5.4), so a letter keeps its marks and a Hangul
    /// syllable, a conjunct, an emoji sequence or a flag stays whole however
    /// narrow the line. Each unit is measured as one slice, as it is shaped.
    fn break_inside(
        &mut self,
        content: &str,
        spans: &[(usize, usize, usize)],
        pieces: &[Piece],
        units: &[usize],
        (start, limit): (usize, usize),
        available: f64,
    ) -> Option<usize> {
        let mut width = 0.0;
        let mut last = None;
        let mut at = start;
        let first = units.partition_point(|&boundary| boundary <= start);
        for &next in units
            .get(first..)
            .unwrap_or(&[])
            .iter()
            .take_while(|&&boundary| boundary <= limit)
        {
            width += self.measure(content, spans, pieces, at, next, start);
            if width > available + EPSILON && last.is_some() {
                return last;
            }
            last = Some(next);
            at = next;
        }
        None
    }

    /// Whether the piece that a boundary falls after allows wrapping.
    ///
    /// `white-space: nowrap` is per element, so a context that mixes a
    /// `nowrap` span with ordinary text has opportunities in one and not in the
    /// other — which is why this is a lookup per boundary rather than a flag on
    /// the whole context.
    fn wrappable(&self, spans: &[(usize, usize, usize)], pieces: &[Piece], at: usize) -> bool {
        let Some(piece) = piece_at(spans, at.saturating_sub(1)) else {
            return true;
        };
        text::wraps(pieces[piece].style.white_space)
    }

    fn overflow_wrap(
        &self,
        spans: &[(usize, usize, usize)],
        pieces: &[Piece],
        at: usize,
    ) -> OverflowWrap {
        piece_at(spans, at).map_or(OverflowWrap::Normal, |p| pieces[p].style.overflow_wrap)
    }

    /// The width of the hyphen a line breaking at byte `at` would end in, or
    /// nothing where it would end in none ([`ends_in_hyphen`], §5.3): the
    /// advance of a hyphen in the style of the character just before the
    /// break — the soft hyphen, where it is one — with its `letter-spacing`.
    fn hyphen_width(
        &self,
        content: &str,
        spans: &[(usize, usize, usize)],
        pieces: &[Piece],
        automatic: &[usize],
        at: usize,
    ) -> f64 {
        if !ends_in_hyphen(content, spans, pieces, automatic, at) {
            return 0.0;
        }
        let Some(style) = content
            .get(..at)
            .and_then(|before| before.chars().next_back())
            .and_then(|last| piece_at(spans, at - last.len_utf8()))
            .and_then(|piece| pieces.get(piece))
            .map(|piece| &piece.style)
        else {
            return 0.0;
        };
        let mut buffer = [0u8; 4];
        self.advance_of(HYPHEN.encode_utf8(&mut buffer), &style.font()) + style.letter_spacing
    }

    /// The advance of one byte range, spanning as many pieces as it must, on
    /// a line that starts at `line_start`.
    ///
    /// Each piece's slice is measured **in its context** ([`context_of`]):
    /// the text either side of it on the line, which a shaper joins across
    /// and kerns against. Where the line ends is not known yet while it is
    /// being filled, so the text after a slice is taken as far as the
    /// neighbour goes; the line's own runs are measured again with both ends
    /// known when the line is set ([`Builder::line`]).
    #[allow(clippy::too_many_arguments)]
    fn measure(
        &self,
        content: &str,
        spans: &[(usize, usize, usize)],
        pieces: &[Piece],
        from: usize,
        to: usize,
        line_start: usize,
    ) -> f64 {
        let mut total = 0.0;
        // Only the spans the range touches. They are in order and do not
        // overlap ([`Builder::lines`] builds them so), so the first is found
        // by search and the walk stops at the first one past the range. This
        // walked every span of the context, and the line filler measures at
        // every break opportunity, so a paragraph of many inline boxes cost
        // its boxes times its opportunities (found measuring the review of
        // lane 8C).
        let first = spans.partition_point(|&(_, end, _)| end <= from);
        for (at, (start, end, index)) in spans.iter().enumerate().skip(first) {
            look_at_span();
            if *start >= to {
                break;
            }
            let lo = (*start).max(from);
            let hi = (*end).min(to);
            if lo >= hi {
                continue;
            }
            // An atomic box costs its own width and no glyph at all: the
            // U+FFFC in the string is its position, not its ink. A build that
            // measured the character would give a two-inch figure the width of
            // one replacement glyph and overflow every line holding one.
            if let Some(atomic) = &pieces[*index].atomic {
                total += atomic.width;
                continue;
            }
            let style = &pieces[*index].style;
            let slice = &content[lo..hi];
            let context = context_of(
                content,
                spans,
                pieces,
                at,
                lo..hi,
                line_start..content.len(),
            );
            total += self.advance_in(slice, &style.font(), &context);
            total += style.letter_spacing * self.spaced_chars(slice) as f64;
            total += style.word_spacing * slice.chars().filter(|c| *c == ' ').count() as f64;
        }
        total
    }

    /// The advance of one slice in one style, through **one** path.
    ///
    /// The single place this crate decides whether a run belongs to the shaper
    /// or to `Metrics::measure`. `metrics.rs`'s [`Shaper`] documents why that
    /// has to be one place: a ligature is narrower than its components and a
    /// joined Arabic word is narrower still, so a run measured one way and
    /// drawn the other breaks in the wrong place — the exact failure the
    /// `Metrics` trait's own documentation warns about, now with a second path
    /// that really does disagree.
    ///
    /// Direction is asked of the text rather than carried in, because a
    /// paragraph's levels are not resolved in this crate; a run that is
    /// entirely right-to-left is shaped as such and everything else is not.
    /// That is a **coarse** answer and it is deliberate — `flow.rs` breaks
    /// lines over logical text and never reorders, so what it needs from
    /// direction is the run's *width*, which the two agree on.
    fn advance_of(&self, text: &str, font: &FontRequest<'_>) -> f64 {
        self.advance_in(text, font, &ShapingContext::NONE)
    }

    /// How many times `letter-spacing` is added over `text`: once for each
    /// character that is seen — not a soft hyphen, which is invisible where
    /// no line breaks at it — and that starts a typographic character unit
    /// ([`Metrics::letter_spaced`]), so a letter and the marks after it are
    /// spaced once (`css-text-3` §10.2).
    fn spaced_chars(&self, text: &str) -> usize {
        text.chars()
            .filter(|c| *c != SOFT_HYPHEN && self.metrics.letter_spaced(*c))
            .count()
    }

    /// [`Builder::advance_of`], with the text either side of the slice on its
    /// line: what the shaper joins across and kerns against
    /// ([`crate::metrics::Shaper::shape_in`]). A provider with no shaper has
    /// no use for it and measures the slice alone, as it always has.
    ///
    /// A soft hyphen measures nothing: it is invisible where no line breaks at
    /// it (`css-text-3` §5.4), and where one does the hyphen it becomes is
    /// added by whoever set the break ([`Builder::hyphen_width`]).
    fn advance_in(&self, text: &str, font: &FontRequest<'_>, context: &ShapingContext<'_>) -> f64 {
        let visible;
        let text = if text.contains(SOFT_HYPHEN) {
            visible = text.replace(SOFT_HYPHEN, "");
            visible.as_str()
        } else {
            text
        };
        match self.shaper() {
            Some(shaper) => shaper.shape_in(text, font, false, context).advance,
            None => self.metrics.measure(text, font),
        }
    }

    /// The one place the provider is asked whether it shapes: a run is
    /// measured, and justified, by the shaper or by `Metrics`, never by both
    /// (`metrics::Shaper`, "One path owns a run").
    fn shaper(&self) -> Option<&dyn Shaper> {
        self.metrics.shaper()
    }

    /// What `run`'s shaper takes of what a justified line offers it
    /// ([`Shaper::justify`]), held to `0..=offer.slack`; nothing where the
    /// provider does not shape.
    fn justify_in(&self, run: &LineRun<'_>, offer: Offer) -> f64 {
        let Some(shaper) = self.shaper() else {
            return 0.0;
        };
        let taken = shaper.justify(run.text, &run.font, false, &run.context, offer);
        if taken.is_finite() {
            taken.clamp(0.0, offer.slack.max(0.0))
        } else {
            0.0
        }
    }

    /// Offers a justified line's `slack` to `openings`, its runs whose
    /// `text-justify` offers their glyphs ([`offers_its_glyphs`]) by their
    /// places in `runs`, and gives what they leave of it to the line's
    /// spaces, `spaces` how many of each run's are justification
    /// opportunities (`docs/design/shaping.md`, *Justification*). A run's
    /// width takes what its shaper took, and the run records the offer, so
    /// that the painter draws what was measured. Returns what to add at each
    /// of every run's spaces, and what found no place on the line.
    ///
    /// From the line's logical end, each run is offered all that is left, for
    /// its shaper to lengthen its text where it joins. Of what that leaves,
    /// the runs' elastic glyphs ([`Shaper::elastic`]) are given what the
    /// spaces among them would have taken — all of it where the line has no
    /// other space — so that a line set in unlike faces is as even as one
    /// justified by its spaces. They share it as one run would
    /// ([`Shaper::share`]), and what they leave goes to the spaces they took
    /// the place of.
    fn offer_slack(
        &self,
        runs: &mut [TextRun],
        openings: &[(usize, LineRun<'_>)],
        spaces: &[usize],
        mut slack: f64,
    ) -> (Vec<f64>, f64) {
        let mut given = vec![
            Justified {
                offered: Offer::default(),
                taken: 0.0,
            };
            openings.len()
        ];
        for ((_, run), given) in openings.iter().zip(&mut given).rev() {
            if slack <= 0.0 {
                break;
            }
            given.offered.slack = slack;
            given.taken = self.justify_in(run, given.offered);
            slack -= given.taken;
        }
        let all: usize = spaces.iter().sum();
        let each = if all > 0 { slack / all as f64 } else { 0.0 };
        let mut extra = vec![each; runs.len()];
        // The runs with elastic glyphs, by their places in `openings`, and
        // how many spaces those take the place of.
        let elastic: Vec<(usize, usize)> = match self.shaper() {
            Some(shaper) if slack > 0.0 => openings
                .iter()
                .enumerate()
                .filter_map(|(at, (_, run))| {
                    let parts = shaper.elastic(run);
                    let held = |part: &core::ops::Range<usize>| {
                        run.text.get(part.clone()).map_or(0, spaces_in)
                    };
                    (!parts.is_empty()).then(|| (at, parts.iter().map(held).sum()))
                })
                .collect(),
            _ => Vec::new(),
        };
        let own: usize = elastic.iter().map(|(_, spaces)| spaces).sum();
        let pool = if own == all { slack } else { each * own as f64 };
        if let Some(shaper) = self.shaper().filter(|_| !elastic.is_empty() && pool > 0.0) {
            let sharing: Vec<LineRun<'_>> = elastic
                .iter()
                .filter_map(|(at, _)| openings.get(*at))
                .map(|(_, run)| *run)
                .collect();
            let mut left = pool;
            for ((at, _), share) in elastic.iter().zip(shaper.share(&sharing, pool)) {
                let (Some((_, run)), Some(given)) = (openings.get(*at), given.get_mut(*at)) else {
                    continue;
                };
                // No more than there is, whatever the provider answers.
                let width = if share.width > 0.0 {
                    share.width.min(left)
                } else {
                    0.0
                };
                given.offered.share = Share { width, ..share };
                let taken = self
                    .justify_in(run, given.offered)
                    .clamp(given.taken, given.taken + width);
                left = (left - (taken - given.taken)).max(0.0);
                given.taken = taken;
            }
            for (at, held) in &elastic {
                let Some((run, _)) = openings.get(*at) else {
                    continue;
                };
                if let (Some(extra), Some(count)) = (extra.get_mut(*run), spaces.get(*run)) {
                    if *held > 0 && *count > 0 {
                        // At a space elsewhere in the run, what any other of
                        // the line's is given; a run has one figure for all.
                        let (own, held, count) = (own as f64, *held as f64, *count as f64);
                        *extra = (left / own * held + each * (count - held)) / count;
                    }
                }
            }
            slack = left;
        }
        for ((at, _), given) in openings.iter().zip(given) {
            if let Some(run) = runs.get_mut(*at).filter(|_| given.taken > 0.0) {
                run.width += given.taken;
                run.justified = Some(given);
            }
        }
        (extra, if all > 0 { 0.0 } else { slack })
    }

    /// The advance of the collapsible spaces at the end of a range, which
    /// §4.1.2 hangs rather than sets.
    fn trailing(
        &self,
        content: &str,
        spans: &[(usize, usize, usize)],
        pieces: &[Piece],
        from: usize,
        to: usize,
    ) -> f64 {
        let slice = &content[from..to];
        let trimmed = slice.trim_end_matches([' ', '\n']);
        self.measure(content, spans, pieces, from + trimmed.len(), to, from)
    }

    /// Phase II, §4.1.2: the two ends of one line.
    fn trim(
        &self,
        content: &str,
        spans: &[(usize, usize, usize)],
        pieces: &[Piece],
        start: usize,
        end: usize,
    ) -> (usize, usize) {
        let collapsing =
            piece_at(spans, start).is_none_or(|p| text::collapses(pieces[p].style.white_space));
        let slice = &content[start..end];
        // A trailing segment break is a break, not a character to set: it is
        // the reason this line ended.
        let without_break = slice.strip_suffix('\n').unwrap_or(slice);
        if !collapsing {
            return (start, start + without_break.len());
        }
        let (offset, length) =
            text::trim_line(without_break, tinker_pdf_css::property::WhiteSpace::Normal);
        (start + offset, start + length)
    }

    /// Emits one line box. What it took beyond a step for each of its runs is handed back:
    /// the lines that are drawn with its text past the one that a run has as a rule, and the
    /// boxes aligned with an edge of it whose own boxes were looked at.
    #[allow(clippy::too_many_arguments)]
    fn line(
        &mut self,
        content: &str,
        spans: &[(usize, usize, usize)],
        pieces: &[Piece],
        container: &Consumed,
        block: usize,
        x: f64,
        available: f64,
        (start, end): (usize, usize),
        (justify, (paragraph, paragraph_number), hyphenated): (bool, (Option<bool>, usize), bool),
        index_in_block: usize,
    ) -> usize {
        // CSS 2.2 §10.8.1's strut: every line box carries the block
        // container's own font and `line-height`, whether or not any text on it
        // uses them. Without it an empty line has no height and a line of small
        // text in a large paragraph is too short.
        let (mut above, mut below) = self.extents(container);
        let mut beyond = 0;

        let mut runs: Vec<TextRun> = Vec::new();
        // §10.8.1's alignment, kept beside each run rather than applied as it
        // is met: **two of its values are defined by the line box** and the
        // line box does not exist until every other value has had its say. So
        // the shift a run knows now goes into `TextRun::y`, which [`LineBox`]
        // documents as relative to the baseline, and that of what is in a box
        // which has one of the two is decided below.
        let mut placed: Vec<&Piece> = Vec::new();
        let mut subtrees = OnLine::default();
        // §9.2.2's atomic boxes, gathered beside the runs and given their `x`
        // in the same pass that gives the runs theirs.
        let mut boxes: Vec<(usize, InlineBox)> = Vec::new();
        let mut width = 0.0;
        // Beside each run: whether its spaces are justification
        // opportunities (`css-text-3` §6.4, any `text-justify` but `none`);
        // and, for a painted run whose value offers its glyphs
        // ([`offers_its_glyphs`]), where its text is, so that its shaper can
        // be offered the slack ([`Builder::offer_slack`]).
        let mut spaced: Vec<bool> = Vec::new();
        let mut offers: Vec<(usize, usize, usize, usize, bool)> = Vec::new();
        // The spans the line holds, found as [`Builder::measure`] finds a
        // range's: a walk over every span of the context, once a line, was a
        // paragraph's pieces times its lines.
        let first = spans.partition_point(|&(_, span_end, _)| span_end <= start);
        for (span_at, (span_start, span_end, index)) in spans.iter().enumerate().skip(first) {
            look_at_span();
            if *span_start >= end {
                break;
            }
            let lo = (*span_start).max(start);
            let hi = (*span_end).min(end);
            if lo >= hi {
                continue;
            }
            let style = &pieces[*index].style;
            let font = style.font();
            // §9.2.2: an atomic box's extent either side of the baseline is
            // the box's own, not a font's — which is why the two `over`/`under`
            // are read from it and every one of §10.8.1's eight values then
            // works on it unchanged.
            let atomic = pieces[*index].atomic.as_ref();
            // The inline box's own extent either side of **its** baseline,
            // which is the content area plus §10.8.1's half-leading and is
            // what every one of the eight values is stated against.
            let (over, under) = match atomic {
                Some(atomic) => (atomic.baseline, atomic.height - atomic.baseline),
                None => self.extents(style),
            };
            // The boxes that it is in are on the line with it. Those that a
            // subtree's root is in are the same for all that is in the
            // subtree, and are looked at with the first of it.
            let mut next = pieces[*index].enclosing.as_deref();
            while let Some(around) = next {
                let is_first = match around.subtree {
                    None => {
                        above = above.max(around.over);
                        below = below.max(around.under);
                        false
                    }
                    Some(subtree) => subtrees.reach(subtree, around.over, around.under),
                };
                beyond += usize::from(is_first);
                next = around.round.as_deref().filter(|_| is_first);
            }
            let level = pieces[*index].level;
            let shift = level.shift;
            match level.subtree {
                None => {
                    above = above.max(over - shift);
                    below = below.max(under + shift);
                }
                Some(subtree) => {
                    subtrees.reach(subtree, over - shift, under + shift);
                }
            }
            placed.push(&pieces[*index]);
            // An atomic box is placed, not set: no run, no glyph, and a width
            // that is the box's. Its `x` is filled in by the alignment pass
            // below, in the same order the runs are.
            if let Some(atomic) = atomic {
                let unit = TextRun {
                    y: shift,
                    paragraph_rtl: paragraph,
                    paragraph: paragraph_number,
                    embeddings: pieces[*index].embeddings.clone(),
                    painted: false,
                    letter_spacing: 0.0,
                    word_spacing: 0.0,
                    generated: true,
                    anchor: pieces[*index].anchor,
                    order: pieces[*index].order,
                    ..run_of(style, String::new(), atomic.width)
                };
                boxes.push((
                    runs.len(),
                    InlineBox {
                        items: atomic.items.clone(),
                        blocks: atomic.blocks.clone(),
                        placings: atomic.placings.clone(),
                        dy: -atomic.baseline,
                        height: atomic.height,
                        unit: unit.clone(),
                    },
                ));
                runs.push(unit);
                // Holds no space, and takes the line's extra as a run does.
                spaced.push(true);
                width += atomic.width;
                continue;
            }
            let text = content[lo..hi].to_string();
            // The run in the context it is drawn in: its neighbours on this
            // line, both ends of which are known now.
            let context = context_of(content, spans, pieces, span_at, lo..hi, start..end);
            // The run that ends a hyphenated line is measured with the hyphen
            // set after it, in its context, as the painter draws it. Which
            // lines end in one is [`ends_in_hyphen`]'s to say, a soft
            // hyphen's break or an automatic point's alike, and the run that
            // ends there holds the character before the break.
            let ends_hyphenated = hyphenated && hi == end;
            let measured = if ends_hyphenated {
                let mut drawn = text.clone();
                drawn.push(HYPHEN);
                self.advance_in(&drawn, &font, &context) + style.letter_spacing
            } else {
                self.advance_in(&text, &font, &context)
            };
            let advance = measured
                + style.letter_spacing * self.spaced_chars(&text) as f64
                + style.word_spacing * text.chars().filter(|c| *c == ' ').count() as f64;
            runs.push(TextRun {
                y: shift,
                paragraph_rtl: paragraph,
                paragraph: paragraph_number,
                embeddings: pieces[*index].embeddings.clone(),
                hyphenated: ends_hyphenated,
                generated: pieces[*index].generated,
                anchor: pieces[*index].anchor,
                order: pieces[*index].order,
                ..run_of(style, text, advance)
            });
            spaced.push(style.text_justify != TextJustify::None);
            if offers_its_glyphs(style.text_justify) && style.visible {
                offers.push((runs.len() - 1, span_at, lo, hi, ends_hyphenated));
            }
            width += advance;
        }

        // §10.8.1's `top` and `bottom` are aligned to the **line box**, which
        // is why they could not be decided above. A subtree taller than the line
        // it is aligned to grows it -- downward for `top`, upward for `bottom` --
        // and one pass over each is where §10.8.1 stops being an algorithm and
        // starts being a description. Growing in the other direction is what
        // keeps the aligned edge where it was put.
        for (subtree, over, under) in &subtrees.met {
            match subtree.bottom {
                false => below = below.max(over + under - above),
                true => above = above.max(over + under - below),
            }
        }
        let baseline = |level: Level| match level.subtree {
            Some(subtree) => subtrees.baseline(subtree, above, below) + level.shift,
            None => level.shift,
        };
        for (run, piece) in runs.iter_mut().zip(&placed) {
            run.y = baseline(piece.level);
            if piece.decorations.is_empty() {
                continue;
            }
            beyond += piece.decorations.len() - 1;
            run.decorations = piece
                .decorations
                .iter()
                .map(|decorating| Decoration {
                    line: decorating.line,
                    color: decorating.color,
                    font_size: decorating.font_size,
                    y: baseline(decorating.level) - run.y,
                })
                .collect();
        }

        // §6's alignment. Justification distributes the slack over the spaces
        // rather than over the characters, which is what a text engine does and
        // what `Tw` in a content stream can express — once each run whose
        // `text-justify` offers its glyphs ([`offers_its_glyphs`]) has been
        // offered it, for its shaper to take by changing the run's glyphs
        // ([`Builder::offer_slack`]).
        let mut slack = (available - width).max(0.0);
        // `css-text-3` §6.4: a run whose `text-justify` is `none` offers no
        // justification opportunity, so its spaces take none of the slack,
        // and a line none of whose runs offers one is set at its start.
        let spaces: Vec<usize> = runs
            .iter()
            .zip(&spaced)
            .map(|(run, open)| if *open { spaces_in(&run.text) } else { 0 })
            .collect();
        // What justification adds at each space of each run, beside `runs`.
        let mut extra = vec![0.0; runs.len()];
        if container.text_align == TextAlign::Justify && justify {
            // The runs offered it, as they were measured: soft hyphens
            // dropped, as [`Self::advance_in`] drops them, and the hyphen
            // the line ends in set.
            let texts: Vec<String> = offers
                .iter()
                .map(|&(_, _, lo, hi, hyphenated_here)| {
                    let mut text = content[lo..hi].replace(SOFT_HYPHEN, "");
                    if hyphenated_here {
                        text.push(HYPHEN);
                    }
                    text
                })
                .collect();
            let openings: Vec<(usize, LineRun<'_>)> = offers
                .iter()
                .zip(&texts)
                .map(|(&(at, span_at, lo, hi, _), text)| {
                    let run = LineRun {
                        text,
                        font: pieces[spans[span_at].2].style.font(),
                        context: context_of(content, spans, pieces, span_at, lo..hi, start..end),
                    };
                    (at, run)
                })
                .collect();
            (extra, slack) = self.offer_slack(&mut runs, &openings, &spaces, slack);
        }
        // `css-text-3` §7.1: `start` and `end` are the block container's
        // inline-start and -end sides, and a justified paragraph's last line
        // is `text-align-last: auto`, which is `start` (§7.2).
        // A provider that cannot say what P2 finds leaves a `plaintext`
        // paragraph aligned by `direction`, as [`Metrics::first_strong`] says.
        let rtl = paragraph.unwrap_or(container.direction == Direction::Rtl);
        let start_side = if rtl { slack } else { 0.0 };
        let mut offset = match container.text_align {
            TextAlign::Left => 0.0,
            TextAlign::Right => slack,
            TextAlign::Center => slack / 2.0,
            // A justified line has no slack left where it has a space for it.
            TextAlign::Start | TextAlign::Justify => start_side,
            TextAlign::End => slack - start_side,
        };
        offset += x;
        for ((run, open), (extra, spaces)) in
            runs.iter_mut().zip(&spaced).zip(extra.iter().zip(&spaces))
        {
            run.x = offset;
            if *open {
                run.width += extra * *spaces as f64;
                run.word_spacing += extra;
            }
            offset += run.width;
        }
        if let Some(measured) = &mut self.measured {
            measured.reach(offset);
        }

        // The placeholder runs carry the `x` the alignment pass computed, so
        // the boxes take it from them and the placeholders go. One pass and not
        // two, which is what keeps a box and the text beside it from ever
        // disagreeing about where the line starts. Its baseline is the
        // placeholder's too, which for one that is aligned to the line box is
        // known only now. Each box keeps its placeholder as the unit the line
        // set for it.
        let mut boxes: Vec<InlineBox> = boxes
            .into_iter()
            .map(|(at, mut placed)| {
                translate(&mut placed.items, &mut placed.blocks, runs[at].x, 0.0);
                placed.dy += runs[at].y;
                placed.unit = runs[at].clone();
                placed
            })
            .collect();
        boxes.shrink_to_fit();
        let waiting = waiting_in(&mut boxes);
        runs.retain(|run| !(run.generated && run.text.is_empty()));

        let height = above + below;
        let line = LineBox {
            baseline: above,
            runs,
            boxes,
            math: None,
            index_in_block,
            lines_in_block: 0,
            orphans: container.orphans,
            widows: container.widows,
            // Rule D is *"the `page-break-inside` property is `auto`"*, and the
            // property this build does not inherit — see `Property::inherited`
            // and the argument beside it — so the ancestor chain has to be
            // consulted here rather than left to the cascade. `open_avoid`
            // holds exactly the enclosing boxes that avoid, which is the
            // question rule D asks.
            avoid_inside: !self.open_avoid.is_empty(),
            hidden: false,
        };
        // A line box is content, so every margin adjoining above it is
        // committed here. That is what stops a parent's top margin collapsing
        // with a child's when there is text between them.
        self.commit_margin();
        let _ = block;
        // §9.5.1's rule 6, and the only place it is recorded: a float may not
        // rise above a line box that already holds earlier content.
        self.ceiling_line = self.ceiling_line.max(self.y);
        for (placings, (x, dy)) in waiting {
            self.adopt(placings, x, self.y + above + dy);
        }
        self.emit(height, ItemKind::Line(Box::new(line)), true);
        beyond
    }
}

impl<M: Metrics> math::Host for Builder<'_, M> {
    fn metrics(&self) -> &dyn Metrics {
        self.metrics
    }

    fn advance(&self, text: &str, style: &Consumed) -> f64 {
        let spaces = text.chars().filter(|c| *c == ' ').count() as f64;
        let own = match self.metrics.math() {
            Some(math) => math.width(text, &style.font()),
            None => self.advance_in(text, &style.font(), &ShapingContext::default()),
        };
        own + style.letter_spacing * self.spaced_chars(text) as f64 + style.word_spacing * spaces
    }

    fn spend(&mut self) -> Result<(), Refusal> {
        self.spend_box()
    }

    fn boxed(&mut self, node: &BoxNode, depth: usize) -> Result<math::Boxed, Refusal> {
        let mut style = Box::new(self.style_of(node));
        style.measured(true, matches!(node.content, Content::Replaced(_)));
        let width = self.float_width(node, &style, MAX_MEASURE, depth, false, None)?;
        // What is inside a formula that is kept is kept with it.
        let trial = std::mem::replace(&mut self.trial, false);
        let atomic = self.set_apart(node, &style, width, depth);
        self.trial = trial;
        Ok(in_a_formula(&style, atomic?))
    }

    fn warn(&mut self, warning: Warning) {
        Builder::warn(self, warning);
    }

    fn max_depth(&self) -> usize {
        self.limits.max_depth
    }

    fn max_assembly_glyphs(&self) -> usize {
        self.limits.max_math_assembly_glyphs
    }
}

/// How much of the width that a box leaves of its containing block is on its left,
/// §10.3.3: half between two `auto` margins, all of it where only the left one is,
/// and otherwise nothing.
fn leading_share(style: &Consumed) -> f64 {
    match (style.margin.left, style.margin.right) {
        (MarginValue::Auto, MarginValue::Auto) => 0.5,
        (MarginValue::Auto, _) => 1.0,
        _ => 0.0,
    }
}

/// Whether a child of a multi-column container spans its columns: an in-flow
/// block-level box with `column-span: all` (`css-multicol-1` §6).
fn spans_columns(child: &BoxNode) -> bool {
    let style = &child.style;
    style.column_span == ColumnSpan::All
        && style.display != Display::None
        && style.float == Float::None
        && !matches!(style.position, Position::Absolute | Position::Fixed)
}

/// CSS 2.2 §10.3.2's last case: the used `width` of a replaced box that has no
/// intrinsic width and no ratio to derive one from, in CSS pixels.
const REPLACED_DEFAULT_WIDTH: f64 = 300.0;

/// §10.6.2's last case: *"the height of the largest rectangle that has a 2:1
/// ratio, has a height not greater than 150px, and has a width not greater than
/// the device width"*. The 150 is the cap; the 2:1 is applied against the used
/// width beside it.
const REPLACED_DEFAULT_HEIGHT: f64 = 150.0;

/// A replaced box's used size, with every specified value resolved the way
/// [`Builder::block`] resolves it for every other box.
///
/// `None` for anything that is not a replaced element, which is what lets the
/// three callers — the block builder, the float width and the absolutely
/// positioned box — ask the same question without first asking what kind of
/// node they are holding.
fn replaced_box(node: &BoxNode, style: &Consumed, containing: f64) -> Option<(f64, f64)> {
    let Content::Replaced(intrinsic) = &node.content else {
        return None;
    };
    let extra = style.padding_px(Side::Left, containing)
        + style.padding_px(Side::Right, containing)
        + style.border_width.left
        + style.border_width.right;
    let to_content = |specified: f64| {
        match style.box_sizing {
            BoxSizing::ContentBox => specified,
            BoxSizing::BorderBox => specified - extra,
        }
        .max(0.0)
    };
    let (height, min_height, max_height) = style.content_heights(containing);
    Some(replaced_size(
        *intrinsic,
        match style.width {
            Size::Auto => None,
            Size::Length(length) => Some(to_content(resolve_length(length, containing))),
        },
        match height {
            // §10.5: a percentage height against a containing block whose own
            // height is `auto` *"is treated as `auto`"*, and at this point in
            // the pass every ancestor's height is still being accumulated. The
            // same reading [`Builder::block`]'s `stated_height` takes, so a
            // picture and a `<div>` agree about what a percentage height is.
            Size::Length(LengthPercentage::Px(px)) => Some(px.max(0.0)),
            Size::Length(LengthPercentage::Percent(_)) | Size::Auto => None,
        },
        (
            crate::style::min_length(style.min_width, Some(containing)).map(to_content),
            crate::style::min_length(min_height, None),
        ),
        (
            crate::style::max_length(style.max_width, Some(containing)).map(to_content),
            crate::style::max_length(max_height, None),
        ),
    ))
}

/// CSS 2.2 §10.3.2 and §10.6.2: a replaced box's used `width` and `height`,
/// with §10.4's and §10.7's constraints applied.
///
/// # Why this is one function and not two
///
/// The two sections are mutually recursive and the specification writes them
/// that way: §10.3.2's second case is *"the used value of `width` is (used
/// height) × (intrinsic ratio)"* and §10.6.2's second is *"(used width) ÷
/// (intrinsic ratio)"*. Only one of the two can be the one that recurses, and
/// which one it is depends on which of `width` and `height` the author stated.
/// A build with a `used_width` and a `used_height` that each called the other
/// either loops or silently picks a winner; this takes the pair at once and the
/// cases are the specification's own, in its order.
///
/// # And why §10.4's table is here rather than [`crate::style::clamp_size`]
///
/// §10.4 has two algorithms. For every other box it is *"apply the rules again
/// with `max-width` as the width, then again with `min-width`"*, which
/// `clamp_size` is. For a replaced box **with an intrinsic ratio and both
/// `width` and `height` auto** it is instead a table of eleven constraint
/// violations, and the difference is the whole point of the table: clamping the
/// width alone would leave the height at its intrinsic value and **stretch the
/// picture**. `img { max-width: 100% }` — which is on almost every reflowable
/// book's stylesheet — is exactly that case, so the table is the common path
/// and not the exotic one.
///
/// Every argument is already resolved into content-box CSS pixels; `None` is
/// `auto` for `width`/`height` and for `min-*`, and `none` for `max-*`.
fn replaced_size(
    intrinsic: Intrinsic,
    width: Option<f64>,
    height: Option<f64>,
    min: (Option<f64>, Option<f64>),
    max: (Option<f64>, Option<f64>),
) -> (f64, f64) {
    // The four constraints as numbers rather than as options, which is what
    // lets §10.4's table be written in the specification's own words: every one
    // of its rows reads `max(…, min-height)` or `min(…, max-width)`, and those
    // expressions are only total once an absent minimum is zero and an absent
    // maximum is infinite.
    let min_width = min.0.unwrap_or(0.0).max(0.0);
    let min_height = min.1.unwrap_or(0.0).max(0.0);
    let max_width = max.0.unwrap_or(f64::INFINITY).max(0.0);
    let max_height = max.1.unwrap_or(f64::INFINITY).max(0.0);

    // ---- §10.3.2 and §10.6.2, before any constraint ------------------------
    let (tentative_width, tentative_height) = match (width, height) {
        (Some(w), Some(h)) => (w, h),
        // `width` stated, `height` auto: §10.6.2's case 2, then 3, then 4.
        (Some(w), None) => (w, height_from(w, intrinsic)),
        // `height` stated, `width` auto: §10.3.2's *"`width` has a computed
        // value of `auto`, `height` has some other computed value, and the
        // element does have an intrinsic ratio"*, then case 4, then case 5.
        (None, Some(h)) => {
            let w = match (intrinsic.ratio, intrinsic.width) {
                (Some(ratio), _) => h * ratio,
                (None, Some(w)) => w,
                (None, None) => REPLACED_DEFAULT_WIDTH,
            };
            (w, h)
        }
        (None, None) => {
            let w = match (intrinsic.width, intrinsic.height, intrinsic.ratio) {
                // §10.3.2 case 1.
                (Some(w), _, _) => w,
                // §10.3.2 case 2's first half: no intrinsic width, but an
                // intrinsic height and a ratio.
                (None, Some(h), Some(ratio)) => h * ratio,
                // §10.3.2 calls this one *"undefined in CSS 2.2"*.
                // `css-images-3` §5.3.2's default sizing algorithm defines it:
                // the largest rectangle with the ratio that fits the default
                // object size, which §5.3.1 fixes at 300 by 150.
                (None, None, Some(ratio)) => {
                    REPLACED_DEFAULT_WIDTH.min(REPLACED_DEFAULT_HEIGHT * ratio)
                }
                // §10.3.2's last case: *"none of the conditions above are met,
                // then the used value of `width` becomes 300px"*. An intrinsic
                // height with no ratio lands here and not in case 2, which
                // needs both.
                (None, _, None) => REPLACED_DEFAULT_WIDTH,
            };
            let h = match intrinsic.height {
                // §10.6.2 case 1.
                Some(h) => h,
                None => height_from(w, intrinsic),
            };
            (w, h)
        }
    };

    // ---- §10.4 and §10.7 ---------------------------------------------------
    //
    // The table governs only the case it is stated for. Everywhere else §10.4's
    // ordinary instruction applies — *"the rules are applied again, but this
    // time using the computed value of `max-width` as the computed value for
    // `width`"* — and applying §10.3's rules again with a width that is no
    // longer `auto` is exactly what recomputing the height from the clamped
    // width does.
    let governed = width.is_none()
        && height.is_none()
        && intrinsic.ratio.is_some()
        && tentative_width > 0.0
        && tentative_height > 0.0;
    if !governed {
        let used_width = crate::style::clamp_size(tentative_width, min.0, max.0).max(0.0);
        // **Only a width the clamp actually moved re-derives the height**, and
        // that condition is not a shortcut: §10.6.2's case 1 prefers an
        // intrinsic *height* to a height derived through the ratio, so a box
        // whose width nothing touched must keep the height §10.6.2 already gave
        // it rather than have `height_from` answer a second time. Recomputing
        // unconditionally is also what made the `(Some(w), None)` arm above
        // unreadable — a counted injection that broke it caught **nothing**,
        // because every value it produced was thrown away here.
        let used_height = if height.is_some() || used_width == tentative_width {
            tentative_height
        } else {
            height_from(used_width, intrinsic)
        };
        return (
            used_width,
            crate::style::clamp_size(used_height, min.1, max.1).max(0.0),
        );
    }

    let (w, h) = (tentative_width, tentative_height);
    let (over_w, under_w) = (w > max_width, w < min_width);
    let (over_h, under_h) = (h > max_height, h < min_height);
    // The two-violation rows first: each of them is also a single-violation row
    // and would be answered wrongly by it.
    let (used_width, used_height) = match (over_w, under_w, over_h, under_h) {
        (true, _, true, _) if max_width / w <= max_height / h => {
            (max_width, min_height.max(max_width * h / w))
        }
        (true, _, true, _) => (min_width.max(max_height * w / h), max_height),
        (_, true, _, true) if min_width / w <= min_height / h => {
            (max_width.min(min_height * w / h), min_height)
        }
        (_, true, _, true) => (min_width, max_height.min(min_width * h / w)),
        // §10.4's *(w < min-width) and (h > max-height)* row and its
        // *(w > max-width) and (h < min-height)* twin are **not written
        // here**, and that is a proof rather than an omission: each is an
        // identity of the single-violation row that answers it, for every
        // input that could reach it.
        //
        // Reaching the first means `under_w && over_h`, with `over_w` and
        // `under_h` both false — every earlier arm needs one of those two. So
        // the *w < min-width* row below answers it, and its height reads
        // `min(min-width × h ÷ w, max-height)`: `min-width ÷ w > 1` makes the
        // left term greater than `h`, and `h > max-height` makes it greater
        // than the right, so the minimum **is** `max-height` and the pair is
        // `(min-width, max-height)` — the row. The twin is the same argument
        // with every inequality turned round, against the *w > max-width* row.
        //
        // Measured, 16 September 2026: transcribing both rows and then
        // deleting them again failed **0** tests in `tinker-pdf-layout` and
        // **0** in `tinker-pdf`, and the proof above is why no fixture could
        // raise either number. A row that cannot change an answer is not a
        // guard, so it is gone and the answers it gave are asserted by
        // `a_minimum_on_one_axis_and_a_maximum_on_the_other_are_both_honoured`.
        (true, ..) => (max_width, min_height.max(max_width * h / w)),
        (_, true, ..) => (min_width, max_height.min(min_width * h / w)),
        (_, _, true, _) => (min_width.max(max_height * w / h), max_height),
        (.., true) => (max_width.min(min_height * w / h), min_height),
        _ => (w, h),
    };
    (used_width.max(0.0), used_height.max(0.0))
}

/// §10.6.2's cases 2, 3 and 4: a replaced box's `height` when `height` is
/// `auto` and the used `width` is settled.
fn height_from(width: f64, intrinsic: Intrinsic) -> f64 {
    match (intrinsic.ratio, intrinsic.height) {
        (Some(ratio), _) if ratio > 0.0 => width / ratio,
        (_, Some(height)) => height,
        _ => (width / 2.0).min(REPLACED_DEFAULT_HEIGHT),
    }
}

/// A length or a percentage against a containing width.
fn resolve_length(length: LengthPercentage, containing: f64) -> f64 {
    match length {
        LengthPercentage::Px(px) => px,
        LengthPercentage::Percent(percent) => containing * percent / 100.0,
    }
}

/// What a block container holds, as [`Builder::children`] lays it out: the
/// node's own [`Content`], or a run of its children in their place.
#[derive(Clone, Copy)]
enum Written<'n> {
    Replaced,
    Text(&'n str),
    Children(&'n [BoxNode]),
}

/// One box's decorations, as a record with no items in it yet.
fn decorate(node: &BoxNode, x: f64, width: f64) -> BlockRecord {
    decorated(node, &consume(&node.style), x, width)
}

/// The same of a row, a row group, a column or a column group: a layer of a table under
/// its cells (CSS 2.2 §17.5.1), which has no border. Where borders are one it is the
/// cells' to draw (§17.6.2), and where each cell has its own the others have none
/// (§17.6.1).
fn layer(node: &BoxNode, x: f64, width: f64) -> BlockRecord {
    let mut style = consume(&node.style);
    style.border_width = Sides::all(0.0);
    decorated(node, &style, x, width)
}

fn decorated(node: &BoxNode, style: &Consumed, x: f64, width: f64) -> BlockRecord {
    let painted = style.background_color.a != 0
        || style.border_width.top > 0.0
        || style.border_width.right > 0.0
        || style.border_width.bottom > 0.0
        || style.border_width.left > 0.0
        || draws_beyond_its_border(style);
    BlockRecord {
        x,
        width,
        first: None,
        last: 0,
        tail: 0,
        background: style.background_color,
        border_width: style.border_width,
        border_style: style.border_style,
        border_color: style.border_color,
        painted: painted && style.visible,
        replaced: None,
        dy: 0.0,
        anchor: node.anchor,
        order: None,
        paint: style.paint.clone(),
        clip: Clip::NONE,
        ground: Ground::None,
    }
}

/// Where a cell is, or a row: its top is one of [`SetRows::tops`].
#[derive(Clone, Copy, Debug)]
struct Area {
    x: f64,
    width: f64,
    top: f64,
    height: f64,
}

/// Paints the background of a row, a row group, a column or a column group, and nothing else
/// that it has, over a cell in it or a row, in a band whose first row begins at the second
/// place. Its image is `of` its box.
fn paint_ground(
    node: &BoxNode,
    of: Ground,
    (area, band_top): (Area, f64),
    (items, blocks): (&mut Vec<Item>, &mut Vec<BlockRecord>),
) {
    let mut record = layer(node, area.x, area.width);
    match of {
        Ground::None => record.paint = None,
        _ => {
            if let Some(paint) = &mut record.paint {
                paint.only_image();
            }
        }
    }
    record.painted = true;
    record.ground = of;
    record.over_spacer(items, (area.top - band_top, area.height));
    blocks.push(record);
}

/// Whether nothing is seen through a box's background.
fn is_opaque(node: Option<&BoxNode>) -> bool {
    node.is_some_and(|node| {
        let is_seen = node.style.visibility == Visibility::Visible;
        is_seen && node.style.background_color.a == u8::MAX
    })
}

/// Of each row, whether a missing cell in it would show something of its row or its row
/// group: that is painted cell by cell, which `apart` says, and there is something of it.
fn rows_with_grounds(tree: &TableBox<'_>, rows_of: &[(usize, usize)], apart: &[bool]) -> Vec<bool> {
    let rows = rows_of.iter().zip(apart);
    let shows = rows.map(|((group, row), apart)| {
        let group = &tree.groups[*group];
        *apart && (table::has_ground(group.rows[*row].node) || table::has_ground(group.node))
    });
    shows.collect()
}

/// Whether a box has a background image to be seen.
fn has_image(node: &BoxNode) -> bool {
    node.style.visibility == Visibility::Visible && node.style.background_image.is_some()
}

/// Content a block-axis clip hid, kept as `visibility: hidden` content is: laid
/// out, carrying its reading-order stamps, and painting nothing — no run, no
/// background, no border, no picture. See [`Builder::clip_tail`].
///
/// `at` moves the outermost items to one height and gives them none, so a
/// hidden tail of any length occupies the single point where it was cut and
/// can never be what makes a page; the items inside a band or an atomic inline
/// keep their own coordinates, which nothing reads once nothing paints.
fn hide(items: &mut [Item], blocks: &mut [BlockRecord], at: Option<f64>) {
    for record in blocks.iter_mut() {
        record.painted = false;
        record.replaced = None;
        record.clip = Clip::NONE;
        record.first = None;
    }
    for item in items {
        if let Some(y) = at {
            item.y = y;
            item.height = 0.0;
        }
        match &mut item.kind {
            ItemKind::Line(line) => {
                line.hidden = true;
                for run in &mut line.runs {
                    run.painted = false;
                }
                for placed in &mut line.boxes {
                    hide(&mut placed.items, &mut placed.blocks, None);
                }
                if let Some(formula) = &mut line.math {
                    formula.decorations.clear();
                }
            }
            ItemKind::Rows(band) | ItemKind::FlexLine(band) | ItemKind::Columns(band) => {
                let Abreast { items, blocks, .. } = &mut **band;
                hide(items, blocks, None);
            }
            ItemKind::Beyond(beyond) => beyond.hide(),
            ItemKind::Margin(_) | ItemKind::Edge | ItemKind::Picture | ItemKind::Room { .. } => {}
        }
    }
}

/// Folds the hidden tails among a box's own records ([`FloatRecord::follows`])
/// into the box's items, each after the item it follows, and hands back the
/// records that are boxes.
///
/// **For a float and an absolutely positioned box**, whose items
/// [`crate::fragment`] breaks over pages one at a time and whose continuation
/// starts at the top of the next page wherever the column put it. A tail left
/// as a record of its own was drawn at its column height instead: on an
/// earlier page than the lines it follows, and on the last column page one
/// item a page. Folded, it is broken with the box like any other of its
/// items, and since it is the box's own content nothing else changes about
/// it — it paints nothing, and its height is none.
///
/// Tails that follow the same item keep the order they are in, which is the
/// order [`Builder::clip_tail`] gave them: the outer box's first. Linear in
/// the items and the records; a box with no tail in it is not rebuilt.
fn fold_tails(
    items: &mut Vec<Item>,
    blocks: &mut [BlockRecord],
    records: Vec<FloatRecord>,
) -> Vec<FloatRecord> {
    if records.iter().all(|record| record.follows.is_none()) {
        return records;
    }
    let mut boxes = Vec::new();
    let mut tails: Vec<(usize, FloatRecord)> = Vec::new();
    for record in records {
        match record.follows {
            Some(at) => tails.push((at, record)),
            None => boxes.push(record),
        }
    }
    // Stable, so two tails after one item stay in the order they were given.
    crate::sort::by_key(&mut tails, |(at, _)| *at);
    let old = std::mem::take(items);
    let mut moved = Vec::with_capacity(old.len());
    let mut tails = tails.into_iter().peekable();
    // Only the items move: a tail has no records of its own, because
    // [`Builder::clip_tail`] takes the range of every box in it away.
    for (index, item) in old.into_iter().enumerate() {
        while let Some((_, tail)) = tails.next_if(|(at, _)| *at <= index) {
            items.extend(tail.items);
        }
        moved.push(items.len());
        items.push(item);
    }
    for (_, tail) in tails {
        items.extend(tail.items);
    }
    // Every record's range moves with its own first and last item, so a tail
    // folded at a box's end is outside it and one folded inside it is inside.
    for record in blocks.iter_mut() {
        let Some(first) = record.first else {
            continue;
        };
        let head = moved.get(first).copied().unwrap_or(items.len());
        let end = match record.last.checked_sub(1) {
            Some(last) if record.last > first => moved.get(last).map_or(items.len(), |at| at + 1),
            _ => head,
        };
        record.first = Some(head);
        record.last = end;
    }
    boxes
}

/// A `height` that is a length: §10.5 makes a percentage of an `auto`-height
/// containing block `auto`, and at this point in the pass every containing
/// block's height is `auto`.
fn definite_height(style: &Consumed) -> Option<f64> {
    match style.height {
        Size::Length(LengthPercentage::Px(px)) => Some(px.max(0.0)),
        Size::Length(LengthPercentage::Percent(_)) | Size::Auto => None,
    }
}

/// The horizontal extent some content reached, for [`Builder::note_overflow`].
struct Reach {
    lo: f64,
    hi: f64,
}

impl Default for Reach {
    fn default() -> Self {
        Reach {
            lo: f64::INFINITY,
            hi: f64::NEG_INFINITY,
        }
    }
}

impl Reach {
    fn span(&mut self, from: f64, to: f64) {
        self.lo = self.lo.min(from);
        self.hi = self.hi.max(to);
    }

    /// Every run and box in some items, into bands and atomic inlines — the
    /// same walk `measure_content` makes, on both sides.
    fn items(&mut self, items: &[Item]) {
        for item in items {
            match &item.kind {
                ItemKind::Line(line) => {
                    for run in &line.runs {
                        self.span(run.x, run.x + run.width);
                    }
                    for placed in &line.boxes {
                        self.items(&placed.items);
                        for record in &placed.blocks {
                            self.span(record.x, record.x + record.width);
                        }
                    }
                    for decoration in line.math.iter().flat_map(|formula| &formula.decorations) {
                        self.span(decoration.x, decoration.x + decoration.width);
                    }
                }
                ItemKind::Rows(band) | ItemKind::FlexLine(band) | ItemKind::Columns(band) => {
                    self.held(&band.items, &band.blocks);
                }
                ItemKind::Beyond(beyond) => {
                    self.held(&beyond.flow.items, &beyond.flow.blocks);
                    for float in &beyond.flow.floats {
                        self.held(&float.items, &float.blocks);
                    }
                }
                ItemKind::Margin(_)
                | ItemKind::Edge
                | ItemKind::Picture
                | ItemKind::Room { .. } => {}
            }
        }
    }

    /// Every run in some items, and every box that is recorded beside them.
    fn held(&mut self, items: &[Item], blocks: &[BlockRecord]) {
        self.items(items);
        for record in blocks {
            self.span(record.x, record.x + record.width);
        }
    }
}

/// Whether a box draws an outline, a background image or a shadow, any of
/// which makes it painted with no background colour or border at all — or is
/// transformed, whose fragment the painter needs as the reference box its
/// content turns about.
fn draws_beyond_its_border(style: &Consumed) -> bool {
    style.paint.as_ref().is_some_and(|paint| {
        paint.transformed
            || paint.outline.is_some()
            || paint.image.is_some()
            || !paint.shadows.is_empty()
    })
}

/// `css-flexbox-1` §4: a flex container's items, and its children that are none, each with
/// how many items the document has before it.
///
/// Every in-flow child is one, and **each contiguous run of child text is
/// wrapped in an anonymous block container** — except a run that is all white
/// space, which §4 says *"is not rendered"*. A build that skipped the wrapping
/// would drop a container's bare text out of the flow entirely, and a build
/// that skipped the exception would make a flex item out of the newline between
/// two `<div>`s, which every producer writes.
///
/// §4.1: an absolutely positioned child *"does not participate in flex layout"*, and it
/// ends a run of text as any other box does.
fn flex_boxes(container: &BoxNode) -> (Vec<ItemBox<'_>>, Vec<(usize, &BoxNode)>) {
    let mut out: Vec<ItemBox<'_>> = Vec::new();
    let mut apart: Vec<(usize, &BoxNode)> = Vec::new();
    match &container.content {
        // Unreachable: `css-display-3` §2.2 makes a replaced element's inner
        // display type ignored, so [`Builder::block`] never dispatches one to
        // the flex driver. A picture has no flex items either way, and a
        // formula's `display` is never `flex`.
        Content::Replaced(_) | Content::Math(_) => {}
        Content::Text(text) => {
            if !text.trim().is_empty() {
                out.push(ItemBox::Anonymous(Box::new(anonymous_flex_item(
                    &container.style,
                    vec![BoxNode::text(container.style.clone(), text.clone())],
                ))));
            }
        }
        Content::Children(children) => {
            let mut run: Vec<BoxNode> = Vec::new();
            let mut any = false;
            for child in children {
                if consume(&child.style).is_none() {
                    continue;
                }
                if let Content::Text(text) = &child.content {
                    run.push(child.clone());
                    any = any || !text.trim().is_empty();
                    continue;
                }
                if any {
                    out.push(ItemBox::Anonymous(Box::new(anonymous_flex_item(
                        &container.style,
                        std::mem::take(&mut run),
                    ))));
                }
                run.clear();
                any = false;
                match child.style.position {
                    Position::Absolute | Position::Fixed => apart.push((out.len(), child)),
                    _ => out.push(ItemBox::Element(child)),
                }
            }
            if any {
                out.push(ItemBox::Anonymous(Box::new(anonymous_flex_item(
                    &container.style,
                    run,
                ))));
            }
        }
    }
    (out, apart)
}

/// `css-multicol-1` §3.4's pseudo-algorithm: the used column count and width.
///
/// §3.4 is four cases over two properties and it is written out rather than
/// folded, because the two-stated case is **not** the minimum of the two
/// answers taken separately: `column-count: 3; column-width: 10em` in a box
/// with room for five ten-em columns is three columns of a third of the box
/// each, not three of ten em.
///
/// The `(auto, auto)` case cannot be reached — [`Consumed::is_multicol`] is
/// exactly its negation — and is answered as one column rather than left to a
/// panic, which is ruling 1.
fn column_geometry(style: &Consumed, available: f64, gap: f64) -> (usize, f64) {
    let stated = match style.column_count {
        ColumnCount::Auto => None,
        ColumnCount::Count(count) => Some(usize::from(count).max(1)),
    };
    let wanted = match style.column_width {
        ColumnWidth::Auto => None,
        // A zero or negative `column-width` would divide by zero below. §3.1
        // makes the value non-negative and a zero one meaningless, so it is
        // read as `auto` rather than obeyed.
        ColumnWidth::Px(px) if px > 0.0 => Some(px),
        ColumnWidth::Px(_) => None,
    };
    // §3.4's *"floor((available + gap) / (width + gap))"*, at least one.
    let fits = |width: f64| -> usize {
        let step = width + gap;
        if step <= 0.0 {
            return 1;
        }
        let count = ((available + gap) / step).floor();
        if (1.0..1_000.0).contains(&count) {
            count as usize
        } else if count >= 1_000.0 {
            // A container a thousand columns wide is a stylesheet accident and
            // a work bomb. Ruling 2: it is capped rather than refused.
            1_000
        } else {
            1
        }
    };
    let count = match (stated, wanted) {
        (Some(count), None) => count,
        (None, Some(width)) => fits(width),
        (Some(count), Some(width)) => count.min(fits(width)),
        (None, None) => 1,
    };
    let count = count.max(1);
    let width = ((available - (count - 1) as f64 * gap) / count as f64).max(0.0);
    (count, width)
}

/// How high the columns of a container are, `css-multicol-1` §7.
#[derive(Clone, Copy, Debug)]
enum Filling {
    /// No higher than what is in them needs: `column-fill: balance`. Of a container
    /// that goes on over pages that is the last page's columns alone, and the others
    /// are as high as the page has room for.
    Balanced,
    /// Each to `left`, before there is anything in the next: `column-fill: auto`.
    ///
    /// What the first set of columns does not hold goes on in another under it, as it
    /// does where a page ends, and not in columns beside the container, which no page
    /// would show (§8.2's overflow columns). It is as high as is left of the height
    /// where that is more than a page, and else as `limit`.
    InTurn {
        /// The height that the container's box states, or the most that it may have.
        limit: f64,
        /// What of that is under what the container holds already.
        left: f64,
    },
}

impl Filling {
    /// What `style` says of the columns that are under `held` points of the container.
    fn of(style: &Consumed, held: f64) -> Filling {
        if style.column_fill == ColumnFill::Balance {
            return Filling::Balanced;
        }
        let least = crate::style::min_length(style.min_height, None);
        let most = crate::style::max_length(style.max_height, None);
        let limit = match definite_height(style).or(most) {
            Some(height) => crate::style::clamp_size(height, least, most),
            None => f64::INFINITY,
        };
        Filling::InTurn {
            limit,
            left: limit - held,
        }
    }

    /// The same of the columns that are `held` further down the container.
    fn under(self, held: f64) -> Filling {
        match self {
            Filling::Balanced => self,
            Filling::InTurn { limit, left } => Filling::InTurn {
                limit,
                left: left - held,
            },
        }
    }

    /// How high the columns may be of a set that has sets `held` high over it.
    fn height(self, held: f64) -> f64 {
        match self {
            Filling::Balanced => f64::INFINITY,
            Filling::InTurn { limit, left } if left - held <= EPSILON => limit,
            Filling::InTurn { left, .. } => left - held,
        }
    }
}

/// `css-align-3` §8.1: what `count` things cost in gaps.
///
/// A gap goes **between** two things and not after the last, so `n` of them
/// cost `n - 1` gaps and one of them costs none. Written once, because the
/// off-by-one is the whole of what this property gets wrong: five places need
/// the number and four of them would look right with `count * gap` on any
/// fixture where the container was wide enough to hide it.
fn gaps_between(count: usize, gap: f64) -> f64 {
    count.saturating_sub(1) as f64 * gap
}

/// §4's anonymous block container around a run of text.
fn anonymous_flex_item(parent: &ComputedStyle, run: Vec<BoxNode>) -> BoxNode {
    let mut style = ComputedStyle::inherit_from(parent);
    style.display = Display::Block;
    BoxNode {
        style,
        content: Content::Children(run),
        anchor: None,
        span: crate::CellSpan::ONE,
        marker: None,
    }
}

/// A box that is laid out as a formula has it, its baseline on the formula's.
/// Never inlined, for [`Builder::place_float`]'s reason.
#[inline(never)]
fn in_a_formula(style: &Consumed, atomic: Atomic) -> math::Boxed {
    let Atomic {
        items,
        blocks,
        placings,
        width,
        height,
        baseline,
    } = atomic;
    math::Boxed {
        width,
        ascent: baseline,
        descent: height - baseline,
        inline: InlineBox {
            items,
            blocks,
            placings,
            dy: -baseline,
            height,
            unit: TextRun {
                painted: false,
                generated: true,
                ..run_of(style, String::new(), width)
            },
        },
    }
}

/// A sub-flow as the one thing that a line or a formula has in it, `width` wide
/// with its margins ([`Builder::set_apart`]). Never inlined, for
/// [`Builder::place_float`]'s reason.
#[inline(never)]
fn one_thing(sub: Sublayout, style: &Consumed, width: f64) -> Atomic {
    // §10.8.1: *"the baseline of the last line box in the normal flow"*, and
    // the bottom margin edge where there is none, or where the box clips, whose
    // last line may be one that is not seen. The **last** and not the
    // first, which is the difference between a two-line inline-block sitting
    // on the line and hanging from it. An `inline-flex` is the other way
    // round: `css-flexbox-1` §8.5 gives a flex container its items' **first**
    // baseline set, whatever its `overflow`.
    let baseline = match (style.is_flex(), style.is_scroll_container()) {
        (true, _) => first_baseline(&sub),
        (false, false) => last_baseline(&sub),
        (false, true) => None,
    };
    let baseline = baseline.unwrap_or(sub.height);
    // A float inside an inline-block belongs to the inline-block's own
    // formatting context — §9.4.2 makes it one — so it is folded into the box
    // rather than escaping to the paragraph's.
    let mut items = sub.items;
    let mut blocks = sub.blocks;
    beyond::fold(
        sub.floats,
        (&mut items, &mut blocks),
        (0.0, 0.0),
        sub.height,
    );
    Atomic {
        items,
        blocks,
        placings: sub.placings,
        width,
        height: sub.height,
        baseline,
    }
}

/// The distance from a sub-flow's top to its **last** baseline.
///
/// CSS 2.2 §10.8.1's rule for an `inline-block`, and the last rather than the
/// first is the whole of it: a two-line inline-block aligned on its first
/// baseline **hangs** from the line it is on, with its second line below the
/// paragraph's, and every book that puts a two-line caption inline looks
/// broken in a way nothing names.
fn last_baseline(sub: &Sublayout) -> Option<f64> {
    last_line(&sub.items)
}

/// Where the baseline of the last line in `items` is.
fn last_line(items: &[Item]) -> Option<f64> {
    let mut found = None;
    for item in items {
        match &item.kind {
            ItemKind::Line(line) => found = Some(item.y + line.baseline),
            ItemKind::Rows(band) | ItemKind::FlexLine(band) | ItemKind::Columns(band) => {
                for inner in &band.items {
                    if let ItemKind::Line(line) = &inner.kind {
                        found = Some(item.y + inner.y + line.baseline);
                    }
                }
            }
            ItemKind::Beyond(beyond) => {
                let last = last_line(&beyond.flow.items);
                found = last.map(|baseline| item.y + baseline).or(found);
            }
            ItemKind::Margin(_) | ItemKind::Edge | ItemKind::Picture | ItemKind::Room { .. } => {}
        }
    }
    found
}

/// The distance from a sub-flow's top to its **first** baseline, `css-align-3`
/// §9.
///
/// `None` when there is no line box in it at all — a cell with nothing in it, an
/// item holding one empty box — and what that comes to is the caller's to say.
/// `css-flexbox-1` §8.3 answers by synthesising a baseline from the box's cross-end
/// edge, and the box's size is the caller's to know.
fn first_baseline(sub: &Sublayout) -> Option<f64> {
    first_line(&sub.items)
}

/// Where the baseline of the first line in `items` is, however many tables, flex
/// containers and columns that line is in.
fn first_line(items: &[Item]) -> Option<f64> {
    items.iter().find_map(|item| match &item.kind {
        ItemKind::Line(line) => Some(item.y + line.baseline),
        ItemKind::Rows(band) | ItemKind::FlexLine(band) | ItemKind::Columns(band) => {
            first_line(&band.items).map(|baseline| item.y + baseline)
        }
        ItemKind::Beyond(beyond) => {
            first_line(&beyond.flow.items).map(|baseline| item.y + baseline)
        }
        ItemKind::Margin(_) | ItemKind::Edge | ItemKind::Picture | ItemKind::Room { .. } => None,
    })
}

/// One flex item's sub-flow, moved into a line at the position §8 gave it.
///
/// The spacer is the same device the table band uses and is here for the same
/// reason: an item's background and border are its **box's**, which is the size
/// §9 gave it and not the extent its text happened to reach. A stretched item
/// holding one word would otherwise be painted one line tall inside a box three
/// lines tall.
///
/// `box_top` is the **border** box's top and `x`/`top` move the *margin* box,
/// which are two different edges and differ by the item's cross-start margin. A
/// build that used one for both paints every item that has a margin on it in
/// the wrong place.
///
/// The line is as high as `line`, if none of its items makes it higher.
fn place_flex_item(
    band: &mut Abreast,
    sub: Option<Sublayout>,
    (x, top): (f64, f64),
    (box_top, box_height): (f64, f64),
    line: f64,
) {
    let Some(Sublayout {
        items: mut inner,
        blocks: mut records,
        floats,
        placings: _,
        height: _,
    }) = sub
    else {
        return;
    };
    translate(&mut inner, &mut records, x, top);
    let spacer = band.items.len();
    band.items.push(Item {
        y: box_top,
        height: box_height,
        kind: ItemKind::Edge,
    });
    let base = band.items.len();
    let tail = inner.len() + items_of(&floats);
    for (index, mut record) in records.into_iter().enumerate() {
        if index == 0 {
            record.first = Some(spacer);
            record.last = spacer + 1;
            record.tail = tail;
        } else if let Some(first) = record.first {
            record.first = Some(first + base);
            record.last += base;
        }
        band.blocks.push(record);
    }
    band.items.append(&mut inner);
    // A float inside a flex item stays inside the line: §3 makes a flex item
    // establish a formatting context of its own.
    beyond::fold(floats, (&mut band.items, &mut band.blocks), (x, top), line);
}

/// How high a flex item has turned out to be with its margins.
fn height_of(laid: &Option<Sublayout>) -> f64 {
    laid.as_ref().map_or(0.0, |sub| sub.height)
}

/// How many items the floats of a cell or a flex item come to in the band it is in.
fn items_of(floats: &[FloatRecord]) -> usize {
    floats.iter().map(|float| float.items.len()).sum()
}

/// §17.2.1 rule 9's anonymous table, around a run of misparented boxes.
fn anonymous_table(parent: &ComputedStyle, run: &[&BoxNode]) -> BoxNode {
    let mut style = ComputedStyle::inherit_from(parent);
    style.display = Display::Table;
    BoxNode {
        style,
        content: Content::Children(run.iter().map(|node| (*node).clone()).collect()),
        anchor: None,
        span: crate::CellSpan::ONE,
        marker: None,
    }
}

/// CSS 2.2 §9.4.3's offset, applied to the **ink** and not to the flow.
///
/// [`translate`]'s twin, and the difference is the whole of §9.4.3: that one
/// moves an item, this one moves what an item draws. A relatively positioned
/// box keeps its place in the column — so the page cutter still sees a `y` that
/// never goes backwards — and every run and every decoration inside it is drawn
/// somewhere else.
///
/// A run's `y` is already §10.8.1's shift from its line's baseline, so the two
/// offsets add: a `vertical-align: super` inside a `position: relative` span is
/// raised twice, by two different rules, and that is right.
fn shift(items: &mut [Item], dx: f64, dy: f64) {
    for item in items {
        match &mut item.kind {
            ItemKind::Line(line) => {
                for run in &mut line.runs {
                    run.x += dx;
                    run.y += dy;
                }
                for placed in &mut line.boxes {
                    translate(&mut placed.items, &mut placed.blocks, dx, 0.0);
                    placed.dy += dy;
                    placed.unit.x += dx;
                    placed.unit.y += dy;
                }
                if let Some(formula) = &mut line.math {
                    formula.shift(dx, dy);
                }
            }
            ItemKind::Rows(band) | ItemKind::FlexLine(band) | ItemKind::Columns(band) => {
                shift(&mut band.items, dx, dy);
                for record in &mut band.blocks {
                    record.x += dx;
                    record.dy += dy;
                }
            }
            ItemKind::Beyond(beyond) => beyond.shift(dx, dy),
            ItemKind::Margin(_) | ItemKind::Edge | ItemKind::Picture | ItemKind::Room { .. } => {}
        }
    }
}

/// Moves a finished sub-flow to where its float was placed.
///
/// A run's `y` is not touched because a run has not got one yet: it is written
/// at pagination out of its line box's position, so moving the item moves the
/// text with it.
pub(crate) fn translate(items: &mut [Item], blocks: &mut [BlockRecord], dx: f64, dy: f64) {
    for item in items {
        item.y += dy;
        match &mut item.kind {
            ItemKind::Line(line) => {
                for run in &mut line.runs {
                    run.x += dx;
                }
                for placed in &mut line.boxes {
                    translate(&mut placed.items, &mut placed.blocks, dx, 0.0);
                    placed.unit.x += dx;
                }
                if let Some(formula) = &mut line.math {
                    formula.shift(dx, 0.0);
                }
            }
            // A band's items are already relative to the band, so only the
            // horizontal half of the move reaches inside it. A build that
            // passed `dy` down as well would move a table inside a float twice.
            ItemKind::Rows(band) | ItemKind::FlexLine(band) | ItemKind::Columns(band) => {
                translate(&mut band.items, &mut band.blocks, dx, 0.0);
            }
            ItemKind::Beyond(beyond) => beyond.translate(dx),
            ItemKind::Margin(_) | ItemKind::Edge | ItemKind::Picture | ItemKind::Room { .. } => {}
        }
    }
    for block in blocks {
        block.x += dx;
    }
}

/// Every reading-order stamp in some items ([`TextRun::order`]).
fn each_order(items: &mut [Item], visit: &mut dyn FnMut(&mut usize)) {
    for item in items {
        match &mut item.kind {
            ItemKind::Line(line) => {
                for run in &mut line.runs {
                    visit(&mut run.order);
                }
                for placed in &mut line.boxes {
                    visit(&mut placed.unit.order);
                    each_order(&mut placed.items, visit);
                }
            }
            ItemKind::Rows(band) | ItemKind::FlexLine(band) | ItemKind::Columns(band) => {
                each_order(&mut band.items, visit);
            }
            ItemKind::Beyond(beyond) => beyond.each_order(visit),
            ItemKind::Margin(_) | ItemKind::Edge | ItemKind::Picture | ItemKind::Room { .. } => {}
        }
    }
}

impl InlineBox {
    /// Every reading-order stamp in it, which its own is not one of.
    fn each_order(&mut self, visit: &mut dyn FnMut(&mut usize)) {
        each_order(&mut self.items, visit);
        for placing in &mut self.placings {
            placing.each_order(visit);
        }
    }
}

/// Takes what is out of the flow in the boxes of a line out of them, for the flow that the
/// line is in ([`InlineBox::placings`]): with where each box is, its left edge and its top
/// below the line's baseline.
fn waiting_in(boxes: &mut [InlineBox]) -> Vec<(Vec<Placing>, (f64, f64))> {
    let held = boxes
        .iter_mut()
        .filter(|placed| !placed.placings.is_empty());
    held.map(|placed| {
        let placings = std::mem::take(&mut placed.placings);
        (placings, (placed.unit.x, placed.dy))
    })
    .collect()
}

/// Moves the stamps of what a box that is laid out by itself holds to the ones that follow
/// `after`, and returns how many that is.
pub(crate) fn restamp(placed: &mut InlineBox, after: usize) -> usize {
    let (mut first, mut last) = (usize::MAX, 0);
    placed.each_order(&mut |order| {
        first = first.min(*order);
        last = last.max(*order);
    });
    if first > last {
        return 0;
    }
    placed.each_order(&mut |order| *order = *order - first + after + 1);
    last - first + 1
}

/// The line that an element's own style draws with its text, on the text's baseline and as its
/// letters have it: that of what no other box's lines go with.
pub(crate) fn own_decoration(style: &Consumed) -> Arc<[Decoration]> {
    match style.text_decoration {
        TextDecoration::None => Arc::default(),
        line => Arc::new([Decoration {
            line,
            color: style.color,
            font_size: style.font_size,
            y: 0.0,
        }]),
    }
}

/// A run of `text`, `width` wide, in an element's style: at nought, on its
/// baseline, in no paragraph, and no element's, with no line drawn with it.
pub(crate) fn run_of(style: &Consumed, text: String, width: f64) -> TextRun {
    TextRun {
        x: 0.0,
        y: 0.0,
        rise: 0.0,
        width,
        text,
        font_size: style.font_size,
        families: style.families.clone(),
        weight: style.font_weight,
        style: style.font_style,
        variant: style.font_variant,
        kerning: style.font_kerning,
        features: style.font_features.clone(),
        variations: style.font_variations.clone(),
        optical_sizing: style.font_optical_sizing,
        language: style.language.clone(),
        paragraph_rtl: None,
        paragraph: 0,
        embeddings: Arc::default(),
        bidi_level: None,
        bidi_gap: None,
        bidi_line_rtl: false,
        hyphenated: false,
        color: style.color,
        decorations: Arc::default(),
        painted: style.visible,
        letter_spacing: style.letter_spacing,
        word_spacing: style.word_spacing,
        justified: None,
        generated: false,
        anchor: None,
        order: 0,
        math: None,
    }
}

/// How many spaces `text` holds, U+0020 alone: what a justified line's slack
/// is spread over, and `word-spacing` added at.
fn spaces_in(text: &str) -> usize {
    text.chars().filter(|c| *c == ' ').count()
}

/// Whether a run under `justify` is offered a justified line's slack for its
/// shaper to take by changing its glyphs ([`Shaper::justify`]):
/// `inter-character`'s, and with the `auto-elongation` feature `auto`'s too,
/// the provider deciding whether the run joins (`docs/design/shaping.md`,
/// *The price of the default*). Off, `auto` is justified over its spaces, as
/// H-143 rules.
const fn offers_its_glyphs(justify: TextJustify) -> bool {
    match justify {
        TextJustify::InterCharacter => true,
        TextJustify::Auto => cfg!(feature = "auto-elongation"),
        TextJustify::None | TextJustify::InterWord => false,
    }
}

/// U+00AD SOFT HYPHEN: a place a word may break, invisible unless it does
/// (`css-text-3` §5.4).
pub(crate) const SOFT_HYPHEN: char = '\u{AD}';

/// What a line that breaks at a soft hyphen ends in: U+002D, the hyphen every
/// face has — the standard 14 have no U+2010 — and the one a reader joining
/// hyphenated words already looks for.
pub(crate) const HYPHEN: char = '-';

/// Whether a line ends after a character whatever comes after it: UAX #14's classes BK, CR,
/// LF and NL.
fn breaks_lines(c: char) -> bool {
    matches!(c, '\n'..='\r' | '\u{85}' | '\u{2028}' | '\u{2029}')
}

/// Whether `c` is a paragraph separator, `Bidi_Class` `B`: what ends a bidi
/// paragraph inside a block (`css-writing-modes-3` §2.4) and stops UAX #9's
/// P2.
///
/// The seven characters of `DerivedBidiClass.txt`'s `B`, written out because
/// this crate has no `Bidi_Class` table ([`Metrics::first_strong`] says why)
/// and the class is closed and small. Four of them are also UAX #14 forced
/// breaks — LF, CR, NEL and U+2029 — and the other three forced breaks are
/// not separators: U+000B is `S`, U+000C and U+2028 LINE SEPARATOR `WS`.
/// U+001C to U+001E are separators that are not forced breaks; one ends the
/// scan for a paragraph's direction, as P2 says, but no line is cut there,
/// so the text after it stays in the layout's paragraph until the next
/// forced break that is a separator, where P1 would start one. They are C0
/// controls XML 1.0 does not admit, so only markup read as HTML holds one.
fn separates_paragraphs(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{1C}'..='\u{1E}' | '\u{85}' | '\u{2029}')
}

/// Where the soft hyphen just before byte `at` of `content` is, if one is.
fn soft_hyphen_before(content: &str, at: usize) -> Option<usize> {
    content
        .get(..at)
        .filter(|before| before.ends_with(SOFT_HYPHEN))
        .map(|_| at - SOFT_HYPHEN.len_utf8())
}

/// Whether a line that ends at byte `at` ends in a hyphen (`css-text-3`
/// §5.3): it ends just after a soft hyphen whose element's `hyphens` is not
/// `none`, or at a point `hyphens: auto` found (`automatic`, sorted).
///
/// The one test every question about a line-end hyphen asks — which soft
/// hyphens are break opportunities, which breaks reserve a hyphen's width,
/// which line ends draw one — so that a break that reaches a soft hyphen
/// another way, `overflow-wrap`'s break inside a word, cannot show one `none`
/// forbids (review of lane 8C), and a soft hyphen's break and an automatic
/// point are one path from here on.
fn ends_in_hyphen(
    content: &str,
    spans: &[(usize, usize, usize)],
    pieces: &[Piece],
    automatic: &[usize],
    at: usize,
) -> bool {
    if automatic.binary_search(&at).is_ok() {
        return true;
    }
    soft_hyphen_before(content, at).is_some_and(|shy| {
        piece_at(spans, shy).is_none_or(|p| {
            pieces
                .get(p)
                .is_none_or(|piece| piece.style.hyphens != Hyphens::None)
        })
    })
}

/// A word `hyphens: auto` asks a table about: its byte range in the
/// context's text, and the table.
type Word = (usize, usize, &'static Dictionary);

/// The words of a context's text that a table is asked about
/// (`docs/design/hyphenation.md`), given each piece's table.
///
/// A word starts at a character of a piece that has a table and runs while
/// its characters are that table's letters, or letters, numbers or combining
/// marks of any alphabet, or soft hyphens — across inline boxes, which §5.3
/// says do not bound a word. The first other character ends it. A word that
/// holds a soft hyphen is left out: §5.3 sets such a word at its soft hyphens
/// alone.
fn words(
    content: &str,
    spans: &[(usize, usize, usize)],
    tables: &[Option<&'static Dictionary>],
) -> Vec<Word> {
    let mut out = Vec::new();
    // The word open so far: where it starts, its table, and whether it holds
    // a soft hyphen.
    let mut open: Option<(usize, &'static Dictionary, bool)> = None;
    // The spans are in order and disjoint, so the piece of each character in
    // turn is found by moving forward.
    let mut cursor = 0usize;
    for (at, c) in content.char_indices() {
        if let Some((start, table, softly)) = open {
            if c == SOFT_HYPHEN {
                open = Some((start, table, true));
                continue;
            }
            if table.knows(c) || word_character(c) {
                continue;
            }
            if !softly {
                out.push((start, at, table));
            }
            open = None;
        }
        while spans.get(cursor).is_some_and(|&(_, end, _)| end <= at) {
            cursor += 1;
        }
        let table = spans
            .get(cursor)
            .filter(|&&(start, _, _)| start <= at)
            .and_then(|&(_, _, piece)| tables.get(piece).copied().flatten());
        if let Some(table) = table {
            if table.knows(c) || word_character(c) {
                open = Some((at, table, false));
            }
        }
    }
    if let Some((start, table, false)) = open {
        out.push((start, content.len(), table));
    }
    out
}

/// A character of a word whatever its alphabet: General_Category L or N, or
/// a combining mark.
fn word_character(c: char) -> bool {
    unicode::is_letter_or_number(c) || unicode::is_combining(c)
}

/// The box that what is gathered next is in: the innermost of the open ones, or the block
/// `container`.
fn around<'a>(
    opened: &'a [(usize, Box<Consumed>, OpenInline)],
    container: Around<'a>,
) -> Around<'a> {
    match opened.last() {
        Some((_, style, open)) => Around {
            style,
            level: open.level,
            enclosing: &open.enclosing,
        },
        None => container,
    }
}

/// The level an inline box opens round its content, from its `unicode-bidi`
/// and `direction` (`css-writing-modes-3` §2.4.2's table).
fn embedding_of(style: &Consumed, anchor: Option<u32>) -> Option<Embedding> {
    let kind = match style.unicode_bidi {
        UnicodeBidi::Normal => return None,
        UnicodeBidi::Embed => EmbeddingKind::Embed,
        UnicodeBidi::Isolate => EmbeddingKind::Isolate,
        UnicodeBidi::Plaintext => EmbeddingKind::FirstStrong,
    };
    Some(Embedding {
        kind,
        rtl: style.direction == Direction::Rtl,
        anchor,
    })
}

/// The text either side of `slice` — part of span `at` — on a line that
/// covers `line`, as a shaper sees it ([`ShapingContext`]).
///
/// The rule is the painter's, because a run measured in one context and drawn
/// in another is the two-paths failure [`crate::metrics::Shaper`] warns
/// about: a context is a **painted** neighbour of **text** on **the same
/// line**. An atomic box, generated content (a marker, `::before`) and text
/// that is laid out and not drawn (`visibility: hidden`) are no one's
/// context and take none, and a line's edges stop it. Inside one span the
/// rest of the span is the context — a slice between two break
/// opportunities is part of a run the painter shapes whole. Empty spans are
/// passed over, since they draw nothing to stand between two runs.
///
/// Whether a neighbour that qualifies is in the same **face** — the other
/// half of the painter's rule — is the provider's to decide, which is why each
/// side carries its own [`FontRequest`].
///
/// A neighbour is handed over as its near [`CONTEXT_BYTES`] and no more —
/// the last bytes of what comes before, the first of what comes after — so
/// that what a provider does with it costs the same on a line of any length
/// (review of lane 8C).
fn context_of<'p>(
    content: &'p str,
    spans: &[(usize, usize, usize)],
    pieces: &'p [Piece],
    at: usize,
    slice: core::ops::Range<usize>,
    line: core::ops::Range<usize>,
) -> ShapingContext<'p> {
    let text_of = |index: usize| {
        pieces
            .get(index)
            .filter(|piece| piece.atomic.is_none() && !piece.generated && piece.style.visible)
    };
    let Some(&(start, end, own)) = spans.get(at) else {
        return ShapingContext::NONE;
    };
    let Some(piece) = text_of(own) else {
        return ShapingContext::NONE;
    };
    let neighbour = |from: usize, to: usize, piece: &'p Piece| {
        (from < to)
            .then(|| content.get(from..to))
            .flatten()
            .map(|text| Neighbour {
                text,
                font: piece.style.font(),
            })
    };
    // Only the near end of either, [`CONTEXT_BYTES`] of it cut back to a
    // character boundary: before a slice the neighbour is the line so far,
    // and the slice is measured at every break opportunity.
    let before_of = |from: usize, to: usize, piece: &'p Piece| {
        let mut from = from.max(to.saturating_sub(CONTEXT_BYTES));
        while from < to && !content.is_char_boundary(from) {
            from += 1;
        }
        neighbour(from, to, piece)
    };
    let after_of = |from: usize, to: usize, piece: &'p Piece| {
        let mut to = to.min(from.saturating_add(CONTEXT_BYTES));
        while to > from && !content.is_char_boundary(to) {
            to -= 1;
        }
        neighbour(from, to, piece)
    };
    let before = if slice.start > start {
        before_of(start.max(line.start), slice.start, piece)
    } else {
        spans[..at]
            .iter()
            .rev()
            .find(|(s, e, _)| s < e)
            .and_then(|&(s, e, index)| before_of(s.max(line.start), e, text_of(index)?))
    };
    let after = if slice.end < end {
        after_of(slice.end, end.min(line.end), piece)
    } else {
        spans
            .get(at + 1..)
            .unwrap_or(&[])
            .iter()
            .find(|(s, e, _)| s < e)
            .and_then(|&(s, e, index)| after_of(s, e.min(line.end), text_of(index)?))
    };
    ShapingContext { before, after }
}

#[cfg(test)]
thread_local! {
    /// [`look_at_span`]'s count, on this thread.
    pub(crate) static SPANS_LOOKED: core::cell::Cell<usize> =
        const { core::cell::Cell::new(0) };
}

/// One span of a formatting context looked at by [`Builder::measure`] or
/// [`Builder::line`] — the two walks over a context's spans made once for
/// every break opportunity and every line. Counted only under `cfg(test)`,
/// where a test holds a paragraph's total to a small multiple of its pieces,
/// so that a walk over every span put back **fails** rather than runs
/// slowly. Everywhere else it is nothing.
#[inline]
fn look_at_span() {
    #[cfg(test)]
    SPANS_LOOKED.with(|looked| looked.set(looked.get().saturating_add(1)));
}

/// Which piece a byte offset belongs to.
///
/// A binary search rather than a scan, and for the same reason the line
/// filler carries a cursor: this is called once per break opportunity, so a
/// linear scan makes a paragraph of a thousand `<em>`s cost
/// `O(pieces x characters)`. The spans are built in document order and are
/// disjoint, so the search is sound by construction.
fn piece_at(spans: &[(usize, usize, usize)], at: usize) -> Option<usize> {
    let found = spans.binary_search_by(|(start, end, _)| {
        if at < *start {
            std::cmp::Ordering::Greater
        } else if at >= *end {
            std::cmp::Ordering::Less
        } else {
            std::cmp::Ordering::Equal
        }
    });
    found.ok().map(|index| spans[index].2)
}

/// A list marker's text, CSS 2.2 §12.5, for a caller with no counters.
///
/// `css-counter-styles-3` §6's predefined styles, from the one place this
/// workspace formats them, [`tinker_pdf_css::counter::marker_text`], so a
/// marker this crate counts and one a cascade counted cannot be drawn two ways.
#[must_use]
pub fn marker_text(kind: ListStyleType, ordinal: usize) -> String {
    tinker_pdf_css::counter::marker_text(kind, i64::try_from(ordinal).unwrap_or(i64::MAX))
}

/// A list item's marker text: the caller's, where it counted one, and this
/// crate's own sibling count where it did not. See [`BoxNode::marker`].
fn marker_of(node: &BoxNode, style: &Consumed, ordinal: usize) -> String {
    match &node.marker {
        Some(text) => text.clone(),
        None => marker_text(style.list_style_type, ordinal + 1),
    }
}
