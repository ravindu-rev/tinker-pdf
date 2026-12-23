//! The geometry of a document's pages: the boxes they have, where they are
//! measured from, and what they take from the page tree.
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

use tinker_pdf_cos::pages::{self, Page};
use tinker_pdf_cos::{DocumentEditor, OpenError, PageBoundary, Rect};

use crate::stamps::part_pages;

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

/// Why no page was changed.
#[derive(Debug)]
#[non_exhaustive]
pub enum GeometryError {
    /// A page was named that the document does not have.
    NoPage {
        /// Its place, counted from zero.
        page: u32,
        /// How many pages the document has.
        count: u32,
    },
    /// A setting, which this names, is no number.
    Setting(&'static str),
    /// The box would have no room on a page.
    NoRoom {
        /// The page's place, counted from zero.
        page: u32,
    },
    /// The document as the editor has it could not be read.
    Unreadable(OpenError),
    /// What a page is could not be written.
    Page,
}

impl core::fmt::Display for GeometryError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            GeometryError::NoPage { page, count } => write!(
                f,
                "no page has the place {page}, counted from zero: the document has {count}"
            ),
            GeometryError::Setting(name) => write!(f, "the {name} is no number"),
            GeometryError::NoRoom { page } => write!(
                f,
                "the box has no room on the page at the place {page}, counted from zero"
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
    let pages = chosen(editor, pages)?.into_iter();
    let changes = pages.filter_map(|page| {
        let Rect { x0, y0, .. } = page.media_box;
        let moved = [1.0, 0.0, 0.0, 1.0, -x0, -y0];
        (x0 != 0.0 || y0 != 0.0).then_some((page.index, moved))
    });
    change(editor, changes.collect())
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
    let places = places(editor, pages)?;
    Ok(editor.state_inherited(&places))
}

/// Takes the space of each page through a matrix, all of them or none.
fn change(
    editor: &mut DocumentEditor,
    changes: Vec<(u32, [f64; 6])>,
) -> Result<Vec<u32>, GeometryError> {
    editor.transaction(|editor| {
        let pages: Vec<u32> = changes.iter().map(|(page, _)| *page).collect();
        part_pages(editor, &pages);
        match editor.change_spaces(&changes) {
            true => Ok(pages),
            false => Err(GeometryError::Page),
        }
    })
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
