//! Imposition: the pages of a document on the sides of sheets of paper,
//! several to a side, in the order a folded booklet has them, or cut into
//! pieces that make up the page again.
//!
//! Feature documentation: `docs/features/editing.md`, *Imposition*.
//!
//! A layout — a [`Grid`], a [`Booklet`], [`Tiles`] or a [`Poster`] — works out
//! what stands where: a [`Sheet`] for each side, with the pages that are on it
//! and what puts each in its place. [`impose`] draws sheets, a layout's or any
//! others, as the pages of a new document.

use std::collections::hash_map::Entry;
use std::collections::HashMap;
use std::fmt::Write;

use tinker_pdf_cos::limits::MAX_PAGES;
use tinker_pdf_cos::{
    is_language_tag, DeviceSpace, DocumentBuilder, DocumentEditor, Function, PageBuilder, Path,
    PathStyle, Rect, Stroke,
};

use crate::geometry::{Insets, PaperSize};
use crate::placing::{are_parts, Placing};
use crate::stamps::turned;
use crate::{Document, OpenError};

pub use crate::placing::Scale;

/// How far apart two places have to be to be two, in points.
const NEAR: f64 = 1e-6;

/// How far from what they mark into a margin marks are drawn, in points: ten
/// millimetres. What is beyond stays blank.
const MARKS: f64 = 72.0 / 2.54;

/// How wide the line of a crop mark and of a registration mark is, in points.
const HAIRLINE: f64 = 0.25;

/// The colour space the marks a printer cuts and registers by are drawn in, in
/// the resources: `/All` (8.6.6.4), which is on every plate.
const EVERY_PLATE: &[u8] = b"All";

/// One side of a sheet of paper, and what stands on it.
///
/// A sheet that a caller lays out: a page, and beside it a small one with a line round it for
/// notes:
///
/// ```
/// # use tinker_pdf::geometry::PaperSize;
/// # use tinker_pdf::impose::{impose, Mark, PlacedPage, Sheet};
/// # use tinker_pdf::{Document, DocumentBuilder, Rect};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(300.0, 400.0, |page| page.fill_rect(50.0, 50.0, 200.0, 300.0, 0.5));
/// # let document = Document::open(builder.finish())?;
/// let small = Rect { x0: 320.0, y0: 280.0, x1: 395.0, y1: 380.0 };
/// let placed = |scale: f64, x: f64, y: f64| {
///     PlacedPage { page: 0, matrix: [scale, 0.0, 0.0, scale, x, y], within: None }
/// };
/// let sheet = Sheet {
///     paper: PaperSize { width: 420.0, height: 400.0 },
///     pages: vec![placed(1.0, 0.0, 0.0), placed(0.25, small.x0, small.y0)],
///     marks: vec![Mark::Border { around: small, width: 0.5 }],
///     trim: None,
/// };
/// let laid = Document::open(impose(&document, &[sheet])?.save(&Default::default()))?;
/// assert_eq!(laid.page(0).ok_or("no page")?.crop_box(), (0.0, 0.0, 420.0, 400.0));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct Sheet {
    /// How large the paper is.
    pub paper: PaperSize,
    /// The pages on it, in the order they are drawn in.
    pub pages: Vec<PlacedPage>,
    /// What is drawn over them.
    pub marks: Vec<Mark>,
    /// What is left of the paper once it is cut, which the new page states as
    /// its trim box (14.11.2.1), or `None` for paper that is not cut.
    pub trim: Option<Rect>,
}

/// A page where it stands on a [`Sheet`].
///
/// ```
/// # use tinker_pdf::geometry::PaperSize;
/// # use tinker_pdf::impose::{Grid, PlacedPage};
/// # use tinker_pdf::{Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # for _ in 0..2 {
/// #     builder.add_page(300.0, 400.0, |_| {});
/// # }
/// # let document = Document::open(builder.finish())?;
/// // Where the second page of a sheet of two is, and how large.
/// let sheets = Grid::of(2, 1).sheets(&document, &[0, 1])?;
/// let PlacedPage { page, matrix, .. } = sheets[0].pages[1];
/// let [scale, _, _, _, x, y] = matrix;
/// assert_eq!((page, scale, x, y), (1, 1.0, 300.0, 0.0));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlacedPage {
    /// Its place in its document, counted from zero.
    pub page: u32,
    /// What takes a point of the page as it is shown to where it is on the
    /// sheet, each measured in points from the lower left corner.
    pub matrix: [f64; 6],
    /// The part of the sheet it is seen in, where that is not all of it.
    pub within: Option<Rect>,
}

/// Something drawn on a [`Sheet`] over its pages.
///
/// ```
/// # use tinker_pdf::geometry::PaperSize;
/// # use tinker_pdf::impose::{Mark, Poster, PosterSize};
/// # use tinker_pdf::{Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(595.0, 842.0, |_| {});
/// # let document = Document::open(builder.finish())?;
/// // What the sheets of a poster are cut by and put together by.
/// let size = PosterSize::Sheets { columns: 2, rows: 1 };
/// let sheets = Poster::of(size, PaperSize::A4).sheets(&document, &[0])?;
/// let count = |is: fn(&Mark) -> bool| sheets[0].marks.iter().filter(|mark| is(mark)).count();
/// assert_eq!(count(|mark| matches!(mark, Mark::Crop { .. })), 8);
/// assert_eq!(count(|mark| matches!(mark, Mark::Registration { .. })), 2);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum Mark {
    /// A line around a page.
    Border {
        /// What the middle of the line goes around.
        around: Rect,
        /// How wide the line is, in points.
        width: f64,
    },
    /// A crop mark: a line in the margin, along which the sheet is cut.
    Crop {
        /// Its end at what is left of the sheet.
        from: [f64; 2],
        /// Its end towards the edge of the paper.
        to: [f64; 2],
    },
    /// A registration mark, a circle and a cross over it: those of two sheets
    /// lie one on the other when the sheets are put together as they belong.
    Registration {
        /// The middle of both.
        center: [f64; 2],
        /// How large the circle is. The cross reaches half as far again.
        radius: f64,
    },
}

