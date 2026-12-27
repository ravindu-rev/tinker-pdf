//! Auto-crop: the crop box of a page set to what the page draws.

use std::fmt;
use std::sync::Arc;

use super::{area_of, TrimLeft, TrimMargins, WhyLeft};
use crate::content_filter::{contents_of, is_bounded, FilterError};
use crate::fonts::{Faces, FontProvider};
use crate::{analysis, Document, DocumentEditor, Rect, RenderOptions};

/// How pages are cropped to what they draw ([`auto_crop`]).
///
/// ```
/// # use tinker_pdf::trim::{auto_crop, CropOptions, TrimMargins};
/// # use tinker_pdf::{Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 300.0, |page| page.fill_rect(50.0, 50.0, 100.0, 200.0, 0.5));
/// # let document = Document::open(builder.finish())?;
/// # let mut editor = document.editor();
/// // Ten points round what a page draws, and more at the left, where it is bound.
/// let mut options = CropOptions::with_margin(10.0);
/// options.margins = TrimMargins { left: 40.0, ..options.margins };
/// auto_crop(&mut editor, &options)?;
/// let document = Document::open(editor.save(&Default::default()))?;
/// let (x0, y0, x1, y1) = document.page(0).ok_or("no page")?.crop_box();
/// let nearly = |a: f64, b: f64| (a - b).abs() < 1.0;
/// assert!(nearly(x0, 10.0) && nearly(y0, 40.0) && nearly(x1, 160.0) && nearly(y1, 260.0));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone)]
pub struct CropOptions {
    /// How far each side of the crop box is moved away from what the page draws.
    pub margins: TrimMargins,
    /// What a page is taken to draw: what a render with these paints of it, as
    /// [`crate::Page::analysis`] reads it. Annotations count or not as
    /// [`RenderOptions::annotations`] says, and layers as they are shown.
    pub render: RenderOptions,
    /// Faces for the text whose font the document does not embed, as
    /// [`crate::OpenOptions::fonts`] gives them to a document that is opened. A glyph that no
    /// face is found for, which a render here leaves out, counts by its em box and a fifth
    /// of an em more on every side.
    pub fonts: Option<Arc<dyn FontProvider>>,
    /// Whether those faces are drawn at the widths the document gives its fonts
    /// ([`crate::OpenOptions::metric_matching`]).
    pub metric_matching: bool,
}

impl CropOptions {
    /// Those that leave `margin` points on every side of what a render with the default
    /// options paints, with no faces for text without a program.
    #[must_use]
    pub fn with_margin(margin: f64) -> CropOptions {
        CropOptions {
            margins: TrimMargins::all(margin),
            render: RenderOptions::default(),
            fonts: None,
            metric_matching: false,
        }
    }
}

impl fmt::Debug for CropOptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let fonts = self.fonts.as_ref().map(|_| "FontProvider");
        f.debug_struct("CropOptions")
            .field("margins", &self.margins)
            .field("render", &self.render)
            .field("fonts", &fonts)
            .field("metric_matching", &self.metric_matching)
            .finish()
    }
}

/// What [`auto_crop`] did.
///
/// ```
/// # use tinker_pdf::trim::{auto_crop, CropOptions, CropReport};
/// # use tinker_pdf::{Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 300.0, |page| page.fill_rect(50.0, 50.0, 100.0, 200.0, 0.5));
/// # builder.add_page(200.0, 300.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// // Of two pages the second is blank, and stays as large as it was.
/// let CropReport { cropped, left } = auto_crop(&mut editor, &CropOptions::with_margin(0.0))?;
/// assert_eq!(cropped.iter().map(|(page, _)| *page).collect::<Vec<_>>(), [0]);
/// assert_eq!(left.len(), 1);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CropReport {
    /// The pages that have another crop box now, each by its place among the pages and with
    /// that box.
    pub cropped: Vec<(u32, Rect)>,
    /// The pages that keep the one they had, for what they draw is not all read, or is
    /// nothing.
    pub left: Vec<TrimLeft>,
}

/// Sets the crop box of every page (14.11.2) to the box of what the page draws
/// ([`crate::Page::analysis`]), moved outward by [`CropOptions::margins`], and to no more
/// than it was: what it hid stays hidden.
///
/// Nothing else of the document is changed. A page keeps its crop box where that comes out
/// the same, and where [`CropReport::left`] says that it stays.
///
/// ```
/// # use tinker_pdf::trim::{auto_crop, CropOptions};
/// # use tinker_pdf::{Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # for _ in 0..3 {
/// #     builder.add_page(200.0, 300.0, |page| page.fill_rect(50.0, 50.0, 100.0, 200.0, 0.5));
/// # }
/// # let mut editor = Document::open(builder.finish())?.editor();
/// // The white edges of a scanned book, whose pages fill a small screen without them.
/// let options = CropOptions::with_margin(5.0);
/// assert_eq!(auto_crop(&mut editor, &options)?.cropped.len(), 3);
/// // A second time they are as they should be.
/// assert!(auto_crop(&mut editor, &options)?.cropped.is_empty());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Errors
///
/// [`FilterError::NoArea`] for margins that are no numbers, and [`FilterError::Unreadable`]
/// where the editor's document does not read back.
pub fn auto_crop(
    editor: &mut DocumentEditor,
    options: &CropOptions,
) -> Result<CropReport, FilterError> {
    let _entry = editor.enter("trim::auto_crop");
    let pages = editor.page_count();
    cropped(editor, options, 0..pages)
}

