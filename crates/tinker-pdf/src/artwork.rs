//! A page of an opened document, or an SVG, placed on a page as vector content
//! at a size of the caller's.
//!
//! Feature documentation: `docs/features/creation.md`, *Placed pages*.

use std::sync::Arc;

use tinker_pdf_cos::{pages, CosDocument, DocumentBuilder, ReadSince};
#[cfg(feature = "svg")]
use tinker_pdf_svg::scene::DEFAULT_VIEWPORT;
#[cfg(feature = "svg")]
use tinker_pdf_svg::{document, transform};

use crate::cbz::ArchiveReport;
#[cfg(feature = "svg")]
use crate::cbz::ArchiveWarning;
#[cfg(feature = "svg")]
use crate::epub::read::PX_TO_PT;
#[cfg(feature = "svg")]
use crate::epub::{Limits, SpineDefect};
#[cfg(feature = "svg")]
use crate::standalone::{sniff, Standalone};
use crate::Document;
#[cfg(feature = "svg")]
use crate::OpenOptions;

/// Vector content to place on a page: a page of an opened document
/// ([`Artwork::page`]), or an SVG ([`Artwork::svg`]).
///
/// Cheap to clone, and one is added to a builder once however often it is
/// drawn:
///
/// ```
/// use tinker_pdf::{Artwork, DocumentBuilder};
///
/// let logo = r##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20">
///   <circle cx="10" cy="10" r="8" fill="#c22"/></svg>"##;
/// let logo = Artwork::svg(logo.as_bytes()).expect("an SVG");
/// let (width, height) = logo.size();
///
/// let mut builder = DocumentBuilder::new();
/// assert!(logo.add_to(&mut builder, b"Logo"));
/// builder.add_page(612.0, 792.0, |page| {
///     page.image(b"Logo", 72.0, 700.0, 2.0 * width, 2.0 * height);
/// });
/// ```
#[derive(Clone)]
pub struct Artwork {
    source: Arc<CosDocument>,
    page: u32,
    size: (f64, f64),
    /// What an SVG was read as, where this is one.
    report: Option<Arc<ArchiveReport>>,
}

impl Artwork {
    /// The page an SVG document is opened as (`docs/features/opening.md`),
    /// as large as the SVG says it is: by its root's `width` and `height`, by
    /// one of them and the shape of its `viewBox`, or by the `viewBox` alone,
    /// a unit of it a CSS pixel; 300 by 150 pixels where it says nothing.
    ///
    /// `None` for bytes that are no SVG, or one that cannot be read. What of
    /// one is not drawn is in [`Artwork::report`].
    #[must_use]
    #[cfg(feature = "svg")]
    pub fn svg(bytes: &[u8]) -> Option<Artwork> {
        if sniff(bytes) != Some(Standalone::Svg) {
            return None;
        }
        let (width, height) = natural_size(bytes)?;
        let options = OpenOptions::at_page(width * PX_TO_PT, height * PX_TO_PT);
        let document = Document::open_with(bytes, &options).ok()?;
        // One that cannot be drawn is opened as a page that says so, which is
        // no picture to place.
        let unread = |warning: &ArchiveWarning| {
            matches!(
                warning,
                ArchiveWarning::SpinePage {
                    defect: SpineDefect::SvgUnreadable(_),
                    ..
                }
            )
        };
        if document.archive()?.warnings().iter().any(unread) {
            return None;
        }
        Artwork::page(&document, 0)
    }

    /// Page `index` of `document`, as large as it is shown. `None` past the
    /// last page, for a document still locked by its password, and where what
    /// says how large it is has not arrived.
    ///
    /// A page of one document as a picture on a page of another:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder};
    /// use tinker_pdf::Artwork;
    ///
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |page| page.raw(b"20 20 60 60 re f"));
    /// # let plan = Document::open(builder.finish())?;
    /// let picture = Artwork::page(&plan, 0).ok_or("it has no such page")?;
    /// let (width, height) = picture.size();
    /// let mut report = DocumentBuilder::new();
    /// assert!(picture.add_to(&mut report, b"Plan"));
    /// report.add_page(612.0, 792.0, |page| {
    ///     page.image(b"Plan", 72.0, 600.0, width / 2.0, height / 2.0)
    /// });
    /// assert!(Artwork::page(&plan, 1).is_none());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn page(document: &Document, index: u32) -> Option<Artwork> {
        document.readable().ok()?;
        let read = document.inner.misses().from_now();
        let page = pages::at(&document.inner, index).filter(|_| read.is_whole())?;
        Some(Artwork {
            source: Arc::clone(&document.inner),
            page: index,
            size: page.size(),
            report: document.archive.clone(),
        })
    }

    /// How wide and how high it is as its own document shows it, in points.
    #[must_use]
    pub fn size(&self) -> (f64, f64) {
        self.size
    }

    /// What reading it met, for an SVG and for a page of a document made from
    /// another format; `None` for a page of a PDF.
    ///
    /// Whether a logo is drawn as whoever drew it meant it to be:
    ///
    /// ```
    /// use tinker_pdf::Artwork;
    ///
    /// let logo = r##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20">
    ///   <circle cx="10" cy="10" r="8" fill="#c22"/></svg>"##;
    /// let logo = Artwork::svg(logo.as_bytes()).ok_or("it is no SVG")?;
    /// let report = logo.report().ok_or("it was a PDF")?;
    /// assert!(report.warnings().is_empty(), "nothing of it was left out");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn report(&self) -> Option<&ArchiveReport> {
        self.report.as_deref()
    }

    /// Registers it with `builder` under a resource name, with the fonts, the
    /// images and everything else it is drawn with, for `PageBuilder::image`
    /// to draw at any place and size, as it draws an image of pixels
    /// ([`DocumentBuilder::add_placed_page`]). Returns whether it is there, which
    /// is not so for what the builder refuses, nor before all of it has arrived.
    ///
    /// Two pages of one document share what they are both drawn with.
    pub fn add_to(&self, builder: &mut DocumentBuilder, resource: &[u8]) -> bool {
        builder
            .add_placed_page(resource, &self.source, self.page)
            .is_some()
    }

    /// What is read of its document from here on.
    pub(crate) fn read_from_now(&self) -> ReadSince {
        self.source.misses().from_now()
    }
}

/// How large an SVG is by itself, in CSS pixels (SVG 2 8.2): the width and the
/// height its root states as lengths, one it leaves out by the shape of its
/// view box, and both by the view box's own size.
#[cfg(feature = "svg")]
fn natural_size(bytes: &[u8]) -> Option<(f64, f64)> {
    let tree = document::read(bytes, &Limits::DEFAULT.svg).ok()?;
    let root = tree.nodes.get(tree.root)?;
    let usable = |extent: &f64| extent.is_finite() && *extent > 0.0;
    let stated = |name| {
        let text = root.attr(name)?;
        document::length(text, None).filter(usable)
    };
    let view = root.attr("viewBox").and_then(transform::numbers);
    let view = match view.as_deref() {
        Some([_, _, across, down]) if usable(across) && usable(down) => Some((*across, *down)),
        _ => None,
    };
    Some(match (stated("width"), stated("height"), view) {
        (Some(width), Some(height), _) => (width, height),
        (Some(width), None, Some((across, down))) => (width, width * down / across),
        (None, Some(height), Some((across, down))) => (height * across / down, height),
        (None, None, Some(view)) => view,
        (width, height, None) => (
            width.unwrap_or(DEFAULT_VIEWPORT.0),
            height.unwrap_or(DEFAULT_VIEWPORT.1),
        ),
    })
}