/// Which place on a sheet comes after which.
///
/// ```
/// # use tinker_pdf::impose::{Grid, Order};
/// # use tinker_pdf::{Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # for _ in 0..4 {
/// #     builder.add_page(100.0, 100.0, |_| {});
/// # }
/// # let document = Document::open(builder.finish())?;
/// // Four pages on a sheet that is read down its first column, and then down its second.
/// let grid = Grid { order: Order::Columns, ..Grid::of(2, 2) };
/// let sheet = grid.sheets(&document, &[0, 1, 2, 3])?.remove(0);
/// let corners = sheet.pages.iter().map(|page| (page.matrix[4], page.matrix[5]));
/// let down_and_down = [(0.0, 100.0), (0.0, 0.0), (100.0, 100.0), (100.0, 0.0)];
/// assert!(corners.eq(down_and_down));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Order {
    /// Along a row, and then along the one under it.
    #[default]
    Rows,
    /// Down a column, and then down the one beside it.
    Columns,
}

/// Pages side by side on sheets of paper.
///
/// Small pages of a long document, twelve to a sheet, each with a line round it:
///
/// ```
/// # use tinker_pdf::geometry::{Insets, PaperSize};
/// # use tinker_pdf::impose::{impose, Grid};
/// # use tinker_pdf::{Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # for _ in 0..30 {
/// #     builder.add_page(595.0, 842.0, |_| {});
/// # }
/// # let document = Document::open(builder.finish())?;
/// let contact = Grid {
///     paper: Some(PaperSize::A4),
///     margins: Insets::all(36.0),
///     gaps: [12.0, 12.0],
///     border: Some(0.5),
///     ..Grid::of(3, 4)
/// };
/// let pages: Vec<u32> = (0..document.page_count()).collect();
/// let sheets = contact.sheets(&document, &pages)?;
/// assert_eq!(sheets.iter().map(|sheet| sheet.pages.len()).collect::<Vec<_>>(), [12, 12, 6]);
/// assert_eq!(impose(&document, &sheets)?.page_count(), 3);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid {
    /// How many places there are side by side.
    pub columns: u32,
    /// How many there are one above the other.
    pub rows: u32,
    /// How large a sheet is, or `None` for as large as its places make it,
    /// each of them as wide as the widest page and as high as the highest.
    pub paper: Option<PaperSize>,
    /// Whether the paper is turned, or the columns made the rows, or both,
    /// where that leaves the pages more room.
    pub turns: bool,
    /// Which place comes after which.
    pub order: Order,
    /// Whether the first column is the one at the right.
    pub right_to_left: bool,
    /// How much of the sheet stays blank at its sides.
    pub margins: Insets,
    /// How much stays blank between two columns and between two rows, in
    /// points.
    pub gaps: [f64; 2],
    /// How large a page is in its place. What of it is beyond that is cut off.
    pub scale: Scale,
    /// Where in its place it stands, as parts of the width and the height it
    /// leaves: at `[0.0, 0.0]` in the lower left corner, and at `[0.5, 0.5]`
    /// in the middle.
    pub at: [f64; 2],
    /// How wide the line around each page is, in points, where there is one.
    pub border: Option<f64>,
}

impl Grid {
    /// So many places side by side and one above the other, for pages as large
    /// as they are, on paper as large as they make it.
    #[must_use]
    pub fn of(columns: u32, rows: u32) -> Grid {
        Grid {
            columns,
            rows,
            paper: None,
            turns: false,
            order: Order::Rows,
            right_to_left: false,
            margins: Insets::default(),
            gaps: [0.0; 2],
            scale: Scale::Times(1.0),
            at: [0.5; 2],
            border: None,
        }
    }

    /// `count` pages on each side of `paper`, as large as fits: as many side by
    /// side as one above the other, or as nearly as many as `count` divides
    /// into, whichever way round that and the paper leave them the most room.
    ///
    /// Two pages that are higher than they are wide stand side by side on paper
    /// that lies, and two that are wider one above the other on paper that
    /// stands.
    ///
    /// ```
    /// # use tinker_pdf::geometry::PaperSize;
    /// # use tinker_pdf::impose::Grid;
    /// # use tinker_pdf::{Document, DocumentBuilder};
    /// # let mut builder = DocumentBuilder::new();
    /// # for _ in 0..5 {
    /// #     builder.add_page(595.0, 842.0, |_| {});
    /// # }
    /// # let document = Document::open(builder.finish())?;
    /// // Two pages that stand are beside each other on paper that lies.
    /// let sheets = Grid::n_up(2, PaperSize::A4).sheets(&document, &[0, 1, 2, 3, 4])?;
    /// assert_eq!(sheets.len(), 3);
    /// assert!(sheets[0].paper.width > sheets[0].paper.height);
    /// assert_eq!(sheets[2].pages.len(), 1);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn n_up(count: u32, paper: PaperSize) -> Grid {
        let rows = (1..=count.isqrt()).rev().find(|rows| count % rows == 0);
        let rows = rows.unwrap_or(0);
        Grid {
            paper: Some(paper),
            turns: true,
            scale: Scale::Within(1.0),
            ..Grid::of(count.checked_div(rows).unwrap_or(0), rows)
        }
    }

    /// The sheets with the pages of `document` at the places `pages`, counted
    /// from zero, one after another.
    ///
    /// # Errors
    ///
    /// [`ImposeError`].
    pub fn sheets(&self, document: &Document, pages: &[u32]) -> Result<Vec<Sheet>, ImposeError> {
        let pages = shown(document, pages)?;
        let turned = self.paper.map(PaperSize::turned);
        let ways = [
            (self.columns, self.rows, self.paper),
            (self.rows, self.columns, self.paper),
            (self.columns, self.rows, turned),
            (self.rows, self.columns, turned),
        ];
        let ways = if self.turns { &ways[..] } else { &ways[..1] };
        self.lay(&pages.into_iter().map(Some).collect::<Vec<_>>(), ways)
    }

    /// The sheets with `pages` in their places one after another, some of which
    /// are blank, laid out in the one of `ways` that leaves them the most room.
    fn lay(&self, pages: &[Option<Shown>], ways: &[Way]) -> Result<Vec<Sheet>, ImposeError> {
        self.check()?;
        if pages.is_empty() {
            return Ok(Vec::new());
        }
        let there = || pages.iter().flatten();
        let largest = there().fold([0.0; 2], |[width, height]: [f64; 2], page| {
            [width.max(page.size[0]), height.max(page.size[1])]
        });
        let mut best: Option<(f64, Cells)> = None;
        for way in ways {
            let Some(cells) = Cells::of(self, *way, largest) else {
                continue;
            };
            // As many times as large as each could be.
            let room = there().map(|page| fitting(page.size, cells.size)).sum();
            if best.as_ref().is_none_or(|(had, _)| room > *had) {
                best = Some((room, cells));
            }
        }
        let (_, cells) = best.ok_or(ImposeError::NoRoom)?;
        let placing = Placing {
            scale: self.scale,
            turn: (1.0, 0.0),
            at: self.at,
            offset: [0.0; 2],
        };
        let sheets = pages.chunks(cells.count()).map(|pages| {
            let mut sheet = Sheet {
                paper: cells.paper,
                pages: Vec::with_capacity(pages.len()),
                marks: Vec::new(),
                trim: None,
            };
            for (place, page) in (0u64..).zip(pages) {
                let Some(page) = page else {
                    continue;
                };
                let cell = cells.at(self.order.place(place, cells.many, self.right_to_left));
                let [a, b, c, d, e, f] = placing.matrix(page.size, [cell.width(), cell.height()]);
                let matrix = [a, b, c, d, cell.x0 + e, cell.y0 + f];
                let (around, within) = seen(page.size, matrix, cell);
                sheet.pages.push(PlacedPage {
                    page: page.page,
                    matrix,
                    within,
                });
                sheet
                    .marks
                    .extend(self.border.map(|width| Mark::Border { around, width }));
            }
            sheet
        });
        Ok(sheets.collect())
    }

    fn check(&self) -> Result<(), ImposeError> {
        settings(&[
            ("number of columns", self.columns > 0),
            ("number of rows", self.rows > 0),
            ("paper", self.paper.is_none_or(is_paper)),
            ("margin", are_margins(self.margins)),
            ("gap", self.gaps.into_iter().all(is_length)),
            ("scale", self.scale.is_a_size()),
            ("place", are_parts(self.at)),
            ("border", self.border.is_none_or(is_length)),
        ])
    }
}

