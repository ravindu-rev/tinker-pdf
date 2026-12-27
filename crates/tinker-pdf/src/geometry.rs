//! The geometry of a document's pages: the boxes they have, how large they are
//! and what is on them, where they are measured from, and what they take from
//! the page tree.
//!
//! Feature documentation: `docs/features/editing.md`, *Page geometry*.
//!
//! Every function here takes pages by their places in the document, counted
//! from zero, in any order and as often as they are named: what
//! [`PageRanges::pages`](crate::page_ranges::PageRanges::pages) gives. It
//! changes all of them or none, a page that the document has at several places
//! only at the ones named, and returns the places of those it changed.
//!
//! # What goes along with a page
//!
//! A page that is moved in its space draws what it drew, and whatever the
//! document says of a place on it, it says of the same place then: the
//! annotations and links of the page, its viewports, the destinations that
//! lead to it, the articles that run over it, and what the structure of a
//! tagged document says of where its elements are.

use std::collections::BTreeSet;

use tinker_pdf_content::Matrix;
use tinker_pdf_cos::pages::{self, Page};
use tinker_pdf_cos::{DocumentEditor, Object, OpenError, PageBoundary, PageLayout, Rect};

use crate::placing::{are_parts, Placing};
use crate::stamps::{part_pages, shown_in, to_shown, turned};

pub use crate::placing::Scale;

/// How far something is from each side of a page or of a box on it, the page
/// as it is shown, in points, whatever the page's `/UserUnit`. Less than
/// nothing is as far outside.
///
/// Room for the binding at the left of a page, and as much as everywhere else at the other sides:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, WriteOptions};
/// use tinker_pdf::geometry::{add_margins, Insets};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// let margins = Insets { left: 36.0, ..Insets::all(9.0) };
/// add_margins(&mut editor, &[0], margins)?;
/// let bound = Document::open(editor.save(&WriteOptions::default()))?;
/// assert_eq!(bound.page(0).ok_or("no page")?.size(), (245.0, 118.0));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Insets {
    /// From the left side.
    pub left: f64,
    /// From the bottom.
    pub bottom: f64,
    /// From the right side.
    pub right: f64,
    /// From the top.
    pub top: f64,
}

impl Insets {
    /// As far from every side.
    #[must_use]
    pub fn all(by: f64) -> Insets {
        Insets {
            left: by,
            bottom: by,
            right: by,
            top: by,
        }
    }

    /// The same in `page`'s space: from its own sides, before `/Rotate` turns
    /// it clockwise to be shown, and in its units, each `/UserUnit` points.
    fn within(self, page: &Page) -> Insets {
        let sides = [self.left, self.bottom, self.right, self.top];
        let [left, bottom, right, top] = sides.map(|side| side / page.user_unit);
        let [left, bottom, right, top] = match page.rotation {
            90 => [top, left, bottom, right],
            180 => [right, top, left, bottom],
            270 => [bottom, right, top, left],
            _ => [left, bottom, right, top],
        };
        Insets {
            left,
            bottom,
            right,
            top,
        }
    }

    fn are_numbers(self) -> bool {
        let sides = [self.left, self.bottom, self.right, self.top];
        sides.iter().all(|side| side.is_finite())
    }
}

/// Where a box of a page is to be.
///
/// The same strip of every page of a scan, wherever each page's own paper ends:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, PageBoundary, WriteOptions};
/// use tinker_pdf::geometry::{set_boxes, BoxExtent};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # builder.add_page(220.0, 110.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// let strip = BoxExtent::At([10.0, 20.0, 190.0, 60.0]);
/// set_boxes(&mut editor, &[0, 1], PageBoundary::CropBox, strip)?;
/// let scan = Document::open(editor.save(&WriteOptions::default()))?;
/// let sizes: Vec<_> = scan.pages().iter().map(|page| page.size()).collect();
/// assert_eq!(sizes, [(180.0, 40.0), (180.0, 40.0)]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum BoxExtent {
    /// At the same place on every page: the left side, the bottom, the right
    /// side and the top of a rectangle in the page's default user space, in
    /// its units.
    At([f64; 4]),
    /// So far within a box the page has.
    Inside {
        /// Which of its boxes.
        boundary: PageBoundary,
        /// How far within each side of it.
        by: Insets,
    },
}

impl BoxExtent {
    /// Where that is on `page`, or `None` where it leaves no room.
    fn on(&self, page: &Page) -> Option<Rect> {
        let rect = match *self {
            BoxExtent::At([x0, y0, x1, y1]) => Rect {
                x0: x0.min(x1),
                y0: y0.min(y1),
                x1: x0.max(x1),
                y1: y0.max(y1),
            },
            BoxExtent::Inside { boundary, by } => {
                let (had, by) = (page.boundary(boundary), by.within(page));
                Rect {
                    x0: had.x0 + by.left,
                    y0: had.y0 + by.bottom,
                    x1: had.x1 - by.right,
                    y1: had.y1 - by.top,
                }
            }
        };
        (rect.x0 < rect.x1 && rect.y0 < rect.y1).then_some(rect)
    }

    fn is_numbers(&self) -> bool {
        match self {
            BoxExtent::At(sides) => sides.iter().all(|side| side.is_finite()),
            BoxExtent::Inside { by, .. } => by.are_numbers(),
        }
    }
}

