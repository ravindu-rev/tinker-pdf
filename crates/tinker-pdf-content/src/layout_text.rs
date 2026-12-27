//! Layout-preserving plain text: a page laid out as a grid of fixed-width
//! cells, so that its columns and tables line up again when the text is
//! shown in a monospace face (`docs/design/layout-text.md`, ROADMAP row
//! FT-19).
//!
//! [`grid`] is the picture and orders nothing. Each character stands in the
//! cell its origin falls in, and a row's cells are handed over as the
//! segments its lines fill, each as its cells stand from left to right. The
//! facade's `Page::layout_text` writes a right-to-left line's segment in
//! logical order (ruling 14), so this crate keeps no edge to
//! `tinker-pdf-shape`.
//!
//! # The rules
//!
//! - **Axes.** A line is on the x axis where its direction — from its first
//!   character's origin to its last's, or, where those coincide, along the
//!   first character's em box that has a direction — leans less than five
//!   degrees from the page's x axis, on the y axis where it leans less than
//!   five degrees from the y axis, and diagonal otherwise. The test is
//!   `|dy| ≤ T·|dx|` with `T = tan 5°`, a constant, and no transcendental
//!   (ruling 4). A diagonal line is laid out on the axis it leans nearer to,
//!   or, where [`GridOptions::drop_diagonal`] asks, left out: a watermark
//!   set across the page is not laid out, and the grid is laid over the
//!   lines that are kept — its origin, its pitch and its leading theirs, as
//!   though the page drew no other.
//! - **Cells.** On a line laid out on the x axis a character's column is read
//!   from its own origin and its row from the line's first origin; on one laid
//!   out on the y axis the axes swap, so a column of text stands as a column
//!   of cells. A character is placed by its origin, never by its box.
//! - **The origin.** Column 0 is the smallest `x` read for a column and row 0
//!   the largest `y` read for a row, so a page's margins are not written.
//! - **The pitch** is the caller's, or the median of the em boxes' lengths
//!   along their lines of the characters that are not white space on lines
//!   on the x axis, the lower middle value of an even count; the **leading**
//!   the caller's, or the median distance between consecutive baselines of
//!   one block on the x axis, and 1.2 times the median size where no block
//!   has two. Each is at least one point.
//! - **Width.** A character takes the columns UAX #11 gives its text: two for
//!   `East_Asian_Width` `W` and `F`, none for a mark that rides on the
//!   character before it (`General_Category` `Mn` and `Me`, and UAX #29's
//!   `Format` and `ZWJ`), one for everything else. A character of no width
//!   rides on the character before it in its line, in the cell that one
//!   stands in.
//! - **Collisions.** A row's characters are placed in the order of the `x`
//!   their columns are read from, ties in the page's order; each takes its
//!   column or, where the one before covers it, the first column after, so
//!   none is lost and none overlays another. A collision pushes only what
//!   follows it in its row.
//! - **The caps.** A gap that would carry a row past [`MAX_LAYOUT_COLUMNS`]
//!   columns or a page past [`MAX_LAYOUT_ROWS`] rows is one column or one
//!   blank row, and [`Grid::compressed`] says so.

use std::collections::BTreeMap;

use crate::text::{TextChar, TextLine, TextPage, WritingMode};
use crate::words::{member, word_break, WordBreak};

include!(concat!(env!("OUT_DIR"), "/width.rs"));

/// The most columns a gap may carry a row to: 2^12. A gap past it is one
/// space.
///
/// ```
/// # use tinker_pdf_content::{interpret, FontSource, Matrix, TextDevice, TextPage};
/// # struct Fonts;
/// # impl FontSource for Fonts {
/// #     fn decode(&self, _: &[u8], codes: &[u8]) -> Vec<(u32, String, f64)> {
/// #         codes.iter().map(|&c| (c.into(), char::from(c).to_string(), 500.0)).collect()
/// #     }
/// #     fn vertical_metrics(&self, _: &[u8], _: u32) -> (f64, f64, f64) {
/// #         (0.0, 880.0, -1000.0)
/// #     }
/// # }
/// # let mut device = TextDevice::new();
/// # let content = b"BT /F1 10 Tf 0 700 Td (a) Tj 30000 0 Td (b) Tj ET";
/// # interpret(content, Matrix::IDENTITY, &mut device, &Fonts);
/// # let text: TextPage = device.finish();
/// use tinker_pdf_content::layout_text::{grid, GridOptions};
/// use tinker_pdf_content::MAX_LAYOUT_COLUMNS;
///
/// // Two letters on one line, 30 000 points apart, in columns of five points.
/// assert!(30_000 / 5 > MAX_LAYOUT_COLUMNS);
/// let laid = grid(&text, &GridOptions { pitch: Some(5.0), ..GridOptions::default() });
/// assert!(laid.compressed);
/// assert_eq!(laid.text(), "a b\n");
/// ```
pub const MAX_LAYOUT_COLUMNS: usize = 1 << 12;