/// The columns, the rows and the paper sheets are laid out with.
type Way = (u32, u32, Option<PaperSize>);

/// The places of a [`Grid`] on a sheet.
struct Cells {
    paper: PaperSize,
    /// How many there are side by side, and one above the other.
    many: [u32; 2],
    /// How large each is.
    size: [f64; 2],
    /// The lower left corner of the one at the lower left.
    corner: [f64; 2],
    /// How far it is from one to the next.
    step: [f64; 2],
}

impl Cells {
    /// Those of `grid` with other columns, rows and paper, for pages of which
    /// the widest is as wide and the highest as high as `largest`. `None` where
    /// that leaves no room for a page.
    fn of(grid: &Grid, (columns, rows, paper): Way, largest: [f64; 2]) -> Option<Cells> {
        let margins = grid.margins;
        let many = [f64::from(columns), f64::from(rows)];
        // What is no page's, across and up.
        let blank = [
            margins.left + margins.right + (many[0] - 1.0) * grid.gaps[0],
            margins.bottom + margins.top + (many[1] - 1.0) * grid.gaps[1],
        ];
        let (paper, size) = match paper {
            Some(paper) => {
                let [width, height] = [paper.width - blank[0], paper.height - blank[1]];
                (paper, [width / many[0], height / many[1]])
            }
            None => {
                let times = match grid.scale {
                    Scale::Times(times) => times,
                    _ => 1.0,
                };
                let size = largest.map(|side| side * times);
                let paper = PaperSize {
                    width: blank[0] + many[0] * size[0],
                    height: blank[1] + many[1] * size[1],
                };
                (paper, size)
            }
        };
        (is_paper(paper) && size.iter().all(|side| *side > NEAR)).then_some(Cells {
            paper,
            many: [columns, rows],
            size,
            corner: [margins.left, margins.bottom],
            step: [size[0] + grid.gaps[0], size[1] + grid.gaps[1]],
        })
    }

    /// How many there are.
    fn count(&self) -> usize {
        let [columns, rows] = self.many.map(u64::from);
        usize::try_from(columns * rows).unwrap_or(usize::MAX)
    }

    /// The one in the given column from the left and row from the bottom.
    fn at(&self, [column, row]: [f64; 2]) -> Rect {
        let x0 = self.corner[0] + column * self.step[0];
        let y0 = self.corner[1] + row * self.step[1];
        Rect {
            x0,
            y0,
            x1: x0 + self.size[0],
            y1: y0 + self.size[1],
        }
    }
}

impl Order {
    /// The column from the left and the row from the bottom of the place that
    /// comes at `place`, counted from zero, of so many columns and rows.
    fn place(self, place: u64, many: [u32; 2], right_to_left: bool) -> [f64; 2] {
        let [columns, rows] = many.map(u64::from);
        let (column, row) = match self {
            Order::Rows => (place % columns, place / columns),
            Order::Columns => (place / rows, place % rows),
        };
        let column = if right_to_left {
            columns - 1 - column
        } else {
            column
        };
        // Rows are counted down the sheet, and what is measured goes up.
        [column as f64, (rows - 1 - row) as f64]
    }
}

/// A booklet: two pages on each side of sheets that are printed on both, laid
/// one on the other and folded once down the middle, where they are stapled.
///
/// The pages of the document are the booklet's in their order, with blank ones
/// after the last until there are four for each sheet. The sheets follow one
/// another from the outermost to the innermost, the front of each before its
/// back, and are turned at their short edge to print the back.
///
/// Eight pages on two sheets that are printed on both sides, folded and stapled:
///
/// ```
/// # use tinker_pdf::geometry::PaperSize;
/// # use tinker_pdf::impose::{impose, Booklet};
/// # use tinker_pdf::{Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # for _ in 0..8 {
/// #     builder.add_page(420.0, 595.0, |_| {});
/// # }
/// # let document = Document::open(builder.finish())?;
/// let pages: Vec<u32> = (0..document.page_count()).collect();
/// let sides = Booklet::on(PaperSize::A4).sheets(&document, &pages)?;
/// assert_eq!(sides.len(), 4);
/// // The last page is beside the first one, on the outside of the outer sheet.
/// let outside: Vec<u32> = sides[0].pages.iter().map(|page| page.page).collect();
/// assert_eq!(outside, [7, 0]);
/// let printed = impose(&document, &sides)?.save(&Default::default());
/// assert_eq!(Document::open(printed)?.page_count(), 4);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Booklet {
    /// How large a sheet is that is not folded yet, or `None` for as large as
    /// two of its pages side by side, each as wide as the widest and as high as
    /// the highest. It is turned to where the pages have more room.
    pub paper: Option<PaperSize>,
    /// Whether the booklet is one that is read from the right to the left, with
    /// its back at the right.
    pub right_to_left: bool,
    /// How much of a sheet stays blank at its sides.
    pub margins: Insets,
    /// How much stays blank between its two pages, half of it on each side of
    /// the fold, in points.
    pub gap: f64,
    /// How large a page is on its half of the sheet, in the middle of which it
    /// stands. What of it is beyond that is cut off.
    pub scale: Scale,
    /// How wide the line around each page is, in points, where there is one.
    pub border: Option<f64>,
}