/// A size of paper, in points.
///
/// ```
/// use tinker_pdf::geometry::PaperSize;
///
/// let lying = PaperSize::named("A5").expect("a size").turned();
/// assert_eq!(lying, PaperSize::millimetres(210.0, 148.0));
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaperSize {
    /// How wide it is.
    pub width: f64,
    /// How high it is.
    pub height: f64,
}

impl PaperSize {
    /// 210 by 297 millimetres.
    pub const A4: PaperSize = PaperSize::millimetres(210.0, 297.0);
    /// 8.5 by 11 inches.
    ///
    /// The paper that a printer has in it, by the country that it stands in:
    ///
    /// ```
    /// use tinker_pdf::geometry::PaperSize;
    ///
    /// let paper = |country: &str| match country {
    ///     "CA" | "MX" | "US" => PaperSize::LETTER,
    ///     _ => PaperSize::A4,
    /// };
    /// assert_eq!(paper("US"), PaperSize::inches(8.5, 11.0));
    /// assert_eq!(paper("NZ"), PaperSize::millimetres(210.0, 297.0));
    /// ```
    pub const LETTER: PaperSize = PaperSize::inches(8.5, 11.0);

    /// So many millimetres wide and high.
    #[must_use]
    pub const fn millimetres(width: f64, height: f64) -> PaperSize {
        PaperSize {
            width: width * 72.0 / 25.4,
            height: height * 72.0 / 25.4,
        }
    }

    /// So many inches wide and high.
    #[must_use]
    pub const fn inches(width: f64, height: f64) -> PaperSize {
        PaperSize {
            width: width * 72.0,
            height: height * 72.0,
        }
    }

    /// The paper of that name, upright, whichever case it is written in: of
    /// ISO 216 `a0` to `a10` and `b0` to `b10`, of ISO 217 `ra0` to `ra4` and
    /// `sra0` to `sra4`, and `letter`, `legal`, `tabloid`, `executive` and
    /// `statement`. `None` for any other name.
    #[must_use]
    pub fn named(name: &str) -> Option<PaperSize> {
        let same = |known: &str| known.eq_ignore_ascii_case(name);
        let metric = |&(known, width, height): &(&str, f64, f64)| {
            same(known).then(|| PaperSize::millimetres(width, height))
        };
        let inches = |&(known, width, height): &(&str, f64, f64)| {
            same(known).then(|| PaperSize::inches(width, height))
        };
        let found = MILLIMETRES.iter().find_map(metric);
        found.or_else(|| INCHES.iter().find_map(inches))
    }

    /// The same paper the other way up: as wide as this is high.
    #[must_use]
    pub fn turned(self) -> PaperSize {
        PaperSize {
            width: self.height,
            height: self.width,
        }
    }

    /// The same paper upright for something `shown` as large that is higher
    /// than it is wide, and on its side for something that is wider.
    pub(crate) fn like(self, [width, height]: [f64; 2]) -> PaperSize {
        match (width - height) * (self.width - self.height) < 0.0 {
            true => self.turned(),
            false => self,
        }
    }
}

/// Paper upright, by its name, in millimetres.
const MILLIMETRES: [(&str, f64, f64); 32] = [
    ("a0", 841.0, 1189.0),
    ("a1", 594.0, 841.0),
    ("a2", 420.0, 594.0),
    ("a3", 297.0, 420.0),
    ("a4", 210.0, 297.0),
    ("a5", 148.0, 210.0),
    ("a6", 105.0, 148.0),
    ("a7", 74.0, 105.0),
    ("a8", 52.0, 74.0),
    ("a9", 37.0, 52.0),
    ("a10", 26.0, 37.0),
    ("b0", 1000.0, 1414.0),
    ("b1", 707.0, 1000.0),
    ("b2", 500.0, 707.0),
    ("b3", 353.0, 500.0),
    ("b4", 250.0, 353.0),
    ("b5", 176.0, 250.0),
    ("b6", 125.0, 176.0),
    ("b7", 88.0, 125.0),
    ("b8", 62.0, 88.0),
    ("b9", 44.0, 62.0),
    ("b10", 31.0, 44.0),
    ("ra0", 860.0, 1220.0),
    ("ra1", 610.0, 860.0),
    ("ra2", 430.0, 610.0),
    ("ra3", 305.0, 430.0),
    ("ra4", 215.0, 305.0),
    ("sra0", 900.0, 1280.0),
    ("sra1", 640.0, 900.0),
    ("sra2", 450.0, 640.0),
    ("sra3", 320.0, 450.0),
    ("sra4", 225.0, 320.0),
];

/// Paper upright, by its name, in inches.
const INCHES: [(&str, f64, f64); 5] = [
    ("letter", 8.5, 11.0),
    ("legal", 8.5, 14.0),
    ("tabloid", 11.0, 17.0),
    ("executive", 7.25, 10.5),
    ("statement", 5.5, 8.5),
];

