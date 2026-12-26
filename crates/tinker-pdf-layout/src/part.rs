//! A table laid out a part at a time.
//!
//! [`layout`](crate::layout) takes a whole box tree and gives every page of it, so
//! what it holds is all the rows of a table. A caller whose rows come one after the
//! other and whose pages go out as they are made lays the table out **in parts**
//! instead: each is an ordinary tree, of everything but the rows that are on the pages
//! that are done, and [`layout_part`] says which of its pages the rest of the table can
//! change nothing of, and which rows the next part has to have ([`Mark::row`]).
//!
//! The pages are those that the whole tree has, to the last bit. So the same code
//! lays both out, and an ordinary layout is the one part of a table that has all its
//! rows. What a part cannot find in its own tree is in the [`Mark`] that the one before
//! it left: where the rows that it begins with are, down the column and in the reading
//! order; how wide the columns are; what borders the header and the footer have, which
//! are against the first row; how much of what floats or is positioned is drawn.
//!
//! **What would have to be known of the rows to come is refused by name**
//! ([`NotInParts`]), in the first part or in a later one but whatever the parts are: it
//! is what the document says that is refused, and not where a part was cut.

use std::collections::BTreeMap;
use std::ops::Range;

use crate::flow::{self, Collapsed};
use crate::fragment::{self, FloatCursor, Passed};
use crate::metrics::Metrics;
use crate::{BoxNode, Budget, Layout, Limits, Options, Refusal, Warning};

/// Which part of a table a tree holds.
///
/// The tree has everything of the document but rows of the table's body: those that
/// earlier parts are done with, and while it `goes_on` those that are to come, with
/// what is after the table. Its row groups are in the order they are drawn in: the
/// header, the bodies and the footer.
#[derive(Clone, Debug)]
pub struct Part<'a> {
    /// The table's box, by its [`BoxNode::anchor`].
    pub table: u32,
    /// The [`BoxNode::anchor`]s of the rows of its body in the tree, and of nothing
    /// in the header, the footer or round the table.
    pub rows: Range<u32>,
    /// What the part before this one left; nothing for the first.
    pub from: Option<&'a Mark>,
    /// Whether rows may come after those of the tree. The last part has all the rows
    /// that are left and what is after the table.
    pub goes_on: bool,
}

/// One part of a table, laid out.
#[derive(Clone, Debug)]
pub struct Laid {
    /// The pages, and what was not honoured of those that are done and of the rows
    /// that are.
    ///
    /// [`Laid::whole`] says which of the pages are the document's. A page before them
    /// has what of the tree is on the pages of earlier parts, and one after them what
    /// is on later ones, each with its text, its pictures and its clips alone and
    /// nowhere in particular: a paragraph that a page cuts is resolved over the whole of
    /// its text ([`crate::TextRun::paragraph`]), a picture reads where the text of the
    /// element round it does, and a box that clips on one page has nothing on one that
    /// it has no clip on ([`crate::ClipFragment`]).
    pub layout: Layout,
    /// The pages that are done.
    pub whole: Range<usize>,
    /// Where the next part goes on, which is where this one did if none of its pages is
    /// done. Nothing after the last part, and before a page of the first is done.
    pub mark: Option<Mark>,
}

/// Where a table that is laid out in parts goes on: what the pages that are done leave
/// for the next part.
#[derive(Clone, Debug)]
pub struct Mark {
    /// [`Mark::row`].
    pub(crate) row: u32,
    /// How wide each of the table's columns is.
    pub(crate) columns: Vec<f64>,
    /// The collapsed borders of the header's cells and of those of a footer that other
    /// pages have again, which are against the first row of the body.
    pub(crate) borders: [Vec<Collapsed>; 2],
    /// Where the floats end that the table is under.
    pub(crate) under: Option<f64>,
    /// Where the bands of rows are, from that of [`Mark::row`] on.
    pub(crate) bands: Vec<Band>,
    /// Whether a page that is done has the cell that a clamped `rowspan` was told of
    /// for.
    pub(crate) clamped: bool,
    /// Where the next page begins.
    pub(crate) next: Next,
    /// How far down the column the pages reach that are done.
    pub(crate) reach: f64,
    /// How much of each float of the column is drawn.
    pub(crate) floats: Vec<FloatCursor>,
    /// How much is drawn of what is positioned and has been begun: each box by its
    /// number in the reading order, and by which of that number it is.
    pub(crate) placed: Vec<((usize, usize), FloatCursor)>,
    /// How far what goes on beside the column has got, and beside what is in it: the
    /// content of each box past its height, by the box's number in the reading order.
    pub(crate) beside: BTreeMap<flow::Name, Passed>,
    /// Where the pages begin that have what is before the table's rows, where a box on
    /// every page stands on one of them.
    pub(crate) tops: Vec<f64>,
}