/// The most rows a gap may carry a page to: 2^14. A gap past it is one blank
/// row.
///
/// ```
/// # use tinker_pdf_content::{interpret, FontSource, Matrix, TextDevice, TextPage};
/// # struct Fonts;
/// # impl FontSource for Fonts {
/// #     fn decode(&self, _: &[u8], codes: &[u8]) -> Vec<(u32, String, f64)> {
/// #         codes.iter().map(|&c| (c.into(), char::from(c).to_string(), 500.0)).collect()
/// #     }
/// #     fn vertical_metrics(&self, _: &[u8], _: u32) -> (f64, f64, f64) {
/// #         (0.0, 880.0, -1000.0)
/// #     }
/// # }
/// # let mut device = TextDevice::new();
/// # let content = b"BT /F1 10 Tf 0 200000 Td (a) Tj 0 -200000 Td (b) Tj ET";
/// # interpret(content, Matrix::IDENTITY, &mut device, &Fonts);
/// # let text: TextPage = device.finish();
/// use tinker_pdf_content::layout_text::{grid, GridOptions};
/// use tinker_pdf_content::MAX_LAYOUT_ROWS;
///
/// // Two lines 200 000 points apart, in rows of ten points.
/// assert!(200_000 / 10 > MAX_LAYOUT_ROWS);
/// let laid = grid(&text, &GridOptions { leading: Some(10.0), ..GridOptions::default() });
/// assert!(laid.compressed);
/// assert_eq!(laid.text(), "a\n\nb\n");
/// ```
pub const MAX_LAYOUT_ROWS: usize = 1 << 14;

/// `tan 5°`: how far a line on an axis may lean from it.
const AXIS_TOLERANCE: f64 = 0.087_488_663_525_924;

/// How [`grid`] measures a page. `Default` computes both from the page.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GridOptions {
    /// A column's width in units of the page's default user space, or `None`
    /// for the median em-box advance of the page's characters that are not
    /// white space on lines on the x axis. A value that is not a finite
    /// positive number is `None`, and a pitch is at least one.
    pub pitch: Option<f64>,
    /// A row's height in the same units, or `None` for the median distance
    /// between consecutive baselines of one block on the x axis. A value that
    /// is not a finite positive number is `None`, and a leading is at least
    /// one.
    pub leading: Option<f64>,
    /// Whether a diagonal line ([`diagonal`]) is left out rather than laid
    /// out on the axis it leans nearer to. A line on the y axis, a vertical
    /// one or a horizontal one turned a quarter turn, is no diagonal line,
    /// and is laid out either way.
    pub drop_diagonal: bool,
}

/// A page laid out on the grid.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Grid {
    /// A column's width, in units of the page's default user space.
    pub pitch: f64,
    /// A row's height, in the same units.
    pub leading: f64,
    /// Every row, top to bottom, the blank ones included.
    pub rows: Vec<GridRow>,
    /// Whether a gap was written short because it would have carried a row
    /// past [`MAX_LAYOUT_COLUMNS`] or the page past [`MAX_LAYOUT_ROWS`].
    pub compressed: bool,
}

/// One row of a [`Grid`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GridRow {
    /// The segments the row's lines fill, left to right; none on a blank row.
    pub segments: Vec<GridSegment>,
}

/// The cells one line fills in a row, from its first column to its last,
/// the gaps between them included: a line's **segment**. Lines whose cells
/// interleave in a row fill one segment together.
#[derive(Clone, Debug, PartialEq)]
pub struct GridSegment {
    /// The column its first cell stands in, from 0.
    pub column: usize,
    /// How many columns it fills.
    pub width: usize,
    /// Its cells, left to right: each the text of a character with the
    /// characters of no width that ride on it, and one space for each column
    /// of a gap.
    pub units: Vec<String>,
    /// The lines whose characters fill it, as indices into
    /// [`TextPage::lines`], ascending.
    pub lines: Vec<usize>,
    /// Whether the line of its first cell is laid out on the y axis, each of
    /// its characters in the row its own origin falls in.
    pub vertical: bool,
    /// Whether the line of its first cell is laid out on the x axis and runs
    /// toward −x along its own baseline — turned a half turn — so that it
    /// reads from its right end.
    pub leftward: bool,
}

impl Grid {
    /// The grid's text: each row as [`GridRow::text`] writes it, followed by
    /// a line feed.
    #[must_use]
    pub fn text(&self) -> String {
        let mut out = String::new();
        for row in &self.rows {
            out.push_str(&row.text());
            out.push('\n');
        }
        out
    }
}

impl GridRow {
    /// The row's text: each segment's units as they stand, after as many
    /// spaces as the columns before it. Nothing follows the last segment.
    #[must_use]
    pub fn text(&self) -> String {
        self.text_ordered(|_| None)
    }

    /// The row's text with each segment's units in the order `order` gives
    /// for it — indices into [`GridSegment::units`] — or as they stand where
    /// it gives `None`, or anything but each unit once.
    #[must_use]
    pub fn text_ordered(
        &self,
        mut order: impl FnMut(&GridSegment) -> Option<Vec<usize>>,
    ) -> String {
        let mut out = String::new();
        let mut column = 0usize;
        for segment in &self.segments {
            for _ in column..segment.column {
                out.push(' ');
            }
            let units = &segment.units;
            match order(segment).filter(|order| each_once(order, units.len())) {
                Some(order) => {
                    for unit in order.iter().filter_map(|&at| units.get(at)) {
                        out.push_str(unit);
                    }
                }
                None => {
                    for unit in units {
                        out.push_str(unit);
                    }
                }
            }
            column = column.max(segment.column.saturating_add(segment.width));
        }
        out
    }
}

/// Whether `order` names each of `0..count` exactly once.
fn each_once(order: &[usize], count: usize) -> bool {
    if order.len() != count {
        return false;
    }
    let mut seen = vec![false; count];
    order.iter().all(|&at| match seen.get_mut(at) {
        Some(slot) if !*slot => {
            *slot = true;
            true
        }
        _ => false,
    })
}

