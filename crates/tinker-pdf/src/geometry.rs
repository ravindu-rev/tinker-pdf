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
/// ```no_run
/// use tinker_pdf::geometry::{resize, PaperSize, Resize};
/// use tinker_pdf::{Document, WriteOptions};
///
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// let document = Document::open(std::fs::read("slides.pdf")?)?;
/// let mut editor = document.editor();
/// let pages: Vec<u32> = (0..document.page_count()).collect();
/// resize(&mut editor, &pages, &Resize::to(PaperSize::A4))?;
/// std::fs::write("a4.pdf", editor.save(&WriteOptions::default()))?;
/// # Ok(())
/// # }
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