impl Booklet {
    /// A booklet of sheets of this size, whose pages are as large as fits: of
    /// A5 pages on A4 paper.
    #[must_use]
    pub fn on(paper: PaperSize) -> Booklet {
        Booklet {
            paper: Some(paper),
            right_to_left: false,
            margins: Insets::default(),
            gap: 0.0,
            scale: Scale::Within(1.0),
            border: None,
        }
    }

    /// Which page is at the left and which at the right of each side of a
    /// booklet of `count` pages, by their places, counted from zero, or `None`
    /// for a blank one.
    ///
    /// ```
    /// use tinker_pdf::geometry::PaperSize;
    /// use tinker_pdf::impose::Booklet;
    ///
    /// let booklet = Booklet::on(PaperSize::A4);
    /// // The front of the one sheet of three pages has the first at the right
    /// // of a blank one, and its back the second and the third.
    /// assert_eq!(booklet.sides(3), [[None, Some(0)], [Some(1), Some(2)]]);
    /// ```
    #[must_use]
    pub fn sides(&self, count: u32) -> Vec<[Option<u32>; 2]> {
        let whole = u64::from(count).next_multiple_of(4);
        let page = |place: u64| u32::try_from(place).ok().filter(|page| *page < count);
        let sheets = (0..whole / 4).flat_map(|sheet| {
            let (first, last) = (2 * sheet, whole - 1 - 2 * sheet);
            [[last, first], [first + 1, last - 1]]
        });
        let sides = sheets.map(|[left, right]| match self.right_to_left {
            true => [page(right), page(left)],
            false => [page(left), page(right)],
        });
        sides.collect()
    }

    /// The sides of the sheets with the pages of `document` at the places
    /// `pages`, counted from zero, as [`Booklet::sides`] has them.
    ///
    /// # Errors
    ///
    /// [`ImposeError`].
    pub fn sheets(&self, document: &Document, pages: &[u32]) -> Result<Vec<Sheet>, ImposeError> {
        let pages = shown(document, pages)?;
        let count = u32::try_from(pages.len()).map_err(|_| ImposeError::TooMany)?;
        let sides = self.sides(count).into_iter().flatten();
        let sides = sides.map(|page| pages.get(page? as usize).copied());
        let grid = Grid {
            margins: self.margins,
            gaps: [self.gap, 0.0],
            scale: self.scale,
            border: self.border,
            ..Grid::of(2, 1)
        };
        let ways = [self.paper, self.paper.map(PaperSize::turned)].map(|paper| (2, 1, paper));
        grid.lay(&sides.collect::<Vec<_>>(), &ways)
    }
}

/// Pages cut into pieces, each as wide and as high as the others of its page:
/// what [`Grid`] puts together taken apart again.
///
/// Pages that were scanned two at a time are made single ones again:
///
/// ```
/// # use tinker_pdf::impose::{impose, Tiles};
/// # use tinker_pdf::{Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # for _ in 0..2 {
/// #     builder.add_page(800.0, 600.0, |page| page.fill_rect(450.0, 50.0, 300.0, 500.0, 0.5));
/// # }
/// # let scan = Document::open(builder.finish())?;
/// let halves = Tiles::of(2, 1).sheets(&scan, &[0, 1])?;
/// let single = Document::open(impose(&scan, &halves)?.save(&Default::default()))?;
/// assert_eq!(single.page_count(), 4);
/// assert_eq!(single.page(0).ok_or("no page")?.crop_box(), (0.0, 0.0, 400.0, 600.0));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tiles {
    /// How many pieces there are side by side.
    pub columns: u32,
    /// How many there are one above the other.
    pub rows: u32,
    /// Which piece comes after which.
    pub order: Order,
    /// Whether the first column is the one at the right.
    pub right_to_left: bool,
}

impl Tiles {
    /// So many pieces side by side and one above the other, a row of them after
    /// the one above it, each from the left to the right.
    #[must_use]
    pub fn of(columns: u32, rows: u32) -> Tiles {
        Tiles {
            columns,
            rows,
            order: Order::Rows,
            right_to_left: false,
        }
    }

    /// The pieces of the pages of `document` at the places `pages`, counted
    /// from zero, those of one page after those of the one before it.
    ///
    /// # Errors
    ///
    /// [`ImposeError`].
    pub fn sheets(&self, document: &Document, pages: &[u32]) -> Result<Vec<Sheet>, ImposeError> {
        settings(&[
            ("number of columns", self.columns > 0),
            ("number of rows", self.rows > 0),
        ])?;
        let pages = shown(document, pages)?;
        let many = [self.columns, self.rows];
        let each = u64::from(self.columns) * u64::from(self.rows);
        let mut sheets = Vec::with_capacity(room_for(each.checked_mul(pages.len() as u64))?);
        for page in pages {
            let [across, up] = many.map(f64::from);
            for place in 0..each {
                let [column, row] = self.order.place(place, many, self.right_to_left);
                // Each edge a part of the page's size, so that two pieces meet.
                let edges = |place: f64, many: f64, size: f64| {
                    [size * place / many, size * (place + 1.0) / many]
                };
                let [left, right] = edges(column, across, page.size[0]);
                let [bottom, top] = edges(row, up, page.size[1]);
                let paper = PaperSize {
                    width: right - left,
                    height: top - bottom,
                };
                if !is_paper(paper) {
                    return Err(ImposeError::NoRoom);
                }
                sheets.push(Sheet {
                    paper,
                    pages: vec![PlacedPage {
                        page: page.page,
                        matrix: [1.0, 0.0, 0.0, 1.0, -left, -bottom],
                        within: None,
                    }],
                    marks: Vec::new(),
                    trim: None,
                });
            }
        }
        Ok(sheets)
    }
}