/// How pages are put on other paper, or otherwise on the paper they are on:
/// [`resize`].
///
/// A page printed small in the upper right corner of a sheet, so that there is room for notes:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, WriteOptions};
/// use tinker_pdf::geometry::{resize, PaperSize, Resize, Scale};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// let how = Resize {
///     turns: false,
///     scale: Scale::Within(0.5),
///     at: [1.0, 1.0],
///     ..Resize::to(PaperSize::LETTER)
/// };
/// resize(&mut editor, &[0], &how)?;
/// let sheet = Document::open(editor.save(&WriteOptions::default()))?;
/// assert_eq!(sheet.page(0).ok_or("no page")?.size(), (612.0, 792.0));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Resize {
    /// How large the pages are shown afterwards: `None` for as large as each
    /// is.
    pub paper: Option<PaperSize>,
    /// Whether the paper is turned to lie for a page that is wider than it is
    /// high and to stand for one that is higher, whichever it does as given.
    pub turns: bool,
    /// How large what a page shows is on the paper.
    pub scale: Scale,
    /// Where on the paper that stands, as parts of the width and the height it
    /// leaves: at `[0.0, 0.0]` in the lower left corner, at `[1.0, 1.0]` in the
    /// upper right one, and at `[0.5, 0.5]` in the middle.
    pub at: [f64; 2],
}

impl Resize {
    /// On `paper`, which stands or lies as each page does, as large as fits
    /// and in the middle.
    #[must_use]
    pub fn to(paper: PaperSize) -> Resize {
        Resize {
            paper: Some(paper),
            turns: true,
            scale: Scale::Within(1.0),
            at: [0.5; 2],
        }
    }

    /// `times` as large about the middle of the page, which is as large as it
    /// was.
    ///
    /// A page whose text is small, made easier to read on the paper that it is on:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder, WriteOptions};
    /// use tinker_pdf::geometry::{resize, Resize};
    ///
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_base_font(b"F", b"Helvetica");
    /// # builder.add_page(200.0, 100.0, |page| page.text(b"F", 8.0, 80.0, 48.0, "Tides"));
    /// # let mut editor = Document::open(builder.finish())?.editor();
    /// resize(&mut editor, &[0], &Resize::zoom(1.5))?;
    /// let read = Document::open(editor.save(&WriteOptions::default()))?;
    /// let page = read.page(0).ok_or("no page")?;
    /// assert_eq!(page.size(), (200.0, 100.0));
    /// assert_eq!(page.text().lines()[0].size, 12.0, "it was 8");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn zoom(times: f64) -> Resize {
        Resize {
            paper: None,
            turns: false,
            scale: Scale::Times(times),
            at: [0.5; 2],
        }
    }
}

/// What a page draws in the bleed it is given ([`add_bleed`]).
///
/// A cover whose colour goes to its edge, made ready to be cut there:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, RenderOptions, WriteOptions};
/// use tinker_pdf::geometry::{add_bleed, Bleed, Insets};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| page.raw(b"0.2 0.3 0.6 rg 0 0 200 100 re f"));
/// # let mut editor = Document::open(builder.finish())?.editor();
/// add_bleed(&mut editor, &[0], Insets::all(9.0), Bleed::Enlarged)?;
/// let cover = Document::open(editor.save(&WriteOptions::default()))?;
/// let page = cover.page(0).ok_or("no page")?;
/// assert_eq!((page.size(), page.trim_box()), ((218.0, 118.0), (9.0, 9.0, 209.0, 109.0)));
/// let picture = page.render(&RenderOptions::default());
/// assert_eq!(picture.is_unicolour(), Some(true), "the colour reaches the new edge");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Bleed {
    /// What it drew there before, beyond its trim box, seen or not: nothing,
    /// where it drew nothing.
    Drawn,
    /// What it draws within its trim box, made as much larger as covers the
    /// bleed, about the middle: what was at the edge is cut off then, and what
    /// was beyond it, a printer's marks among that, is not seen any more.
    Enlarged,
}

/// Why no page was changed.
///
/// A margin that somebody typed, and what is wrong with it:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder};
/// use tinker_pdf::geometry::{add_margins, GeometryError, Insets};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// let told = match add_margins(&mut editor, &[0], Insets::all(-60.0)) {
///     Err(GeometryError::NoRoom { page }) => format!("Nothing is left of page {}.", page + 1),
///     Err(other) => other.to_string(),
///     Ok(changed) => format!("{} pages have it.", changed.len()),
/// };
/// assert_eq!(told, "Nothing is left of page 1.");
/// assert!(!editor.is_dirty());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug)]
#[non_exhaustive]
pub enum GeometryError {
    /// A page was named that the document does not have.
    ///
    /// Remedy: name pages that the document has. Pages count from 0.
    NoPage {
        /// Its place, counted from zero.
        page: u32,
        /// How many pages the document has.
        count: u32,
    },
    /// A setting, which this names, is no number, or not one a page can be
    /// changed by.
    ///
    /// Remedy: give the setting that is named a value that a page can be
    /// changed by.
    Setting(&'static str),
    /// The box would have no room on a page, or nothing would be left of one.
    ///
    /// Remedy: give a margin that leaves something of the page.
    NoRoom {
        /// The page's place, counted from zero.
        page: u32,
    },
    /// The document as the editor has it could not be read.
    Unreadable(OpenError),
    /// What a page is could not be written.
    ///
    /// Remedy: repair the document first (`Document::repaired`), or open a
    /// whole copy of it.
    Page,
}

impl core::fmt::Display for GeometryError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            GeometryError::NoPage { page, count } => write!(
                f,
                "no page has the place {page}, counted from zero: the document has {count}"
            ),
            GeometryError::Setting(which) => write!(f, "no page can be changed by this {which}"),
            GeometryError::NoRoom { page } => write!(
                f,
                "there is no room for this on the page at the place {page}, counted from zero"
            ),
            GeometryError::Unreadable(error) => write!(f, "the document cannot be read: {error}"),
            GeometryError::Page => f.write_str("a page cannot be changed"),
        }
    }
}

