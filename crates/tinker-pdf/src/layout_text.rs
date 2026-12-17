//! Layout-preserving plain text: [`Page::layout_text`]
//! (`docs/design/layout-text.md`, ROADMAP row FT-19).
//!
//! The grid is `tinker_pdf_content::layout_text::grid`'s — rows from
//! baselines, columns from origins, the pitch, the width a character takes,
//! collisions and the caps. What is here is the page the grid is laid over
//! and the order each row's segments are written in, which needs
//! `tinker-pdf-shape`'s UAX #9 and so is the facade's.
//!
//! # The page
//!
//! [`LayoutMode::Grid`] reads [`Page::text_with`] with the caller's
//! [`TextOptions`], each character in its em box whatever
//! [`TextOptions::boxes`] asks: the grid places a character by its origin and
//! reads no box but the em box, whose advance is the pitch, so a box option
//! moves no column. [`LayoutMode::Raw`] reads the page with
//! [`TextOptions::content_order`] set and writes each line's text on a line of
//! its own, in the page's line order, with no grid: the order the content
//! stream drew, named.
//!
//! # A segment's order
//!
//! Ruling 14 binds every output that reads `Page::text`, so a row holds each
//! line in the order the page's text reads it. A segment of a line laid out
//! along its row is taken along the line's own baseline: from its left end,
//! or from its right end where the line is turned a half turn. Where its
//! cells hold a right-to-left character it is then written in the order
//! `tinker_pdf_shape::bidi::logical_order` gives them in the direction ruling
//! 14 read the line in ([`TextLine::rtl`]) — the order whose UAX #9 drawing is
//! the segment as it stands — so a reader that draws the row shows the words
//! in their columns, and the segment's characters read in the order
//! `Page::text` reads them. A segment of a line laid out down a column, which
//! UAX #9 does not describe, and every segment of a page read with
//! [`TextOptions::content_order`], the opt-out from ruling 14, is written as
//! its cells stand.

use tinker_pdf_content::layout_text::{grid, GridOptions, GridSegment};
use tinker_pdf_content::{CharBoxes, TextLine};
use tinker_pdf_shape::bidi::{logical_order, BaseDirection};

use crate::text_order::right_to_left;
use crate::{Page, TextOptions};

/// Which text [`Page::layout_text`] writes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LayoutMode {
    /// The page as a grid of fixed-width cells: each line's characters in
    /// the columns their origins fall in, each line in the row its baseline
    /// falls in, the gaps spaces.
    #[default]
    Grid,
    /// The order the content stream drew: each line's text on a line of its
    /// own, in the page's line order, as [`Page::text_with`] with
    /// [`TextOptions::content_order`] reads it, with no grid.
    Raw,
}

/// How [`Page::layout_text`] lays a page out (`docs/design/layout-text.md`).
///
/// `Default` is the grid, the page read as [`Page::text`] reads it, the pitch
/// and the leading computed from the page.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LayoutOptions {
    /// The grid, or the stream's order.
    pub mode: LayoutMode,
    /// How the page's text is read. The grid reads each character in its em
    /// box whatever [`TextOptions::boxes`] says, and the raw mode in the
    /// content stream's order whatever [`TextOptions::content_order`] says.
    pub text: TextOptions,
    /// A column's width in points, or `None` for the median em-box advance
    /// of the page's characters that are not white space on lines within
    /// five degrees of the page's x axis. A value that is not a finite
    /// positive number is `None`, and a pitch is at least one point.
    pub pitch: Option<f64>,
    /// A row's height in points, or `None` for the median distance between
    /// consecutive baselines of one block on the x axis, or 1.2 times the
    /// median size where no block has two. A value that is not a finite
    /// positive number is `None`, and a leading is at least one point.
    pub leading: Option<f64>,
}

/// A page's layout text: its bytes and what laying it out had to do.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct LayoutText {
    /// The text in UTF-8, each row ended by a line feed.
    pub bytes: Vec<u8>,
    /// What the layout could not write exactly.
    pub warnings: Vec<LayoutWarning>,
}

/// Something [`Page::layout_text`] could not write exactly (ruling 10).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum LayoutWarning {
    /// A gap that would have carried a row past
    /// [`MAX_LAYOUT_COLUMNS`](crate::MAX_LAYOUT_COLUMNS) columns was written
    /// as one space, or one that would have carried the page past
    /// [`MAX_LAYOUT_ROWS`](crate::MAX_LAYOUT_ROWS) rows as one blank line.
    Compressed {
        /// The page, from 0.
        page: u32,
    },
}

impl Page {
    /// The page's text laid out as `options` asks (`docs/design/layout-text.md`):
    /// by default a grid of fixed-width cells whose columns and tables line up
    /// again in a monospace face, each row ended by a line feed, or the order
    /// the content stream drew ([`LayoutMode::Raw`]).
    ///
    /// The grid reads [`Page::text_with`]; a row holds each line in the order
    /// the page's text reads it (ruling 14), a right-to-left line's segment in
    /// logical order (see the module documentation of `layout_text`). A page
    /// with no text is no bytes. A gap past the caps is written short and
    /// named, [`LayoutWarning::Compressed`].
    #[must_use]
    pub fn layout_text(&self, options: &LayoutOptions) -> LayoutText {
        let mut out = LayoutText::default();
        match options.mode {
            LayoutMode::Raw => {
                let page = self.text_with(&TextOptions {
                    content_order: true,
                    ..options.text
                });
                for line in page.lines() {
                    out.bytes.extend_from_slice(line.text.as_bytes());
                    out.bytes.push(b'\n');
                }
            }
            LayoutMode::Grid => {
                let page = self.text_with(&TextOptions {
                    boxes: CharBoxes::EmBox,
                    ..options.text
                });
                let laid = grid(
                    &page,
                    &GridOptions {
                        pitch: options.pitch,
                        leading: options.leading,
                    },
                );
                let lines = page.lines();
                let as_drawn = options.text.content_order;
                for row in &laid.rows {
                    let text = row.text_ordered(|segment| {
                        if as_drawn {
                            None
                        } else {
                            reading_order(segment, &lines)
                        }
                    });
                    out.bytes.extend_from_slice(text.as_bytes());
                    out.bytes.push(b'\n');
                }
                if laid.compressed {
                    out.warnings
                        .push(LayoutWarning::Compressed { page: self.index() });
                }
            }
        }
        out
    }
}

/// The order a segment's units are written in, as the module documentation
/// states, or `None` to write them as they stand.
fn reading_order(segment: &GridSegment, lines: &[&TextLine]) -> Option<Vec<usize>> {
    if segment.vertical {
        return None;
    }
    let first = segment.lines.first().and_then(|&at| lines.get(at))?;
    let mut order: Vec<usize> = (0..segment.units.len()).collect();
    if segment.leftward {
        order.reverse();
    }
    let holds_rtl = segment
        .units
        .iter()
        .any(|unit| unit.chars().any(right_to_left));
    if holds_rtl {
        let drawn: Vec<&str> = order
            .iter()
            .filter_map(|&at| segment.units.get(at).map(String::as_str))
            .collect();
        let direction = if first.rtl {
            BaseDirection::RightToLeft
        } else {
            BaseDirection::LeftToRight
        };
        order = logical_order(&drawn, direction)
            .into_iter()
            .filter_map(|at| order.get(at).copied())
            .collect();
    }
    (segment.leftward || holds_rtl).then_some(order)
}