/// How many columns of the grid a character takes (UAX #11): none for a mark
/// that rides on the character before it — `General_Category` `Mn` and `Me`,
/// and UAX #29's `Format` and `ZWJ`, which the text device reads as riding on
/// what precedes them — two for `East_Asian_Width` `W` and `F`, and one for
/// everything else, `A` (ambiguous) included, as UAX #11 recommends outside
/// an East Asian context.
fn columns(c: char) -> usize {
    let code = u32::from(c);
    if member(RIDING_MARKS, code) || matches!(word_break(c), WordBreak::Format | WordBreak::ZWJ) {
        0
    } else if member(WIDE, code) {
        2
    } else {
        1
    }
}

/// How many columns a character's text takes: the sum of its characters'.
fn text_columns(text: &str) -> usize {
    text.chars().map(columns).sum()
}

/// The axis a line is laid out on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Axis {
    X,
    Y,
}

/// How one line lies on the page.
struct Shape {
    /// The axis it leans less than [`AXIS_TOLERANCE`] from, or `None` for a
    /// diagonal line.
    on: Option<Axis>,
    /// The axis it is laid out on: [`Shape::on`], or for a diagonal line the
    /// one it leans nearer to.
    laid: Axis,
    /// Its first character's origin, where a cell reads the coordinate the
    /// line holds for all of its characters.
    anchor: (f64, f64),
    /// Whether it is laid out on the x axis and runs toward −x.
    leftward: bool,
}

/// Whether `(dx, dy)` is a direction: finite and not a point.
fn direction(dx: f64, dy: f64) -> Option<(f64, f64)> {
    (dx.is_finite() && dy.is_finite() && dx.abs().max(dy.abs()) > 1e-9).then_some((dx, dy))
}

/// The direction a line's characters run in, read off the first em box that
/// has one: along the baseline of a horizontal line, down the column of a
/// vertical one.
fn run(line: &TextLine) -> Option<(f64, f64)> {
    line.chars.iter().find_map(|c| {
        let q = &c.quad;
        match line.wmode {
            WritingMode::Horizontal => direction(q.lr.0 - q.ll.0, q.lr.1 - q.ll.1),
            WritingMode::Vertical => direction(q.ll.0 - q.ul.0, q.ll.1 - q.ul.1),
        }
    })
}

/// A character's em box's length along its line's run: its advance.
fn advance(c: &TextChar, wmode: WritingMode) -> f64 {
    let q = &c.quad;
    let (dx, dy) = match wmode {
        WritingMode::Horizontal => (q.lr.0 - q.ll.0, q.lr.1 - q.ll.1),
        WritingMode::Vertical => (q.ll.0 - q.ul.0, q.ll.1 - q.ul.1),
    };
    (dx * dx + dy * dy).sqrt()
}

fn shape(line: &TextLine) -> Shape {
    let anchor = line.chars.first().map_or((0.0, 0.0), |c| c.origin);
    let runs = run(line);
    let ends = match (line.chars.first(), line.chars.last()) {
        (Some(a), Some(b)) => direction(b.origin.0 - a.origin.0, b.origin.1 - a.origin.1),
        _ => None,
    };
    let (dx, dy) = ends.or(runs).unwrap_or((1.0, 0.0));
    let (ax, ay) = (dx.abs(), dy.abs());
    let on = if ay <= AXIS_TOLERANCE * ax {
        Some(Axis::X)
    } else if ax <= AXIS_TOLERANCE * ay {
        Some(Axis::Y)
    } else {
        None
    };
    let laid = on.unwrap_or(if ay <= ax { Axis::X } else { Axis::Y });
    let leftward = laid == Axis::X && runs.is_some_and(|(x, _)| x < 0.0);
    Shape {
        on,
        laid,
        anchor,
        leftward,
    }
}

/// Whether `line` is diagonal: its direction, read as [`grid`] reads it,
/// leans five degrees or more from both of the page's axes (ruling 4's
/// constant tangent, no transcendental). A line on the y axis is not.
#[must_use]
pub fn diagonal(line: &TextLine) -> bool {
    shape(line).on.is_none()
}

/// Whether a character's text is white space alone.
fn blank(c: &TextChar) -> bool {
    c.text.chars().all(char::is_whitespace)
}

/// The median of the finite values of `values`: the lower of the two middle
/// ones for an even count; `None` where none is finite.
fn median(mut values: Vec<f64>) -> Option<f64> {
    values.retain(|v| v.is_finite());
    values.sort_by(f64::total_cmp);
    let middle = values.len().checked_sub(1)? / 2;
    values.get(middle).copied()
}

/// A length the caller fixed, where it is a finite positive number.
fn fixed(value: Option<f64>) -> Option<f64> {
    value.filter(|v| v.is_finite() && *v > 0.0)
}

/// A cell index: `value` rounded (ties away from zero, which IEEE 754 pins),
/// none below 0 and the largest past `u64`'s range.
fn index(value: f64) -> u64 {
    let rounded = value.round();
    if rounded.is_nan() || rounded <= 0.0 {
        0
    } else {
        // Saturating: a float past the range casts to `u64::MAX`.
        rounded as u64
    }
}