impl std::error::Error for GeometryError {}

/// Gives pages the box `boundary`, at `extent`, in the place of the one they
/// have or inherit.
///
/// The box is stated as it comes out: one that reaches beyond the page's media
/// box counts as far as that does (14.11.2.1), and is not cut to it here. What
/// a page draws is not touched, and neither are its other boxes: one that it
/// does not state goes by the crop box, and that by the media box, so they may
/// be others afterwards.
///
/// # Errors
///
/// [`GeometryError`], and then nothing was changed.
///
/// Pages that are to be cut a little within their paper, said so to the printer:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, WriteOptions};
/// use tinker_pdf::geometry::{set_boxes, BoxExtent, Insets};
/// use tinker_pdf::PageBoundary;
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let document = Document::open(builder.finish())?;
/// # let mut editor = document.editor();
/// let pages: Vec<u32> = (0..document.page_count()).collect();
/// let cut = BoxExtent::Inside { boundary: PageBoundary::MediaBox, by: Insets::all(9.0) };
/// assert_eq!(set_boxes(&mut editor, &pages, PageBoundary::TrimBox, cut)?, pages);
/// let marked = Document::open(editor.save(&WriteOptions::default()))?;
/// assert_eq!(marked.page(0).ok_or("no page")?.trim_box(), (9.0, 9.0, 191.0, 91.0));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn set_boxes(
    editor: &mut DocumentEditor,
    pages: &[u32],
    boundary: PageBoundary,
    extent: BoxExtent,
) -> Result<Vec<u32>, GeometryError> {
    let _entry = editor.enter("geometry::set_boxes");
    if !extent.is_numbers() {
        return Err(GeometryError::Setting("extent"));
    }
    let mut boxes = Vec::new();
    for page in chosen(editor, pages)? {
        let page_at = page.index;
        let extent = extent.on(&page);
        let extent = extent.ok_or(GeometryError::NoRoom { page: page_at })?;
        boxes.push((page_at, extent));
    }
    editor.transaction(|editor| {
        let pages: Vec<u32> = boxes.iter().map(|(page, _)| *page).collect();
        part_pages(editor, &pages);
        for (page, Rect { x0, y0, x1, y1 }) in boxes {
            if !editor.set_page_boundary(page, boundary, x0, y0, x1, y1) {
                return Err(GeometryError::Page);
            }
        }
        Ok(pages)
    })
}

/// Has pages be measured from the lower left corner of their media boxes: that
/// is at 0, 0 afterwards, and every box of the page, what it draws, and what
/// goes along with it (see the [module](self)) is moved by as much.
///
/// A page whose media box starts there already is left as it is.
///
/// # Errors
///
/// [`GeometryError`], and then nothing was changed.
///
/// Pages of a scan that begin anywhere, for a program that takes it that they begin at 0, 0:
///
/// ```
/// # use tinker_pdf::{Document, WriteOptions};
/// use tinker_pdf::geometry::normalise_origins;
///
/// # let file = b"%PDF-1.7
/// # 1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj
/// # 2 0 obj << /Type /Pages /Count 1 /Kids [3 0 R] >> endobj
/// # 3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [-50 -20 150 80] >> endobj
/// # trailer << /Root 1 0 R >>
/// # ";
/// let document = Document::open(&file[..])?;
/// assert_eq!(document.page(0).ok_or("no page")?.media_box(), (-50.0, -20.0, 150.0, 80.0));
/// let mut editor = document.editor();
/// normalise_origins(&mut editor, &[0])?;
/// let moved = Document::open(editor.save(&WriteOptions::default()))?;
/// assert_eq!(moved.page(0).ok_or("no page")?.media_box(), (0.0, 0.0, 200.0, 100.0));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn normalise_origins(
    editor: &mut DocumentEditor,
    pages: &[u32],
) -> Result<Vec<u32>, GeometryError> {
    let _entry = editor.enter("geometry::normalise_origins");
    let pages = chosen(editor, pages)?.into_iter();
    let changes = pages.filter_map(|page| {
        let Rect { x0, y0, .. } = page.media_box;
        let moved = [1.0, 0.0, 0.0, 1.0, -x0, -y0];
        (x0 != 0.0 || y0 != 0.0).then_some((page.index, moved))
    });
    change(editor, changes.collect())
}

/// Makes pages `times` as large, with everything on them.
///
/// Every place in a page's space is so many times as far from its origin then,
/// and every length so many times as long, those that annotations, viewports
/// and the structure state among them. What a page shows it shows as before.
///
/// # Errors
///
/// [`GeometryError`], and then nothing was changed.
///
/// A plan that was drawn at half its size:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, RenderOptions, WriteOptions};
/// use tinker_pdf::geometry::scale;
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| page.raw(b"20 20 60 60 re f"));
/// # let mut editor = Document::open(builder.finish())?.editor();
/// scale(&mut editor, &[0], 2.0)?;
/// let plan = Document::open(editor.save(&WriteOptions::default()))?;
/// let page = plan.page(0).ok_or("no page")?;
/// assert_eq!(page.size(), (400.0, 200.0));
/// let marks = page.analysis(&RenderOptions::default()).marks.ok_or("it is empty")?;
/// assert_eq!(marks.points, (40.0, 40.0, 160.0, 160.0));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn scale(
    editor: &mut DocumentEditor,
    pages: &[u32],
    times: f64,
) -> Result<Vec<u32>, GeometryError> {
    let _entry = editor.enter("geometry::scale");
    if !Scale::Times(times).is_a_size() {
        return Err(GeometryError::Setting("scale"));
    }
    let pages = chosen(editor, pages)?.into_iter().filter(|_| times != 1.0);
    let changes = pages.map(|page| (page.index, [times, 0.0, 0.0, times, 0.0, 0.0]));
    change(editor, changes.collect())
}

