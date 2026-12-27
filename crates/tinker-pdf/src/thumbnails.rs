//! Thumbnails: the picture of itself in small that a page may carry (12.3.4).
//!
//! Feature documentation: `docs/features/editing.md`, "Thumbnails".
//!
//! [`Page::thumbnail`] reads the one a page has, [`embed`] draws those of a
//! document that is edited and puts them in it, and
//! [`DocumentEditor::remove_page_thumbnails`] takes them out.
//!
//! ```
//! use tinker_pdf::thumbnails::{self, ThumbnailOptions};
//! use tinker_pdf::{Document, DocumentBuilder, WriteOptions};
//!
//! let mut builder = DocumentBuilder::new();
//! builder.add_page(400.0, 200.0, |page| page.raw(b"0 0 1 rg 0 0 200 200 re f"));
//! let document = Document::open(builder.finish())?;
//! assert!(document.page(0).expect("a page").thumbnail()?.is_none());
//!
//! let mut editor = document.editor();
//! thumbnails::embed(&document, &mut editor, &[0], &ThumbnailOptions::default())?;
//! let saved = Document::open(editor.save(&WriteOptions::default()))?;
//! let thumbnail = saved.page(0).expect("the page").thumbnail()?.expect("its thumbnail");
//! assert_eq!((thumbnail.width, thumbnail.height), (128, 64));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use std::collections::BTreeSet;

use tinker_pdf_cos::{pages, ObjRef};

use crate::resources::{Operation, PageResources};
use crate::{
    Bitmap, Document, DocumentEditor, ImageData, Page, PixelFormat, RenderOptions, RenderWarning,
    SampleRefusal,
};

/// How thumbnails are drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThumbnailOptions {
    /// The longer side of each, in pixels: 128 by default, and one where none is
    /// asked for. The other side is as the page's shape has it.
    pub longest: u32,
    /// Whether they are grey, of one byte a pixel where the others have three.
    pub gray: bool,
}

impl Default for ThumbnailOptions {
    fn default() -> ThumbnailOptions {
        ThumbnailOptions {
            longest: 128,
            gray: false,
        }
    }
}

impl ThumbnailOptions {
    /// What `page` is rendered with for its thumbnail: a render as any other, at
    /// the scale that has the longer side of the page be
    /// [`ThumbnailOptions::longest`] pixels, over white and in `Rgb8` or `Gray8`.
    ///
    /// A small grey picture of a page that no document is to carry:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder, PixelFormat};
    /// use tinker_pdf::thumbnails::ThumbnailOptions;
    ///
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |page| page.raw(b"20 20 60 60 re f"));
    /// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
    /// let options = ThumbnailOptions { longest: 64, gray: true };
    /// let small = page.render(&options.render_options(&page));
    /// assert_eq!((small.width, small.height, small.format), (64, 32, PixelFormat::Gray8));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn render_options(&self, page: &Page) -> RenderOptions {
        let (width, height) = page.size();
        let side = width.max(height);
        let longest = f64::from(self.longest.max(1));
        let mut scale = longest / side;
        // A side is rounded outward, and a quotient may be a hair too much.
        if side * scale > longest {
            scale = f64::from_bits(scale.to_bits() - 1);
        }
        RenderOptions {
            scale,
            format: match self.gray {
                true => PixelFormat::Gray8,
                false => PixelFormat::Rgb8,
            },
            ..RenderOptions::default()
        }
    }
}

/// A thumbnail [`embed`] put in a document.
///
/// A thumbnail for every page, and a word about those that do not look as their pages do:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder};
/// use tinker_pdf::thumbnails::{embed, Embedded, ThumbnailOptions};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| page.raw(b"20 20 60 60 re f"));
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let document = Document::open(builder.finish())?;
/// let mut editor = document.editor();
/// let pages: Vec<u32> = (0..document.page_count()).collect();
/// let made: Vec<Embedded> = embed(&document, &mut editor, &pages, &ThumbnailOptions::default())?;
/// let doubtful = made.iter().filter(|one| !one.warnings.is_empty()).map(|one| one.page + 1);
/// assert_eq!((made.len(), doubtful.count()), (2, 0));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct Embedded {
    /// The page it is of, counted from zero.
    pub page: u32,
    /// The image that it is.
    pub image: ObjRef,
    /// What the render of the page could not draw exactly (ruling 2).
    pub warnings: Vec<RenderWarning>,
}