/// A character with the characters of no width that ride on it, as it is
/// placed.
struct Cluster {
    /// Where its column is read from.
    x: f64,
    /// Where its row is read from.
    y: f64,
    /// The page's order of its first character, for ties.
    order: usize,
    /// Its line, an index into [`TextPage::lines`].
    line: usize,
    text: String,
    /// The columns it takes.
    width: usize,
    /// How many characters it holds.
    characters: usize,
    /// Its row and column before collisions and the caps.
    row: u64,
    column: u64,
}

#[cfg(test)]
thread_local! {
    /// [`placed`]'s count, on this thread.
    static PLACED: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
}

/// `characters` characters placed in their cell. Counted only under
/// `cfg(test)`, where a test holds the grid to one placement a character —
/// a collision pushes what follows it and places nothing twice. Everywhere
/// else it is nothing.
#[inline]
fn placed(characters: usize) {
    #[cfg(test)]
    PLACED.with(|placed| placed.set(placed.get().saturating_add(characters)));
    #[cfg(not(test))]
    let _ = characters;
}

/// `page` laid out on the grid, as the module documentation states.
///
/// Every character of every line is placed once; a page with no character
/// is a grid of no rows.
#[must_use]
pub fn grid(page: &TextPage, options: &GridOptions) -> Grid {
    let lines = page.lines();
    let shapes: Vec<Shape> = lines.iter().map(|line| shape(line)).collect();
    // The lines laid out: every one, or those on an axis where the caller
    // leaves the diagonal ones out.
    let kept: Vec<bool> = shapes
        .iter()
        .map(|shape| !options.drop_diagonal || shape.on.is_some())
        .collect();

    // The characters as they are placed, and the samples the pitch and the
    // size are read from: those on lines on the x axis that are not white
    // space, else those on any line that are not, else every one.
    let mut clusters: Vec<Cluster> = Vec::new();
    let mut samples: [(Vec<f64>, Vec<f64>); 3] = Default::default();
    let mut order = 0usize;
    for (at, (line, shape)) in lines.iter().zip(&shapes).enumerate() {
        if !kept.get(at).copied().unwrap_or(true) {
            continue;
        }
        let mut current: Option<usize> = None;
        for c in &line.chars {
            let width = text_columns(&c.text);
            let sample = (advance(c, line.wmode), c.size);
            if !blank(c) {
                if shape.on == Some(Axis::X) {
                    samples[0].0.push(sample.0);
                    samples[0].1.push(sample.1);
                }
                samples[1].0.push(sample.0);
                samples[1].1.push(sample.1);
            }
            samples[2].0.push(sample.0);
            samples[2].1.push(sample.1);

            match current.and_then(|i| clusters.get_mut(i)) {
                Some(cluster) if width == 0 => {
                    cluster.text.push_str(&c.text);
                    cluster.characters += 1;
                }
                _ => {
                    let (x, y) = match shape.laid {
                        Axis::X => (c.origin.0, shape.anchor.1),
                        Axis::Y => (shape.anchor.0, c.origin.1),
                    };
                    current = Some(clusters.len());
                    clusters.push(Cluster {
                        x,
                        y,
                        order,
                        line: at,
                        text: c.text.clone(),
                        width,
                        characters: 1,
                        row: 0,
                        column: 0,
                    });
                }
            }
            order += 1;
        }
    }

    let sampled = samples
        .into_iter()
        .find(|(advances, _)| !advances.is_empty())
        .unwrap_or_default();
    let pitch = fixed(options.pitch)
        .or_else(|| median(sampled.0))
        .unwrap_or(1.0)
        .max(1.0);
    let leading = fixed(options.leading)
        .or_else(|| median(baseline_steps(page, &shapes, &kept)))
        .or_else(|| median(sampled.1).map(|size| size * 1.2))
        .unwrap_or(1.0)
        .max(1.0);

    let x0 = clusters
        .iter()
        .map(|c| c.x)
        .filter(|x| x.is_finite())
        .fold(f64::INFINITY, f64::min);
    let y0 = clusters
        .iter()
        .map(|c| c.y)
        .filter(|y| y.is_finite())
        .fold(f64::NEG_INFINITY, f64::max);
    let x0 = if x0.is_finite() { x0 } else { 0.0 };
    let y0 = if y0.is_finite() { y0 } else { 0.0 };
    for cluster in &mut clusters {
        cluster.row = index((y0 - cluster.y) / leading);
        cluster.column = index((cluster.x - x0) / pitch);
    }
    clusters.sort_by(|a, b| {
        a.row
            .cmp(&b.row)
            .then(a.x.total_cmp(&b.x))
            .then(a.order.cmp(&b.order))
    });

    let mut grid = Grid {
        pitch,
        leading,
        rows: Vec::new(),
        compressed: false,
    };
    // The row after the last one written, before the caps.
    let mut next = 0u64;
    let mut at = 0usize;
    while let Some(first) = clusters.get(at) {
        let row = first.row;
        let end = clusters
            .get(at..)
            .and_then(|rest| rest.iter().position(|c| c.row != row))
            .map_or(clusters.len(), |count| at + count);
        let gap = row.saturating_sub(next);
        let blank = if (grid.rows.len() as u64).saturating_add(gap) > MAX_LAYOUT_ROWS as u64 {
            grid.compressed |= gap > 0;
            gap.min(1)
        } else {
            gap
        };
        for _ in 0..blank {
            grid.rows.push(GridRow::default());
        }
        let placed_row = lay_row(
            clusters.get(at..end).unwrap_or_default(),
            &shapes,
            &mut grid.compressed,
        );
        grid.rows.push(placed_row);
        next = row.saturating_add(1);
        at = end;
    }
    grid
}