/// Puts what pages show on other paper, or otherwise on the paper they are on:
/// scaled to a size of paper, as large as it is on a larger one, or magnified
/// on the page it is on.
///
/// ```
/// use tinker_pdf::geometry::{resize, PaperSize, Resize};
/// use tinker_pdf::{Document, WriteOptions};
///
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # builder.add_page(960.0, 540.0, |_| {});
/// # builder.add_page(960.0, 540.0, |_| {});
/// # let slides = builder.finish();
/// let document = Document::open(slides)?;
/// let mut editor = document.editor();
/// let pages: Vec<u32> = (0..document.page_count()).collect();
/// resize(&mut editor, &pages, &Resize::to(PaperSize::A4))?;
/// let printed = Document::open(editor.save(&WriteOptions::default()))?;
/// let (width, height) = printed.page(1).ok_or("no page")?.size();
/// assert_eq!((width.round(), height.round()), (842.0, 595.0), "it lies, as a slide does");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// What a page shows is what is seen of it: the paper beside it is blank,
/// whatever the page draws beyond its crop box, but for an annotation, which is
/// whole. The paper is the page's media box and its crop box, from the corner
/// its media box had, and is any other box that took in all that the page
/// showed; one that was a part of that is the same part of it.
///
/// # Errors
///
/// [`GeometryError`], and then nothing was changed.
pub fn resize(
    editor: &mut DocumentEditor,
    pages: &[u32],
    how: &Resize,
) -> Result<Vec<u32>, GeometryError> {
    let _entry = editor.enter("geometry::resize");
    let sides = how.paper.map(|paper| [paper.width, paper.height]);
    let sides = sides.into_iter().flatten();
    for (which, usable) in [
        (
            "paper",
            sides.into_iter().all(|side| Scale::Times(side).is_a_size()),
        ),
        ("scale", how.scale.is_a_size()),
        ("place", are_parts(how.at)),
    ] {
        if !usable {
            return Err(GeometryError::Setting(which));
        }
    }
    lay_out(editor, pages, |page| {
        let (width, height) = page.size();
        let shown = [width, height];
        let paper = how.paper.map_or(shown, |paper| {
            let paper = if how.turns { paper.like(shown) } else { paper };
            [paper.width, paper.height]
        });
        let placing = Placing {
            scale: how.scale,
            turn: (1.0, 0.0),
            at: how.at,
            offset: [0.0; 2],
        };
        (paper, placing.matrix(shown, paper))
    })
}

/// Adds blank paper to the sides of pages, or takes some of a page off where
/// that is less than nothing.
///
/// What a page shows is as large as it was, and nothing it draws beyond that is
/// seen on the paper that is added, as [`resize`] has it.
///
/// # Errors
///
/// [`GeometryError`], and then nothing was changed.
///
/// The white around a page cut off, a quarter of an inch left of it:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, RenderOptions, WriteOptions};
/// use tinker_pdf::geometry::{add_margins, Insets};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| page.raw(b"50 40 100 20 re f"));
/// # let document = Document::open(builder.finish())?;
/// let page = document.page(0).ok_or("no page")?;
/// let marks = page.analysis(&RenderOptions::default()).marks.ok_or("it is empty")?;
/// let (left, bottom, right, top) = marks.points;
/// let (width, height) = page.size();
/// let white = Insets {
///     left: 18.0 - left,
///     bottom: 18.0 - bottom,
///     right: 18.0 - (width - right),
///     top: 18.0 - (height - top),
/// };
/// let mut editor = document.editor();
/// add_margins(&mut editor, &[0], white)?;
/// let cut = Document::open(editor.save(&WriteOptions::default()))?;
/// assert_eq!(cut.page(0).ok_or("no page")?.size(), (136.0, 56.0));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn add_margins(
    editor: &mut DocumentEditor,
    pages: &[u32],
    by: Insets,
) -> Result<Vec<u32>, GeometryError> {
    let _entry = editor.enter("geometry::add_margins");
    if !by.are_numbers() {
        return Err(GeometryError::Setting("margin"));
    }
    lay_out(editor, pages, |page| {
        let (width, height) = page.size();
        let paper = [width + by.left + by.right, height + by.bottom + by.top];
        (paper, [1.0, 0.0, 0.0, 1.0, by.left, by.bottom])
    })
}