/// Crops page `index` alone, as [`auto_crop`] does all of them.
///
/// ```
/// # use tinker_pdf::trim::{auto_crop_page, CropOptions};
/// # use tinker_pdf::{Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # for _ in 0..2 {
/// #     builder.add_page(200.0, 300.0, |page| page.fill_rect(50.0, 50.0, 100.0, 200.0, 0.5));
/// # }
/// # let document = Document::open(builder.finish())?;
/// # let mut editor = document.editor();
/// // Only the cover.
/// let done = auto_crop_page(&mut editor, 0, &CropOptions::with_margin(0.0))?;
/// let (page, cover) = done.cropped[0];
/// assert_eq!((page, cover.width().round(), cover.height().round()), (0, 100.0, 200.0));
/// let document = Document::open(editor.save(&Default::default()))?;
/// let inside = document.page(1).ok_or("no page")?.crop_box();
/// assert_eq!(inside, (0.0, 0.0, 200.0, 300.0));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Errors
///
/// [`FilterError::NoSuchPage`] past the last page, and those of [`auto_crop`].
pub fn auto_crop_page(
    editor: &mut DocumentEditor,
    index: u32,
    options: &CropOptions,
) -> Result<CropReport, FilterError> {
    let _entry = editor.enter("trim::auto_crop_page");
    let pages = editor.page_count();
    if index >= pages {
        return Err(FilterError::NoSuchPage { page: index, pages });
    }
    cropped(editor, options, index..index + 1)
}

fn cropped(
    editor: &mut DocumentEditor,
    options: &CropOptions,
    pages: std::ops::Range<u32>,
) -> Result<CropReport, FilterError> {
    let by = options.margins;
    if !is_bounded(&[by.left, by.bottom, by.right, by.top]) {
        return Err(FilterError::NoArea);
    }
    let document = Document {
        inner: editor.view().map_err(FilterError::Unreadable)?.into(),
        fonts: Faces::of(options.fonts.clone(), options.metric_matching),
        metric_matching: options.metric_matching,
        outlines: Arc::default(),
        archive: None,
        gzip_layers: 0,
        late_fonts: false,
        handled_by: None,
        cache: None,
    };
    let mut report = CropReport::default();
    for index in pages {
        match crop_box(editor, &document, index, options) {
            Ok(Some(to)) => {
                if editor.set_crop_box(index, to.x0, to.y0, to.x1, to.y1) {
                    report.cropped.push((index, to));
                }
            }
            Ok(None) => {}
            Err(left) => report.left.extend(left),
        }
    }
    Ok(report)
}

/// The crop box that page `index` of `document`, which is what `editor` has, is to have:
/// `None` where that is the one it has. The error is why it stays.
fn crop_box(
    editor: &DocumentEditor,
    document: &Document,
    index: u32,
    options: &CropOptions,
) -> Result<Option<Rect>, Option<TrimLeft>> {
    let Some(within) = editor.page_ref(index) else {
        return Err(None);
    };
    let left = |why| Some(TrimLeft { within, why });
    let content = contents_of(editor, within);
    let is_read = content.parts.iter().all(|(_, span)| span.is_some());
    let page = document.page(index).filter(|_| is_read);
    let page = page.ok_or(left(WhyLeft::Unread))?;
    let [x0, y0, x1, y1] =
        analysis::drawn_box(&page, &options.render).ok_or(left(WhyLeft::NoArea))?;
    let (by, (left_side, lower, right_side, upper)) = (options.margins, page.crop_box());
    let to = Rect {
        x0: (x0 - by.left).max(left_side),
        y0: (y0 - by.bottom).max(lower),
        x1: (x1 + by.right).min(right_side),
        y1: (y1 + by.top).min(upper),
    };
    if to.x0 >= to.x1 || to.y0 >= to.y1 || area_of(&to).is_none() {
        return Err(left(WhyLeft::NoArea));
    }
    // An editor writes six decimals of a number.
    let is_same = |one: f64, other: f64| (one - other).abs() <= 1e-6;
    let is_it = is_same(to.x0, left_side)
        && is_same(to.y0, lower)
        && is_same(to.x1, right_side)
        && is_same(to.y1, upper);
    Ok((!is_it).then_some(to))
}