/// How large a [`Poster`] is.
///
/// ```
/// # use tinker_pdf::geometry::PaperSize;
/// # use tinker_pdf::impose::{Poster, PosterSize};
/// # use tinker_pdf::{Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(595.0, 842.0, |_| {});
/// # let document = Document::open(builder.finish())?;
/// // How many sheets a page takes that is to be twice as large, and one as large as A2.
/// let sheets = |size: PosterSize| Poster::of(size, PaperSize::A4).sheets(&document, &[0]);
/// let a2 = PaperSize::millimetres(420.0, 594.0);
/// assert_eq!(sheets(PosterSize::Times(2.0))?.len(), sheets(PosterSize::Within(a2))?.len());
/// assert_eq!(sheets(PosterSize::Sheets { columns: 2, rows: 2 })?.len(), 4);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PosterSize {
    /// So many times as large as the page.
    Times(f64),
    /// As large as fits on paper of this size, standing or lying as the page
    /// does.
    Within(PaperSize),
    /// As large as fits on so many sheets put together.
    Sheets {
        /// How many there are side by side.
        columns: u32,
        /// How many there are one above the other.
        rows: u32,
    },
}

/// Pages larger than the paper they are printed on: each on as many sheets as
/// it takes, which have a strip in common with their neighbours to be put
/// together by.
///
/// A page on four sheets, to be cut and glued on a strip of a centimetre and a half:
///
/// ```
/// # use tinker_pdf::geometry::PaperSize;
/// # use tinker_pdf::impose::{impose, Poster, PosterSize};
/// # use tinker_pdf::{Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(595.0, 842.0, |page| page.fill_rect(50.0, 50.0, 495.0, 742.0, 0.5));
/// # let document = Document::open(builder.finish())?;
/// let size = PosterSize::Sheets { columns: 2, rows: 2 };
/// let poster = Poster { overlap: 42.5, ..Poster::of(size, PaperSize::A4) };
/// let sheets = poster.sheets(&document, &[0])?;
/// assert_eq!(sheets.len(), 4);
/// assert!(sheets.iter().all(|sheet| !sheet.marks.is_empty()), "marks to cut and glue it by");
/// let printed = impose(&document, &sheets)?;
/// assert_eq!(printed.page_count(), 4);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Poster {
    /// How large a page is when its sheets are put together.
    pub size: PosterSize,
    /// How large each sheet is.
    pub paper: PaperSize,
    /// Whether the paper is turned where a page takes fewer sheets so, or, on a
    /// number of sheets that is given, is larger.
    pub turns: bool,
    /// How much of each sheet stays blank at its sides.
    pub margins: Insets,
    /// How wide a strip of what a sheet shows its neighbour shows as well, in
    /// points.
    pub overlap: f64,
    /// Where the page stands on what the sheets show together, as parts of the
    /// width and the height it leaves: at `[0.0, 1.0]` in the upper left corner,
    /// and at `[0.5, 0.5]` in the middle.
    pub at: [f64; 2],
    /// Whether the margins have marks: crop marks at the corners of what a
    /// sheet shows, and registration marks in the middle of each strip that two
    /// sheets have in common, at both of its ends.
    pub marks: bool,
}

impl Poster {
    /// A poster of this size on sheets of `paper`, whichever way round takes
    /// fewer of them, with marks in margins of ten millimetres and strips as
    /// wide in common.
    #[must_use]
    pub fn of(size: PosterSize, paper: PaperSize) -> Poster {
        Poster {
            size,
            paper,
            turns: true,
            margins: Insets::all(MARKS),
            overlap: MARKS,
            at: [0.5; 2],
            marks: true,
        }
    }

    /// The sheets of the pages of `document` at the places `pages`, counted
    /// from zero: those of one page after those of the one before it, a row of
    /// them after the one above it, each from the left to the right.
    ///
    /// # Errors
    ///
    /// [`ImposeError`].
    pub fn sheets(&self, document: &Document, pages: &[u32]) -> Result<Vec<Sheet>, ImposeError> {
        self.check()?;
        let ways = [self.paper, self.paper.turned()];
        let ways = if self.turns { &ways[..] } else { &ways[..1] };
        let mut sheets = Vec::new();
        for page in shown(document, pages)? {
            let ways = ways
                .iter()
                .filter_map(|paper| self.spread(page.size, *paper));
            let mut best: Option<Spread> = None;
            for way in ways {
                if best.as_ref().is_none_or(|had| way.is_better_than(had)) {
                    best = Some(way);
                }
            }
            let spread = best.ok_or(ImposeError::NoRoom)?;
            let count = spread.count();
            let all = room_for(count.checked_add(sheets.len() as u64))?;
            sheets.reserve(all - sheets.len());
            for place in 0..count {
                let at = Order::Rows.place(place, spread.many, false);
                sheets.push(self.sheet(page, &spread, at));
            }
        }
        Ok(sheets)
    }

    /// How the sheets of a page of this size are laid on `paper`, or `None`
    /// where there is no room on it for more than what they have in common.
    fn spread(&self, size: [f64; 2], paper: PaperSize) -> Option<Spread> {
        let Insets {
            left,
            bottom,
            right,
            top,
        } = self.margins;
        let shown = [paper.width - left - right, paper.height - bottom - top];
        let step = shown.map(|side| side - self.overlap);
        if step.iter().any(|side| *side <= NEAR) {
            return None;
        }
        let across = |axis: usize, many: u32| shown[axis] + f64::from(many - 1) * step[axis];
        let (times, many) = match self.size {
            PosterSize::Sheets { columns, rows } => {
                let all = [across(0, columns), across(1, rows)];
                (fitting(size, all), Some([columns, rows]))
            }
            PosterSize::Within(paper) => {
                let paper = paper.like(size);
                (fitting(size, [paper.width, paper.height]), None)
            }
            PosterSize::Times(times) => (times, None),
        };
        let needed = |axis: usize| {
            let beyond = times * size[axis] - shown[axis] - NEAR;
            1.0 + (beyond / step[axis]).ceil().max(0.0)
        };
        let is_given = many.is_some();
        // More than there are numbers for is more than there may be.
        let many = many.unwrap_or_else(|| [0, 1].map(|axis| needed(axis) as u32));
        Some(Spread {
            paper,
            shown: Rect {
                x0: left,
                y0: bottom,
                x1: left + shown[0],
                y1: bottom + shown[1],
            },
            step,
            all: [across(0, many[0]), across(1, many[1])],
            many,
            is_given,
            times,
        })
    }