/// The distances between consecutive baselines of one block on the x axis:
/// two lines of a block, one after the other, each on the x axis, whose
/// baselines are further apart than half the larger of their sizes — two
/// lines closer than that are on one baseline, as the text device parts two
/// cells of a table row, and have no distance between them. A line `kept`
/// leaves out is passed over, as though the block did not hold it.
fn baseline_steps(page: &TextPage, shapes: &[Shape], kept: &[bool]) -> Vec<f64> {
    let mut steps = Vec::new();
    let mut at = 0usize;
    for block in page.blocks() {
        let mut before: Option<(f64, f64)> = None;
        for line in &block.lines {
            let shape = shapes.get(at);
            let laid = kept.get(at).copied().unwrap_or(true);
            at += 1;
            if !laid {
                continue;
            }
            let Some(shape) = shape.filter(|shape| shape.on == Some(Axis::X)) else {
                before = None;
                continue;
            };
            let y = shape.anchor.1;
            if let Some((previous, size)) = before {
                let step = (y - previous).abs();
                if step.is_finite() && step > 0.5 * size.max(line.size) {
                    steps.push(step);
                }
            }
            before = Some((y, line.size));
        }
    }
    steps
}

/// One cell of a row as it is placed.
struct Cell {
    column: usize,
    width: usize,
    text: String,
    line: usize,
}