/// Gives pages a bleed (14.11.2.1), so far around their trim boxes: what is
/// printed beyond the edge a page is cut at, so that no paper is seen there
/// where the cut is not exact.
///
/// The bleed box is `by` outside the trim box, which the page states from then
/// on, and the media box and the crop box take it in: the page is as much larger
/// as it has no room for it.
///
/// # Errors
///
/// [`GeometryError`], and then nothing was changed.
///
/// A page whose colour was drawn beyond its edge already, where nobody saw it:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, WriteOptions};
/// use tinker_pdf::geometry::{add_bleed, Bleed, Insets};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| page.raw(b"0.2 0.3 0.6 rg -20 -20 240 140 re f"));
/// # let mut editor = Document::open(builder.finish())?.editor();
/// add_bleed(&mut editor, &[0], Insets::all(9.0), Bleed::Drawn)?;
/// let cover = Document::open(editor.save(&WriteOptions::default()))?;
/// let page = cover.page(0).ok_or("no page")?;
/// assert_eq!(page.bleed_box(), (0.0, 0.0, 218.0, 118.0), "all of the paper there is now");
/// assert_eq!(page.trim_box(), (9.0, 9.0, 209.0, 109.0), "where it will be cut");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn add_bleed(
    editor: &mut DocumentEditor,
    pages: &[u32],
    by: Insets,
    bleed: Bleed,
) -> Result<Vec<u32>, GeometryError> {
    let _entry = editor.enter("geometry::add_bleed");
    let sides = [by.left, by.bottom, by.right, by.top];
    if !by.are_numbers() || sides.iter().any(|side| *side < 0.0) {
        return Err(GeometryError::Setting("bleed"));
    }
    let mut layouts = Vec::new();
    for page in chosen(editor, pages)? {
        let (trim, by) = (page.trim_box, by.within(&page));
        let bled = Rect {
            x0: trim.x0 - by.left,
            y0: trim.y0 - by.bottom,
            x1: trim.x1 + by.right,
            y1: trim.y1 + by.top,
        };
        let media = around(page.media_box, bled);
        // Where the lower left corner of the media box was it is again.
        let (right, up) = (page.media_box.x0 - media.x0, page.media_box.y0 - media.y0);
        let moved = |rect: Rect| Rect {
            x0: rect.x0 + right,
            y0: rect.y0 + up,
            x1: rect.x1 + right,
            y1: rect.y1 + up,
        };
        let matrix = match bleed {
            Bleed::Drawn => Matrix::translate(right, up),
            Bleed::Enlarged => {
                let placing = Placing {
                    scale: Scale::Cover,
                    turn: (1.0, 0.0),
                    at: [0.5; 2],
                    offset: [bled.x0 + right, bled.y0 + up],
                };
                let within = [trim.width(), trim.height()];
                let covering = placing.matrix(within, [bled.width(), bled.height()]);
                Matrix::translate(-trim.x0, -trim.y0).then(&of_six(covering))
            }
        };
        let cut = bleed == Bleed::Enlarged && !holds(bled, media);
        layouts.push(PageLayout {
            page: page.index,
            matrix: six(matrix),
            boxes: vec![
                (PageBoundary::MediaBox, moved(media)),
                (PageBoundary::CropBox, moved(around(page.crop_box, bled))),
                (PageBoundary::BleedBox, moved(bled)),
                (PageBoundary::TrimBox, moved(trim)),
            ],
            cut: cut.then(|| moved(bled)),
        });
    }
    apply(editor, layouts)
}

/// Has pages draw what they draw the way a reader has turned them so far, and
/// ask for no turn any more: `/Rotate` (7.7.3.3) is 0.
///
/// A page is shown as it was, by a reader that turns pages and by one that does
/// not, and what is drawn on it from then on stands upright in its space. Its
/// media box has the lower left corner it had. An annotation that is not turned
/// with its page (12.5.3) stands where it stood.
///
/// # Errors
///
/// [`GeometryError`], and then nothing was changed.
///
/// A page that lies on its side and is turned by its reader, for a printer that turns none:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, WriteOptions};
/// use tinker_pdf::geometry::flatten_rotation;
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| {
/// #     page.raw(b"20 20 60 60 re f");
/// #     page.set_rotation(90);
/// # });
/// # let document = Document::open(builder.finish())?;
/// let turned = document.page(0).ok_or("no page")?;
/// assert_eq!((turned.rotation(), turned.size()), (90, (100.0, 200.0)));
/// let mut editor = document.editor();
/// flatten_rotation(&mut editor, &[0])?;
/// let upright = Document::open(editor.save(&WriteOptions::default()))?;
/// let upright = upright.page(0).ok_or("no page")?;
/// assert_eq!((upright.rotation(), upright.size()), (0, turned.size()));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn flatten_rotation(
    editor: &mut DocumentEditor,
    pages: &[u32],
) -> Result<Vec<u32>, GeometryError> {
    let _entry = editor.enter("geometry::flatten_rotation");
    let pages = chosen(editor, pages)?.into_iter();
    let pages: Vec<Page> = pages.filter(|page| page.rotation != 0).collect();
    let changes = pages.iter().map(|page| {
        let media = page.media_box;
        let turned = of_six(to_shown(media, page.rotation));
        let matrix = turned.then(&Matrix::translate(media.x0, media.y0));
        (page.index, six(matrix))
    });
    let changes = changes.collect();
    editor.transaction(|editor| {
        let changed = change(editor, changes)?;
        let back = pages
            .iter()
            .map(|page| (page.index, i64::from(page.rotation)));
        for (index, turn) in back {
            if !editor.rotate_page(index, -turn) {
                return Err(GeometryError::Page);
            }
        }
        Ok(changed)
    })
}