    /// The sheet in this column from the left and row from the bottom.
    fn sheet(&self, page: Shown, spread: &Spread, [column, row]: [f64; 2]) -> Sheet {
        let shown = spread.shown;
        // Where the page's corner is on what the sheets show together, whose
        // own is so far off this sheet's.
        let corner = |axis: usize, from: f64, at: f64| {
            let left = spread.all[axis] - spread.times * page.size[axis];
            from + self.at[axis] * left - at * spread.step[axis]
        };
        let (x, y) = (corner(0, shown.x0, column), corner(1, shown.y0, row));
        let matrix = [spread.times, 0.0, 0.0, spread.times, x, y];
        let (_, within) = seen(page.size, matrix, shown);
        // The paper cuts what no margin is beside.
        let is_cut = self.margins != Insets::default();
        Sheet {
            paper: spread.paper,
            pages: vec![PlacedPage {
                page: page.page,
                matrix,
                within: within.filter(|_| is_cut),
            }],
            marks: if self.marks {
                self.marks(spread, [column, row])
            } else {
                Vec::new()
            },
            trim: is_cut.then_some(shown),
        }
    }

    /// The marks in the margins of the sheet in this column from the left and
    /// row from the bottom: none in a margin there is no room in.
    fn marks(&self, spread: &Spread, [column, row]: [f64; 2]) -> Vec<Mark> {
        let shown = spread.shown;
        let margins = self.margins;
        // Each side of what the sheet shows, and how far the marks beside it
        // reach from it.
        let reach = |margin: f64| margin.min(MARKS);
        let upright = [
            (shown.x0, -reach(margins.left)),
            (shown.x1, reach(margins.right)),
        ];
        let level = [
            (shown.y0, -reach(margins.bottom)),
            (shown.y1, reach(margins.top)),
        ];
        let has_room = |(_, reach): &&(f64, f64)| reach.abs() > NEAR;
        let mut marks = Vec::new();
        for (y, reach) in level.iter().filter(has_room) {
            let [from, to] = [0.25, 0.75].map(|part| y + part * reach);
            marks.extend(upright.map(|(x, _)| Mark::Crop {
                from: [x, from],
                to: [x, to],
            }));
        }
        for (x, reach) in upright.iter().filter(has_room) {
            let [from, to] = [0.25, 0.75].map(|part| x + part * reach);
            marks.extend(level.map(|(y, _)| Mark::Crop {
                from: [from, y],
                to: [to, y],
            }));
        }
        // The middle of the strip a sheet has in common with the one before it
        // and with the one after it, where there is one.
        let strips = |at: f64, many: u32, from: f64, to: f64| {
            let before = (at > 0.0).then_some(from + self.overlap / 2.0);
            let after = (at + 1.0 < f64::from(many)).then_some(to - self.overlap / 2.0);
            [before, after].into_iter().flatten()
        };
        for x in strips(column, spread.many[0], shown.x0, shown.x1) {
            marks.extend(
                level
                    .iter()
                    .filter(has_room)
                    .map(|(y, reach)| Mark::Registration {
                        center: [x, y + reach / 2.0],
                        radius: reach.abs() / 6.0,
                    }),
            );
        }
        for y in strips(row, spread.many[1], shown.y0, shown.y1) {
            marks.extend(
                upright
                    .iter()
                    .filter(has_room)
                    .map(|(x, reach)| Mark::Registration {
                        center: [x + reach / 2.0, y],
                        radius: reach.abs() / 6.0,
                    }),
            );
        }
        marks
    }

    fn check(&self) -> Result<(), ImposeError> {
        let is_size = match self.size {
            PosterSize::Times(times) => Scale::Times(times).is_a_size(),
            PosterSize::Within(paper) => is_paper(paper),
            PosterSize::Sheets { columns, rows } => columns > 0 && rows > 0,
        };
        settings(&[
            ("size", is_size),
            ("paper", is_paper(self.paper)),
            ("margin", are_margins(self.margins)),
            ("overlap", is_length(self.overlap)),
            ("place", are_parts(self.at)),
        ])
    }
}

/// How a page of a [`Poster`] is spread over sheets.
struct Spread {
    paper: PaperSize,
    /// What each sheet shows something in: all but its margins.
    shown: Rect,
    /// How far it is from what a sheet shows to what the next one does.
    step: [f64; 2],
    /// How wide and how high what all of them show together is.
    all: [f64; 2],
    /// How many there are side by side, and one above the other.
    many: [u32; 2],
    /// Whether that is as many as were asked for.
    is_given: bool,
    /// How many times as large as it is the page is.
    times: f64,
}

impl Spread {
    fn count(&self) -> u64 {
        let [columns, rows] = self.many.map(u64::from);
        columns * rows
    }

    /// Whether the page is larger so, on the sheets there are, or takes fewer
    /// of them, as large as it is to be.
    fn is_better_than(&self, other: &Spread) -> bool {
        match self.is_given {
            true => self.times > other.times,
            false => self.count() < other.count(),
        }
    }
}

/// A page to be laid on sheets: its place in its document, and how wide and
/// high it is shown.
#[derive(Clone, Copy)]
struct Shown {
    page: u32,
    size: [f64; 2],
}

/// The pages of `document` at `places`, where every one is there and shows
/// something.
fn shown(document: &Document, places: &[u32]) -> Result<Vec<Shown>, ImposeError> {
    if_arrived(document, || {
        let count = document.page_count();
        let pages = places.iter().map(|page| {
            let page = *page;
            let there = document.page(page);
            let (width, height) = there.ok_or(ImposeError::NoPage { page, count })?.size();
            let size = [width, height];
            match is_paper(PaperSize { width, height }) {
                true => Ok(Shown { page, size }),
                false => Err(ImposeError::Empty { page }),
            }
        });
        pages.collect()
    })
}