/// Why no thumbnail was embedded. Nothing was changed.
///
/// A page that somebody asked for and the document does not have:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder};
/// use tinker_pdf::thumbnails::{embed, ThumbnailError, ThumbnailOptions};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let document = Document::open(builder.finish())?;
/// let mut editor = document.editor();
/// let refused = embed(&document, &mut editor, &[0, 7], &ThumbnailOptions::default());
/// assert!(matches!(refused, Err(ThumbnailError::NoSuchPage { page: 7, pages: 1 })));
/// assert!(!editor.is_dirty(), "the first page was given none either");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ThumbnailError {
    /// A page was asked for that the document does not have.
    ///
    /// Remedy: name a page that the document has. Pages count from 0.
    NoSuchPage {
        /// The page, counted from zero.
        page: u32,
        /// How many there are.
        pages: u32,
    },
    /// The document as it is edited does not open.
    Unreadable(tinker_pdf_cos::OpenError),
}

impl core::fmt::Display for ThumbnailError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            ThumbnailError::NoSuchPage { page, pages } => {
                write!(f, "page {page}, counted from zero, of {pages}")
            }
            ThumbnailError::Unreadable(why) => {
                write!(f, "the edited document does not open: {why}")
            }
        }
    }
}

impl std::error::Error for ThumbnailError {}

/// Gives each of `pages`, counted from zero, the thumbnail that is its render
/// under [`ThumbnailOptions::render_options`], in the place of one that it has:
/// the page as `editor` has it by now, drawn with the faces that `document`, the
/// one it edits, was opened with.
///
/// A thumbnail stays as it is when the page is changed after it. One of a page
/// that is turned or put on other paper by [`crate::geometry`] goes.
///
/// # Errors
///
/// [`ThumbnailError`], and then nothing was changed.
pub fn embed(
    document: &Document,
    editor: &mut DocumentEditor,
    pages: &[u32],
    options: &ThumbnailOptions,
) -> Result<Vec<Embedded>, ThumbnailError> {
    let _entry = editor.enter("thumbnails::embed");
    let edited = document.as_edited(editor.view().map_err(ThumbnailError::Unreadable)?);
    let mut asked = BTreeSet::new();
    let once = pages.iter().filter(|page| asked.insert(**page));
    let found = once.map(|page| {
        edited.page(*page).ok_or(ThumbnailError::NoSuchPage {
            page: *page,
            pages: edited.page_count(),
        })
    });
    let found = found.collect::<Result<Vec<Page>, ThumbnailError>>()?;
    // All at once, for each that goes is looked for in the whole document.
    editor.remove_page_thumbnails(pages);
    let embedded = found.into_iter().filter_map(|page| {
        let drawn = page.render(&options.render_options(&page));
        let (width, height, data) = (drawn.width, drawn.height, drawn.data.as_slice());
        let picture = match drawn.format {
            PixelFormat::Gray8 => ImageData::Gray8 {
                width,
                height,
                data,
            },
            _ => ImageData::Rgb8 {
                width,
                height,
                data,
            },
        };
        Some(Embedded {
            page: page.index(),
            image: editor.set_page_thumbnail(page.index(), &picture)?,
            warnings: drawn.warnings,
        })
    });
    Ok(embedded.collect())
}

impl Page {
    /// The thumbnail the page carries (12.3.4), or `None` where it has none: in
    /// `Gray8` where its samples are in `/DeviceGray`, and in `Rgb8` where they
    /// are in any other space, each sample converted as a render converts it.
    ///
    /// It is what the document says the page looks like in small, whether or not
    /// the page does: [`thumbnails::embed`](embed) draws one that is of the page.
    /// What its decoder made do without is among its warnings.
    ///
    /// # Errors
    ///
    /// [`SampleRefusal`] for one whose samples cannot be had whole, or that has
    /// more pixels than a page is rendered in.
    ///
    /// What to show of a page in a strip of them: what the document has for it, or a drawing of it:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder};
    /// use tinker_pdf::thumbnails::ThumbnailOptions;
    ///
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
    /// let small = match page.thumbnail() {
    ///     Ok(Some(small)) => small,
    ///     _ => page.render(&ThumbnailOptions::default().render_options(&page)),
    /// };
    /// assert_eq!((small.width, small.height), (128, 64));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn thumbnail(&self) -> Result<Option<Bitmap>, SampleRefusal> {
        let Some(image) = pages::thumbnail(&*self.doc, self.inner.reference) else {
            return Ok(None);
        };
        let reader = PageResources::unscoped(&self.doc, Operation::new(None));
        reader.thumbnail(image).map(Some)
    }
}