/// Has pages state what they have from the nodes of the page tree above them
/// (7.7.3.4): the media box, the crop box, the rotation and the resources. Each
/// is the page it was, and is so wherever else it is put.
///
/// The nodes keep what they state, which is what the other pages under them
/// have. A page that takes nothing from them is left as it is.
///
/// # Errors
///
/// [`GeometryError::NoPage`], and then nothing was changed.
///
/// A page that is to be read by itself, by a program that does not look above it:
///
/// ```
/// # use tinker_pdf::Document;
/// use tinker_pdf::geometry::flatten_inherited;
///
/// # let file = b"%PDF-1.7
/// # 1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj
/// # 2 0 obj << /Type /Pages /Count 1 /Kids [3 0 R] /MediaBox [0 0 200 100] >> endobj
/// # 3 0 obj << /Type /Page /Parent 2 0 R >> endobj
/// # trailer << /Root 1 0 R >>
/// # ";
/// let mut editor = Document::open(&file[..])?.editor();
/// assert!(editor.entry_at("/Root/Pages/Kids/0/MediaBox").is_err());
/// assert_eq!(flatten_inherited(&mut editor, &[0])?, [0]);
/// assert!(editor.entry_at("/Root/Pages/Kids/0/MediaBox").is_ok());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn flatten_inherited(
    editor: &mut DocumentEditor,
    pages: &[u32],
) -> Result<Vec<u32>, GeometryError> {
    let _entry = editor.enter("geometry::flatten_inherited");
    let places = places(editor, pages)?;
    Ok(editor.state_inherited(&places))
}

/// Takes the space of each page through a matrix, all of them or none.
fn change(
    editor: &mut DocumentEditor,
    changes: Vec<(u32, [f64; 6])>,
) -> Result<Vec<u32>, GeometryError> {
    let layouts = changes.into_iter().map(|(page, matrix)| PageLayout {
        page,
        matrix,
        boxes: Vec::new(),
        cut: None,
    });
    apply(editor, layouts.collect())
}

/// Lays pages out anew, all of them or none.
fn apply(editor: &mut DocumentEditor, layouts: Vec<PageLayout>) -> Result<Vec<u32>, GeometryError> {
    editor.transaction(|editor| {
        let pages: Vec<u32> = layouts.iter().map(|layout| layout.page).collect();
        part_pages(editor, &pages);
        match editor.lay_out_pages(&layouts) {
            true => Ok(pages),
            false => Err(GeometryError::Page),
        }
    })
}

/// How far apart two sides may be and be one: nothing closer is written.
const NEAR: f64 = 1e-6;

/// Puts what each of `pages` shows on paper: as wide and as high as `how` says
/// first for it, and there through the matrix it says next, which goes from the
/// lower left corner of the page as it is shown to that of the paper, in points.
fn lay_out(
    editor: &mut DocumentEditor,
    pages: &[u32],
    how: impl Fn(&Page) -> ([f64; 2], [f64; 6]),
) -> Result<Vec<u32>, GeometryError> {
    let mut layouts = Vec::new();
    for page in chosen(editor, pages)? {
        let (paper, matrix) = how(&page);
        let laid = on_paper(editor, &page, paper, matrix);
        let laid = laid.ok_or(GeometryError::NoRoom { page: page.index })?;
        // Paper of a page that was put on it once is as large as its file says,
        // which is not to the last digit.
        let stays = |rect: Rect, now: Rect| holds(rect, now) && holds(now, rect);
        let same = laid.cut.is_none()
            && stays(page.crop_box, moved(page.crop_box, &of_six(laid.matrix)))
            && laid
                .boxes
                .iter()
                .all(|&(boundary, now)| stays(page.boundary(boundary), now));
        if !same {
            layouts.push(laid);
        }
    }
    apply(editor, layouts)
}

/// Page `page` with what it shows on `paper`, through `matrix`, as [`lay_out`]
/// has them. `None` where nothing is left of it, or no number says where it is.
fn on_paper(
    editor: &DocumentEditor,
    page: &Page,
    paper: [f64; 2],
    [a, b, c, d, e, f]: [f64; 6],
) -> Option<PageLayout> {
    let unit = page.user_unit;
    let [width, height] = paper.map(|side| side / unit);
    let (width, height) = match page.rotation {
        90 | 270 => (height, width),
        _ => (width, height),
    };
    let Rect { x0, y0, .. } = page.media_box;
    let paper = Rect {
        x0,
        y0,
        x1: x0 + width,
        y1: y0 + height,
    };
    let put = of_six([a, b, c, d, e / unit, f / unit]);
    let matrix = of_six(to_shown(page.crop_box, page.rotation))
        .then(&put)
        .then(&of_six(shown_in(paper, page.rotation)));
    let room = width > NEAR && height > NEAR;
    if !(room && paper.is_finite() && matrix.is_finite()) {
        return None;
    }
    let shown = moved(page.crop_box, &matrix);
    // Where nothing is beside what is shown the edge of the paper is all that
    // cuts it.
    let cut = (!holds(shown, paper)).then_some(Rect {
        x0: if shown.x0 > paper.x0 + NEAR {
            shown.x0
        } else {
            paper.x0 - width
        },
        y0: if shown.y0 > paper.y0 + NEAR {
            shown.y0
        } else {
            paper.y0 - height
        },
        x1: if shown.x1 < paper.x1 - NEAR {
            shown.x1
        } else {
            paper.x1 + width
        },
        y1: if shown.y1 < paper.y1 - NEAR {
            shown.y1
        } else {
            paper.y1 + height
        },
    });
    let mut boxes = vec![
        (PageBoundary::MediaBox, paper),
        (PageBoundary::CropBox, paper),
    ];
    let stated = editor.get(page.reference);
    let stated = stated.as_ref().and_then(Object::as_dict)?;
    for boundary in [
        PageBoundary::BleedBox,
        PageBoundary::TrimBox,
        PageBoundary::ArtBox,
    ] {
        if stated.contains_key(editor.intern(boundary.key())) {
            let had = page.boundary(boundary);
            if holds(had, page.crop_box) {
                boxes.push((boundary, paper));
            } else if let Some(part) = had.intersect(&page.crop_box) {
                boxes.push((boundary, moved(part, &matrix)));
            }
        }
    }
    Some(PageLayout {
        page: page.index,
        matrix: six(matrix),
        boxes,
        cut,
    })
}