/// What of a page of this size is seen where `matrix` puts it, only what is in
/// `cell` being seen, and `cell` where that is not all of the page.
fn seen(size: [f64; 2], matrix: [f64; 6], cell: Rect) -> (Rect, Option<Rect>) {
    let [left, bottom, right, top] = turned([0.0, 0.0, size[0], size[1]], matrix);
    let seen = Rect {
        x0: left.max(cell.x0),
        y0: bottom.max(cell.y0),
        x1: right.min(cell.x1),
        y1: top.min(cell.y1),
    };
    let cut = [
        seen.x0 - left,
        seen.y0 - bottom,
        right - seen.x1,
        top - seen.y1,
    ];
    (seen, cut.iter().any(|by| *by > NEAR).then_some(cell))
}

/// How many times as large something of this size fits into `room`.
fn fitting(size: [f64; 2], room: [f64; 2]) -> f64 {
    (room[0] / size[0]).min(room[1] / size[1])
}

fn is_length(length: f64) -> bool {
    length.is_finite() && length >= 0.0
}

fn are_margins(margins: Insets) -> bool {
    let sides = [margins.left, margins.bottom, margins.right, margins.top];
    sides.into_iter().all(is_length)
}

fn is_paper(paper: PaperSize) -> bool {
    let sides = [paper.width, paper.height];
    sides.iter().all(|side| side.is_finite() && *side > NEAR)
}