impl Mark {
    /// The [`BoxNode::anchor`] of the first row that the next part has to have: every
    /// row of the body before it is done.
    #[must_use]
    pub fn row(&self) -> u32 {
        self.row
    }
}

/// A band of rows of a table's body: the rows that a cell spans, or one.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Band {
    /// The anchor of the first of them.
    pub row: u32,
    /// How far down the column the spacing over it begins.
    pub y: f64,
    /// How high the rows are that the table has over it, each with the spacing under it.
    pub top: f64,
    /// The last number in the reading order before what is in it.
    pub order: usize,
    /// Whether there is something in it, where that has to do with the borders of the
    /// others: a cell, or a height.
    pub solid: bool,
    /// Whether a cell in it spans more rows than its group has.
    pub clamped: bool,
    /// What was not honoured in it.
    pub warnings: Vec<(Warning, usize)>,
}

/// Where a page begins, in the items of a part's column.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Next {
    /// At an item before the rows of the body, and how much of it is on an earlier
    /// page.
    Before(usize, f64),
    /// At one of the items of the rows that are kept, counted from the first of them.
    Rows(usize, f64),
}

/// Why a table cannot be laid out a part at a time ([`Refusal::NotInParts`]). Each
/// names the box that it is about by its [`BoxNode::anchor`], where that has one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum NotInParts {
    /// The table is not a block in the page's own column, or its groups are not in the
    /// order they are drawn in: it floats, is positioned, is in columns or in a flex
    /// container, or is not displayed as a table at all.
    Table,
    /// A row that is given is not displayed as one of the table's body, or one that is
    /// not given is.
    Row(Option<u32>),
    /// A row has cells in more columns than the header, the footer and the first row
    /// make, whose widths are on the pages that are done.
    Columns {
        /// The row.
        row: Option<u32>,
        /// How many columns there are.
        columns: usize,
    },
    /// A box out of the flow in a row, in the footer or after the table is on a page
    /// before the one that it is written on, or on every page, or stands against a box
    /// that is not in its own cell.
    Positioned(Option<u32>),
    /// A box is placed or sized by how high a box is that the table is in, which no
    /// style states; or the rows go on past a height that a style does state of one, whose
    /// edge or what is after it is on a page that is done by then.
    Height(Option<u32>),
    /// The table is in a box that clips what is beyond its edges: whether there is
    /// anything to clip, which the pages that are done show, turns on every row.
    Clipped,
}

impl std::fmt::Display for NotInParts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NotInParts::Table => f.write_str("it is not a block in the column of the page"),
            NotInParts::Row(_) => f.write_str("a row is not displayed as one of its body"),
            NotInParts::Columns { columns, .. } => {
                write!(
                    f,
                    "a row has cells past the {columns} columns that there are"
                )
            }
            NotInParts::Positioned(_) => f.write_str(
                "a box out of the flow may be on a page before the one that it is written on",
            ),
            NotInParts::Height(_) => f.write_str(
                "what is on a page before the last rows turns on how high the box is that \
                 the table is in",
            ),
            NotInParts::Clipped => {
                f.write_str("it is in a box that clips what is beyond its edges")
            }
        }
    }
}

/// Lays out one part of a table, against a budget shared by all of them.
///
/// # Errors
/// Any [`Refusal`]: a cap, a page box with no usable area, or [`Refusal::NotInParts`].
pub fn layout_part<M: Metrics>(
    root: &BoxNode,
    metrics: &M,
    options: &Options,
    limits: &Limits,
    budget: &mut Budget,
    part: &Part<'_>,
) -> Result<Laid, Refusal> {
    crate::usable(options)?;
    let flow = flow::build(root, metrics, options, limits, budget, Some(part))?;
    fragment::part(flow, options, limits, budget, part)
}

/// Puts what the parts of a table `told` of, one after the other, into the order that the
/// [`Layout::warnings`] of a whole tree have: first what laying out its boxes met, by name,
/// and then what making its pages did, as each was met.
pub fn in_order(told: &mut [(Warning, usize)]) {
    let of_pages = |warning: &Warning| {
        matches!(
            warning,
            Warning::FloatBrokenAcrossPages
                | Warning::BreakForcedPastTheRules
                | Warning::TableRowTallerThanPage
                | Warning::FlexLineTallerThanPage
                | Warning::ColumnTallerThanPage
                | Warning::TableHeaderNotRepeated
        )
    };
    crate::sort::by_key(told, |(warning, _)| match of_pages(warning) {
        true => (true, String::new()),
        false => (false, format!("{warning:?}")),
    });
}