/// The box around `rect` through `matrix`.
fn moved(rect: Rect, matrix: &Matrix) -> Rect {
    let [x0, y0, x1, y1] = turned([rect.x0, rect.y0, rect.x1, rect.y1], six(*matrix));
    Rect { x0, y0, x1, y1 }
}

/// The box around both.
fn around(one: Rect, other: Rect) -> Rect {
    Rect {
        x0: one.x0.min(other.x0),
        y0: one.y0.min(other.y0),
        x1: one.x1.max(other.x1),
        y1: one.y1.max(other.y1),
    }
}

/// Whether all of `rect` is in `outer`.
fn holds(outer: Rect, rect: Rect) -> bool {
    outer.x0 <= rect.x0 + NEAR
        && outer.y0 <= rect.y0 + NEAR
        && outer.x1 >= rect.x1 - NEAR
        && outer.y1 >= rect.y1 - NEAR
}

fn six(matrix: Matrix) -> [f64; 6] {
    let Matrix { a, b, c, d, e, f } = matrix;
    // A zero is a zero, whichever its sign.
    [a, b, c, d, e, f].map(|number| number + 0.0)
}

fn of_six([a, b, c, d, e, f]: [f64; 6]) -> Matrix {
    Matrix { a, b, c, d, e, f }
}

/// The places `pages` names, each once and in the order of the document.
fn places(editor: &DocumentEditor, pages: &[u32]) -> Result<Vec<u32>, GeometryError> {
    let count = editor.page_count();
    let pages: BTreeSet<u32> = crate::sort::set(pages.iter().copied());
    match pages.last() {
        Some(&page) if page >= count => Err(GeometryError::NoPage { page, count }),
        _ => Ok(pages.into_iter().collect()),
    }
}

/// The pages at those places, as the editor has them.
fn chosen(editor: &DocumentEditor, pages: &[u32]) -> Result<Vec<Page>, GeometryError> {
    let places = places(editor, pages)?;
    let view = editor.view().map_err(GeometryError::Unreadable)?;
    let pages = places.into_iter().map(|place| pages::at(&view, place));
    pages.collect::<Option<_>>().ok_or(GeometryError::Page)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A size of ISO 216 and ISO 217 is the one before it cut in two across its
    /// longer side, what is less than a millimetre left off, and each is found
    /// by its name.
    #[test]
    fn paper_is_known_by_its_name() {
        for series in ["a", "b", "ra", "sra"] {
            let sizes = MILLIMETRES.iter().filter(|(name, _, _)| {
                name.strip_prefix(series)
                    .is_some_and(|number| number.bytes().all(|byte| byte.is_ascii_digit()))
            });
            let sizes: Vec<_> = sizes.collect();
            let last = if series.len() == 1 { 10 } else { 4 };
            assert_eq!(sizes.len(), last + 1, "{series}");
            for (number, (name, width, height)) in sizes.iter().enumerate() {
                assert_eq!(*name, format!("{series}{number}"));
                if let Some((next, across, up)) = sizes.get(number + 1) {
                    assert_eq!((*across, *up), ((height / 2.0).floor(), *width), "{next}");
                }
            }
        }
        for (name, width, height) in MILLIMETRES {
            let named = PaperSize::named(&name.to_uppercase());
            assert_eq!(named, Some(PaperSize::millimetres(width, height)), "{name}");
        }
        assert_eq!(PaperSize::named("a4"), Some(PaperSize::A4));
        assert_eq!(PaperSize::named("Letter"), Some(PaperSize::LETTER));
        assert_eq!(
            PaperSize::named("legal"),
            Some(PaperSize::inches(8.5, 14.0))
        );
        for unknown in ["", "a", "a11", "a04", " a4", "ra5", "ledger"] {
            assert_eq!(PaperSize::named(unknown), None, "{unknown}");
        }
    }

    #[test]
    fn paper_lies_and_stands_as_what_is_on_it() {
        let standing = PaperSize::A4;
        let lying = standing.turned();
        for paper in [standing, lying] {
            assert_eq!(paper.like([200.0, 300.0]), standing);
            assert_eq!(paper.like([300.0, 200.0]), lying);
            assert_eq!(paper.like([200.0, 200.0]), paper);
        }
        let square = PaperSize::inches(8.0, 8.0);
        assert_eq!(square.like([300.0, 200.0]), square);
    }
}