/// Refuses the first of some settings that cannot be used, by its name.
fn settings(settings: &[(&'static str, bool)]) -> Result<(), ImposeError> {
    match settings.iter().find(|(_, usable)| !usable) {
        Some((which, _)) => Err(ImposeError::Setting(which)),
        None => Ok(()),
    }
}

/// `sheets`, where a document can have as many pages.
fn room_for(sheets: Option<u64>) -> Result<usize, ImposeError> {
    let sheets = sheets.and_then(|sheets| usize::try_from(sheets).ok());
    let sheets = sheets.filter(|sheets| *sheets <= MAX_PAGES);
    sheets.ok_or(ImposeError::TooMany)
}

/// Draws `sheets` as the pages of a new document, with the pages of `document`
/// that stand on them.
///
/// ```
/// use tinker_pdf::geometry::PaperSize;
/// use tinker_pdf::impose::{impose, Grid};
/// use tinker_pdf::{Document, WriteOptions};
///
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # for _ in 0..8 {
/// #     builder.add_page(640.0, 360.0, |page| page.fill_rect(20.0, 20.0, 600.0, 320.0, 0.5));
/// # }
/// # let slides = Document::open(builder.finish())?;
/// // Eight slides, six to a page.
/// let pages: Vec<u32> = (0..slides.page_count()).collect();
/// let sheets = Grid::n_up(6, PaperSize::A4).sheets(&slides, &pages)?;
/// let handout = impose(&slides, &sheets)?;
/// let handout = Document::open(handout.save(&WriteOptions::default()))?;
/// assert_eq!(handout.page_count(), 2);
/// # Ok(())
/// # }
/// ```
///
/// A page stands on a sheet as it is shown: within its crop box, turned as it
/// is, and with what is seen of its annotations over it. That is a picture: its
/// links and its fields do nothing there, and what of it is in a layer is in
/// one of the new document's. What it draws is written once, on however many
/// sheets it stands. Of what a document has besides its pages the new one keeps
/// the title, the author, the subject, the keywords, the language and the output
/// intents, and nothing that says where in the old one something was: no outline,
/// no page labels, no structure and no form.
///
/// # Errors
///
/// [`ImposeError`].
pub fn impose(document: &Document, sheets: &[Sheet]) -> Result<DocumentEditor, ImposeError> {
    if sheets.is_empty() {
        return Err(ImposeError::NoSheets);
    }
    if_arrived(document, || imposed(document, sheets))
}

/// What `read` answers of `document`, unless something it asked for has not arrived.
fn if_arrived<T>(
    document: &Document,
    read: impl FnOnce() -> Result<T, ImposeError>,
) -> Result<T, ImposeError> {
    let since = document.inner.misses().from_now();
    let answer = read();
    match since.missed() {
        Some(miss) => Err(ImposeError::Unreadable(OpenError::SourceUnavailable(miss))),
        None => answer,
    }
}

/// [`impose`] of what is there of `document`.
fn imposed(document: &Document, sheets: &[Sheet]) -> Result<DocumentEditor, ImposeError> {
    let mut builder = DocumentBuilder::new();
    let about = document.metadata();
    for (key, text) in [
        (&b"Title"[..], about.title),
        (b"Author", about.author),
        (b"Subject", about.subject),
        (b"Keywords", about.keywords),
    ] {
        if let Some(text) = text {
            builder.set_info(key, &text);
        }
    }
    let language = document.language();
    if let Some(language) = language.filter(|language| is_language_tag(language)) {
        builder.set_language(&language);
    }
    let mut marks = sheets.iter().flat_map(|sheet| &sheet.marks);
    if marks.any(Mark::is_a_printers) {
        // Each plate's ink where there is a tint: black, where they are one.
        let tint = Function::Exponential {
            domain: [0.0, 1.0],
            c0: vec![1.0],
            c1: vec![0.0],
            n: 1.0,
        };
        builder.add_separation_color_space(EVERY_PLATE, b"All", DeviceSpace::Gray, &tint);
    }
    for sheet in sheets {
        sheet.draw(document, &mut builder)?;
    }
    let is_encrypted = builder.holds_encrypted();
    let made = Document::open(builder.finish()).map_err(ImposeError::Unreadable)?;
    let mut editor = made.editor();
    editor.take_output_intents(&document.inner);
    if is_encrypted {
        editor.note_encrypted_source();
    }
    Ok(editor)
}

impl Sheet {
    /// Draws it as the next page of a new document.
    fn draw(&self, document: &Document, builder: &mut DocumentBuilder) -> Result<(), ImposeError> {
        let mut content = String::new();
        // A page that stands on it twice is one of its resources.
        let mut names: HashMap<u32, String> = HashMap::new();
        for placed in &self.pages {
            let page = placed.page;
            let within = placed.within;
            let within = within.map(|r| [r.x0, r.y0, r.width(), r.height()]);
            let mut numbers = placed.matrix.iter().chain(within.iter().flatten());
            if !numbers.all(|number| number.is_finite()) {
                return Err(ImposeError::Setting("place"));
            }
            let known = names.len();
            let name = match names.entry(page) {
                Entry::Occupied(name) => name.into_mut(),
                Entry::Vacant(free) => {
                    let name = format!("Page{known}");
                    let shown = builder.add_placed_page(name.as_bytes(), &document.inner, page);
                    if shown.is_none() {
                        let count = document.page_count();
                        return Err(match page < count {
                            true => ImposeError::Empty { page },
                            false => ImposeError::NoPage { page, count },
                        });
                    }
                    free.insert(name)
                }
            };
            content.push_str("q ");
            if let Some([x, y, width, height]) = within {
                let _ = write!(content, "{x} {y} {width} {height} re W n ");
            }
            let [a, b, c, d, e, f] = placed.matrix;
            let _ = writeln!(content, "{a} {b} {c} {d} {e} {f} cm /{name} Do Q");
        }
        settings(&[("paper", is_paper(self.paper))])?;
        let mut page = builder.begin_page(self.paper.width, self.paper.height);
        page.raw(content.trim_end().as_bytes());
        let (cut, borders): (Vec<&Mark>, Vec<&Mark>) =
            self.marks.iter().partition(|mark| mark.is_a_printers());
        let mut drawn = borders.iter().all(|mark| mark.draw(&mut page));
        if !cut.is_empty() {
            page.set_stroke_tint(EVERY_PLATE, &[1.0]);
            drawn &= cut.iter().all(|mark| mark.draw(&mut page));
        }
        settings(&[("mark", drawn)])?;
        if let Some(Rect { x0, y0, x1, y1 }) = self.trim {
            settings(&[("trim", [x0, y0, x1, y1].iter().all(|side| side.is_finite()))])?;
            page.set_trim_box(x0, y0, x1, y1);
        }
        builder.push_page(page);
        builder.clear_placed_pages();
        Ok(())
    }
}

impl Mark {
    /// Whether it is there for whoever prints the sheet and cuts it, and is on
    /// every plate.
    fn is_a_printers(&self) -> bool {
        !matches!(self, Mark::Border { .. })
    }

    /// Draws it, in the stroking colour in force. Returns whether its numbers
    /// are a mark's.
    fn draw(&self, page: &mut PageBuilder) -> bool {
        let (path, width) = match *self {
            Mark::Border { around, width } => {
                let size = [around.width(), around.height()];
                let path = Path::new().rectangle(around.x0, around.y0, size[0], size[1]);
                (path, width)
            }
            Mark::Crop { from, to } => (Path::new().line(from, to), HAIRLINE),
            Mark::Registration {
                center: [x, y],
                radius,
            } => {
                let reach = 1.5 * radius;
                let path = Path::new()
                    .circle([x, y], radius)
                    .line([x - reach, y], [x + reach, y])
                    .line([x, y - reach], [x, y + reach]);
                (path, HAIRLINE)
            }
        };
        page.draw(&path, &PathStyle::stroked(Stroke::of_width(width)))
    }
}

/// Why sheets were not laid out, or not drawn.
///
/// ```
/// # use tinker_pdf::geometry::{Insets, PaperSize};
/// # use tinker_pdf::impose::{Grid, ImposeError};
/// # use tinker_pdf::{Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(595.0, 842.0, |_| {});
/// # let document = Document::open(builder.finish())?;
/// let grid = Grid::n_up(2, PaperSize::A4);
/// // Its places are counted from zero, so that a document of one page has no page 1.
/// let refused = grid.sheets(&document, &[0, 1]);
/// assert!(matches!(refused, Err(ImposeError::NoPage { page: 1, count: 1 })));
/// let narrow = Grid { margins: Insets::all(400.0), ..grid };
/// assert!(matches!(narrow.sheets(&document, &[0]), Err(ImposeError::NoRoom)));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug)]
#[non_exhaustive]
pub enum ImposeError {
    /// The document has no page at a place that was given.
    ///
    /// Remedy: name pages that the document has. Pages count from 0.
    NoPage {
        /// The place, counted from zero.
        page: u32,
        /// How many pages it has.
        count: u32,
    },
    /// A page shows nothing: its crop box has no area.
    ///
    /// Remedy: give the page a crop box with an area, or leave the page out.
    Empty {
        /// Its place, counted from zero.
        page: u32,
    },
    /// A setting, which this names, is no number, or not one a sheet can be
    /// laid out or drawn with.
    ///
    /// Remedy: give the setting that is named a value that a sheet can be laid
    /// out with.
    Setting(&'static str),
    /// What stays blank of a sheet leaves no room for a page.
    ///
    /// Remedy: make the margins or the marks smaller, or the sheet larger.
    NoRoom,
    /// There would be more sheets than a document can have pages.
    ///
    /// Remedy: lay out fewer pages at a time, or more on one sheet.
    TooMany,
    /// There are no sheets to draw.
    ///
    /// Remedy: give one page at least.
    NoSheets,
    /// The new document could not be read, or something of the pages has not arrived
    /// ([`OpenError::SourceUnavailable`]).
    Unreadable(OpenError),
}

impl core::fmt::Display for ImposeError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            ImposeError::NoPage { page, count } => write!(
                f,
                "there is no page {} in a document of {count}",
                u64::from(*page) + 1
            ),
            ImposeError::Empty { page } => write!(
                f,
                "page {} shows nothing that could be placed on a sheet",
                u64::from(*page) + 1
            ),
            ImposeError::Setting(which) => {
                write!(f, "no sheet can be made with this {which}")
            }
            ImposeError::NoRoom => f.write_str("there is no room for a page on such a sheet"),
            ImposeError::TooMany => {
                f.write_str("there would be more sheets than a document can have pages")
            }
            ImposeError::NoSheets => f.write_str("there is no sheet to draw"),
            ImposeError::Unreadable(error) => {
                write!(f, "the sheets cannot be read: {error}")
            }
        }
    }
}

impl std::error::Error for ImposeError {}