/// One row's clusters, in the order they are placed, laid into cells and
/// gathered into segments.
fn lay_row(clusters: &[Cluster], shapes: &[Shape], compressed: &mut bool) -> GridRow {
    let mut cells: Vec<Cell> = Vec::with_capacity(clusters.len());
    // Where the last cell ended, before the cap and after it.
    let mut cursor = 0u64;
    let mut end = 0usize;
    for cluster in clusters {
        placed(cluster.characters);
        let target = cluster.column.max(cursor);
        let gap = target - cursor;
        let fill = if (end as u64).saturating_add(gap) > MAX_LAYOUT_COLUMNS as u64 {
            *compressed |= gap > 0;
            gap.min(1)
        } else {
            gap
        };
        // `fill` is at most `MAX_LAYOUT_COLUMNS` here.
        let column = end.saturating_add(usize::try_from(fill).unwrap_or(MAX_LAYOUT_COLUMNS));
        cells.push(Cell {
            column,
            width: cluster.width,
            text: cluster.text.clone(),
            line: cluster.line,
        });
        end = column.saturating_add(cluster.width);
        cursor = target.saturating_add(cluster.width as u64);
    }

    // Where each line's cells end in this row.
    let mut reach: BTreeMap<usize, usize> = BTreeMap::new();
    for cell in &cells {
        let ends = cell.column.saturating_add(cell.width);
        let slot = reach.entry(cell.line).or_insert(ends);
        *slot = (*slot).max(ends);
    }

    let mut row = GridRow::default();
    // The column the last segment's units reach.
    let mut filled = 0usize;
    for cell in cells {
        let ends = cell.column.saturating_add(cell.width);
        let line_ends = reach.get(&cell.line).copied().unwrap_or(ends).max(ends);
        match row.segments.last_mut() {
            Some(segment) if cell.column < segment.column.saturating_add(segment.width) => {
                for _ in filled..cell.column {
                    segment.units.push(" ".to_owned());
                }
                segment.units.push(cell.text);
                filled = filled.max(ends);
                segment.width = segment.width.max(line_ends - segment.column);
                if let Err(at) = segment.lines.binary_search(&cell.line) {
                    segment.lines.insert(at, cell.line);
                }
            }
            _ => {
                let shape = shapes.get(cell.line);
                row.segments.push(GridSegment {
                    column: cell.column,
                    width: line_ends - cell.column,
                    units: vec![cell.text],
                    lines: vec![cell.line],
                    vertical: shape.is_some_and(|s| s.laid == Axis::Y),
                    leftward: shape.is_some_and(|s| s.leftward),
                });
                filled = ends;
            }
        }
    }
    row
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::{Quad, TextBlock};

    /// A character `text` whose origin is `(x, y)` and whose em box runs
    /// `advance` along the unit direction `(cos, sin)`, at size ten.
    fn ch(text: &str, (x, y): (f64, f64), advance: f64, (cos, sin): (f64, f64)) -> TextChar {
        let at = |s: f64, t: f64| (x + s * cos - t * sin, y + s * sin + t * cos);
        TextChar {
            flags: Default::default(),
            text: text.to_owned(),
            quad: Quad {
                ll: at(0.0, -2.0),
                lr: at(advance, -2.0),
                ul: at(0.0, 8.0),
                ur: at(advance, 8.0),
            },
            size: 10.0,
            origin: (x, y),
            mcid: None,
            stream: 0,
            font: None,
            stated: None,
            artifact: false,
            glyph: None,
            inserted: false,
            show: None,
            lang: None,
        }
    }

    const UPRIGHT: (f64, f64) = (1.0, 0.0);

    /// A horizontal line of `text` from `(x, y)`, one character every
    /// `advance` points along `(cos, sin)`.
    fn line_along(text: &str, (x, y): (f64, f64), advance: f64, run: (f64, f64)) -> TextLine {
        let chars: Vec<TextChar> = text
            .chars()
            .enumerate()
            .map(|(i, c)| {
                let s = i as f64 * advance;
                ch(&c.to_string(), (x + s * run.0, y + s * run.1), advance, run)
            })
            .collect();
        made(chars, WritingMode::Horizontal)
    }

    fn line(text: &str, at: (f64, f64)) -> TextLine {
        line_along(text, at, 6.0, UPRIGHT)
    }

    fn made(chars: Vec<TextChar>, wmode: WritingMode) -> TextLine {
        let text = chars.iter().map(|c| c.text.as_str()).collect();
        let quad = chars.first().map_or(
            Quad {
                ul: (0.0, 0.0),
                ur: (0.0, 0.0),
                ll: (0.0, 0.0),
                lr: (0.0, 0.0),
            },
            |c| c.quad,
        );
        TextLine {
            chars,
            text,
            quad,
            wmode,
            rtl: false,
            size: 10.0,
        }
    }

    fn page(blocks: Vec<Vec<TextLine>>) -> TextPage {
        TextPage::new(
            blocks
                .into_iter()
                .map(|lines| TextBlock {
                    quad: lines.first().map_or(
                        Quad {
                            ul: (0.0, 0.0),
                            ur: (0.0, 0.0),
                            ll: (0.0, 0.0),
                            lr: (0.0, 0.0),
                        },
                        |l| l.quad,
                    ),
                    lines,
                    align: None,
                })
                .collect(),
            BTreeMap::new(),
            Vec::new(),
            Vec::new(),
        )
    }

    #[test]
    fn the_width_tables_were_compiled_from_the_files() {
        assert_eq!(columns('a'), 1);
        assert_eq!(columns(' '), 1);
        assert_eq!(columns('\u{4E2D}'), 2, "an ideograph is W");
        assert_eq!(columns('\u{FF21}'), 2, "a fullwidth letter is F");
        assert_eq!(columns('\u{3000}'), 2, "the ideographic space is F");
        assert_eq!(columns('\u{1F600}'), 2, "an emoji presentation is W");
        assert_eq!(columns('\u{FF71}'), 1, "a halfwidth katakana is H");
        assert_eq!(columns('\u{03B1}'), 1, "an ambiguous character is narrow");
        assert_eq!(columns('\u{0301}'), 0, "a nonspacing mark rides");
        assert_eq!(columns('\u{20DD}'), 0, "an enclosing mark rides");
        assert_eq!(columns('\u{3099}'), 0, "a mark that is also W rides");
        assert_eq!(columns('\u{200D}'), 0, "ZWJ rides");
        assert_eq!(columns('\u{00AD}'), 0, "Format rides");
        assert_eq!(columns('\u{093E}'), 1, "a spacing mark takes a column");
        assert_eq!(text_columns("ffi"), 3);
        assert_eq!(text_columns("e\u{301}"), 1);
    }

    /// Words at known places come back in the columns and rows their origins
    /// fall in, the margins not written and the gaps spaces.
    #[test]
    fn columns_and_rows_come_from_the_origins() {
        let p = page(vec![vec![
            line("Name", (72.0, 700.0)),
            line("Qty", (144.0, 700.0)),
            line("Apple", (72.0, 688.0)),
            line("3", (147.0, 688.0)),
        ]]);
        let g = grid(&p, &GridOptions::default());
        assert_eq!(g.pitch, 6.0);
        assert_eq!(g.leading, 12.0);
        // `Qty` at (144 - 72) / 6 = 12, `3` at 12.5, which rounds away from
        // zero to 13.
        let expected = format!("Name{}Qty\nApple{}3\n", " ".repeat(8), " ".repeat(8));
        assert_eq!(g.text(), expected);
        assert!(!g.compressed);
    }

    /// The leading is the baseline step, and a block's two cells on one
    /// baseline are no step; a page whose blocks have one line each reads
    /// 1.2 times the median size.
    #[test]
    fn the_leading_is_the_median_baseline_step() {
        let p = page(vec![vec![
            line("a", (0.0, 100.0)),
            line("b", (30.0, 100.0)),
            line("c", (0.0, 86.0)),
            line("d", (0.0, 72.0)),
        ]]);
        let g = grid(&p, &GridOptions::default());
        assert_eq!(g.leading, 14.0);
        assert_eq!(g.text(), "a    b\nc\nd\n");

        let p = page(vec![
            vec![line("a", (0.0, 100.0))],
            vec![line("b", (0.0, 64.0))],
        ]);
        let g = grid(&p, &GridOptions::default());
        assert_eq!(g.leading, 12.0);
        assert_eq!(g.text(), "a\n\n\nb\n");
    }

    /// A pitch and a leading the caller fixes are the grid's, and one that is
    /// no length is computed instead.
    #[test]
    fn a_fixed_pitch_and_leading_are_taken() {
        let p = page(vec![vec![line("ab", (0.0, 24.0)), line("c", (0.0, 0.0))]]);
        let g = grid(
            &p,
            &GridOptions {
                pitch: Some(3.0),
                leading: Some(6.0),
                ..GridOptions::default()
            },
        );
        assert_eq!(g.text(), "a b\n\n\n\nc\n");
        let g = grid(
            &p,
            &GridOptions {
                pitch: Some(f64::NAN),
                leading: Some(-1.0),
                ..GridOptions::default()
            },
        );
        assert_eq!((g.pitch, g.leading), (6.0, 12.0 * 2.0));
    }

    /// Wide characters take two columns, a mark none: it rides on the
    /// character before it in its line.
    #[test]
    fn widths_place_the_cells() {
        let mut ideographs = line_along("\u{4E2D}\u{6587}", (0.0, 20.0), 12.0, UPRIGHT);
        let mut latin = line("ab", (0.0, 0.0));
        latin
            .chars
            .insert(1, ch("\u{301}", (6.0, 0.0), 6.0, UPRIGHT));
        latin.text = "a\u{301}b".to_owned();
        ideographs.size = 12.0;
        let p = page(vec![
            vec![ideographs],
            vec![latin, line("cd", (0.0, -20.0))],
        ]);
        let g = grid(&p, &GridOptions::default());
        assert_eq!(g.pitch, 6.0);
        let rows: Vec<String> = g.rows.iter().map(GridRow::text).collect();
        assert_eq!(
            rows.first().map(String::as_str),
            Some("\u{4E2D}\u{6587}"),
            "{rows:?}"
        );
        assert!(rows.contains(&"a\u{301}b".to_owned()), "{rows:?}");
    }

    /// A collision pushes the rest of its row on, and nothing in any other
    /// row.
    #[test]
    fn a_collision_pushes_only_its_row() {
        let p = page(vec![vec![
            line("ABCD", (0.0, 12.0)),
            line("EF", (12.0, 12.0)),
            line("GH", (48.0, 12.0)),
            line("IJ", (0.0, 0.0)),
        ]]);
        let g = grid(&p, &GridOptions::default());
        assert_eq!(g.text(), "ABCEDF  GH\nIJ\n");
    }

    /// The grid places each character once, however its row collides.
    #[test]
    fn each_character_is_placed_once() {
        let mut lines = Vec::new();
        for row in 0..40 {
            // Every line starts where the last one did, so each row collides
            // all along.
            for k in 0..5 {
                lines.push(line("overlap", (f64::from(k) * 3.0, f64::from(row) * 12.0)));
            }
        }
        let p = page(vec![lines]);
        let characters: usize = p.lines().iter().map(|l| l.chars.len()).sum();
        PLACED.with(|placed| placed.set(0));
        let g = grid(&p, &GridOptions::default());
        assert_eq!(PLACED.with(core::cell::Cell::get), characters);
        assert_eq!(g.rows.len(), 40);
    }

    /// A glyph far along a row costs one space, and a line far down the page
    /// one blank row, and the grid says it compressed a gap.
    #[test]
    fn a_hostile_page_is_bounded_by_the_caps() {
        // Three blocks of one baseline each, so the leading is 1.2 times the
        // size, 12.
        let p = page(vec![
            vec![line("near", (0.0, 0.0)), line("far", (1e9, 0.0))],
            vec![line("deep", (0.0, -1e9))],
        ]);
        let g = grid(&p, &GridOptions::default());
        assert_eq!((g.pitch, g.leading), (6.0, 12.0));
        assert!(g.compressed);
        assert_eq!(g.text(), "near far\n\ndeep\n");

        // Within the caps nothing is compressed: 4 096 columns and 16 384 rows
        // are written out.
        let edge = 6.0 * (MAX_LAYOUT_COLUMNS - 1) as f64;
        let p = page(vec![
            vec![line("a", (0.0, 0.0)), line("b", (edge, 0.0))],
            vec![line("c", (0.0, -12.0 * (MAX_LAYOUT_ROWS - 1) as f64))],
        ]);
        let g = grid(&p, &GridOptions::default());
        assert!(!g.compressed);
        assert_eq!(g.rows.len(), MAX_LAYOUT_ROWS);
        assert_eq!(
            g.rows.first().map(|row| row.text().len()),
            Some(MAX_LAYOUT_COLUMNS)
        );

        // Nothing finite to read: no panic, every character placed.
        let mut odd = line("xy", (0.0, 0.0));
        for c in &mut odd.chars {
            c.origin = (f64::NAN, f64::INFINITY);
        }
        let g = grid(&page(vec![vec![odd]]), &GridOptions::default());
        assert_eq!(g.text(), "xy\n");
    }

    /// A line turned a half turn says it runs leftward, a vertical one that
    /// it is laid out down a column, and a diagonal one is laid out on the
    /// axis it leans nearer to.
    #[test]
    fn the_axes_are_read_from_the_line() {
        let half = line_along("abc", (60.0, 0.0), 6.0, (-1.0, 0.0));
        let p = page(vec![vec![half]]);
        let g = grid(&p, &GridOptions::default());
        assert_eq!(g.text(), "cba\n", "the picture, as it stands");
        let segment = g.rows.first().and_then(|row| row.segments.first());
        assert!(segment.is_some_and(|s| s.leftward && !s.vertical));

        // Down a column: each character in its own row, all in one column.
        let down = line_along("xyz", (0.0, 24.0), 12.0, (0.0, -1.0));
        let g = grid(
            &page(vec![vec![down]]),
            &GridOptions {
                pitch: Some(6.0),
                leading: Some(12.0),
                ..GridOptions::default()
            },
        );
        assert_eq!(g.text(), "x\ny\nz\n");
        assert!(g
            .rows
            .iter()
            .all(|row| row.segments.iter().all(|s| s.vertical && !s.leftward)));

        // Thirty degrees leans nearer the x axis: one row.
        let thirty = line_along("abc", (0.0, 0.0), 6.0, (0.866_025_403_784_438_6, 0.5));
        let shaped = shape(&thirty);
        assert_eq!((shaped.on, shaped.laid), (None, Axis::X));
        // Four degrees is on the x axis, six is not.
        let four = shape(&line_along(
            "ab",
            (0.0, 0.0),
            6.0,
            (0.997_564_050_259_824_2, 0.069_756_473_744_125_3),
        ));
        let six = shape(&line_along(
            "ab",
            (0.0, 0.0),
            6.0,
            (0.994_521_895_368_273_3, 0.104_528_463_267_653_5),
        ));
        assert_eq!(four.on, Some(Axis::X));
        assert_eq!(six.on, None);
    }

    /// A diagonal line is laid out on the axis it leans nearer to, or left
    /// out where the caller asks, the grid then laid over the lines kept:
    /// its origin theirs, and a block's baseline step taken across the line
    /// left out. A line on the y axis is laid out either way.
    #[test]
    fn a_diagonal_line_is_left_out_when_asked() {
        // Thirty degrees, nearer the x axis; and a column of two letters.
        let slant = line_along("xyz", (0.0, 136.0), 6.0, (0.866_025_403_784_438_6, 0.5));
        let down = line_along("pq", (120.0, 100.0), 12.0, (0.0, -1.0));
        let p = page(vec![
            vec![line("ab", (60.0, 100.0))],
            vec![slant],
            vec![down],
        ]);
        let lines = p.lines();
        assert!(!diagonal(lines[0]) && diagonal(lines[1]) && !diagonal(lines[2]));

        // Laid out: the slant in the row of its first origin, row 0, and
        // column 0 its first origin's; `ab` three rows down, `p` beside it
        // and `q` under `p`.
        let g = grid(&p, &GridOptions::default());
        assert_eq!((g.pitch, g.leading), (6.0, 12.0));
        let laid = format!(
            "xyz\n\n\n{}ab{}p\n{}q\n",
            " ".repeat(10),
            " ".repeat(8),
            " ".repeat(20)
        );
        assert_eq!(g.text(), laid);

        // Left out: the grid starts at `ab`.
        let dropped = GridOptions {
            drop_diagonal: true,
            ..GridOptions::default()
        };
        let g = grid(&p, &dropped);
        assert_eq!((g.pitch, g.leading), (6.0, 12.0));
        assert_eq!(
            g.text(),
            format!("ab{}p\n{}q\n", " ".repeat(8), " ".repeat(10))
        );

        // A diagonal line between two lines of one block parts their
        // baselines while it is laid out, and not once it is left out: the
        // leading is then the step across it.
        let slant = line_along("xyz", (0.0, 90.0), 6.0, (0.866_025_403_784_438_6, 0.5));
        let p = page(vec![vec![
            line("a", (0.0, 100.0)),
            slant,
            line("b", (0.0, 76.0)),
        ]]);
        assert_eq!(grid(&p, &GridOptions::default()).leading, 12.0);
        let g = grid(&p, &dropped);
        assert_eq!(g.leading, 24.0);
        assert_eq!(g.text(), "a\nb\n");
    }

    /// Two lines whose cells interleave fill one segment; two lines apart
    /// fill two.
    #[test]
    fn segments_are_the_lines_spans() {
        let p = page(vec![vec![
            line("ab cd", (0.0, 0.0)),
            line("ef", (60.0, 0.0)),
        ]]);
        let g = grid(&p, &GridOptions::default());
        let row = g.rows.first().expect("a row");
        assert_eq!(row.segments.len(), 2);
        let first = row.segments.first().expect("a segment");
        assert_eq!((first.column, first.width), (0, 5));
        assert_eq!(first.units, vec!["a", "b", " ", "c", "d"]);
        let second = row.segments.get(1).expect("a segment");
        assert_eq!(
            (second.column, second.width, second.lines.clone()),
            (10, 2, vec![1])
        );

        // A word with a gap between its letters fills its gap with spaces.
        let mut gapped = line("ab", (0.0, 0.0));
        if let Some(b) = gapped.chars.get_mut(1) {
            b.origin.0 = 18.0;
        }
        let g = grid(
            &page(vec![vec![gapped, line("x", (6.0, 0.0))]]),
            &GridOptions::default(),
        );
        let row = g.rows.first().expect("a row");
        assert_eq!(row.segments.len(), 1);
        let only = row.segments.first().expect("a segment");
        assert_eq!(only.units, vec!["a", "x", " ", "b"]);
        assert_eq!(only.lines, vec![0, 1]);
    }

    /// `text_ordered` writes each segment in the order given, and as it
    /// stands for an order that is not each unit once.
    #[test]
    fn a_segment_is_written_in_the_order_given() {
        let p = page(vec![vec![line("abc", (0.0, 0.0)), line("de", (60.0, 0.0))]]);
        let g = grid(&p, &GridOptions::default());
        let row = g.rows.first().expect("a row");
        let between = " ".repeat(7);
        let reversed = row.text_ordered(|s| Some((0..s.units.len()).rev().collect()));
        assert_eq!(reversed, format!("cba{between}ed"));
        let wrong = row.text_ordered(|_| Some(vec![0, 0, 1]));
        assert_eq!(wrong, format!("abc{between}de"));
    }

    #[test]
    fn an_empty_page_is_no_rows() {
        let g = grid(&TextPage::default(), &GridOptions::default());
        assert!(g.rows.is_empty());
        assert_eq!(g.text(), "");
    }
}
