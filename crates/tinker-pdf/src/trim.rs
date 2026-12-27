//! Trimming: what stands outside a part of a page, or inside of it, taken out of what the page
//! draws (ROADMAP row ED-07).
//!
//! Feature documentation: `docs/features/editing.md`, "Trimming".
//!
//! [`apply`] trims every page of a [`DocumentEditor`], and [`page`] one page, to a rectangle or
//! to one of its boxes with a margin ([`TrimArea`]). An object that is wholly in what is not
//! kept goes, and one that crosses the edge of that stays under a clip to the rest, so that the
//! page draws there what it drew. [`auto_crop`] sets the crop box of a page to what the page
//! draws, and takes nothing out.
//!
//! ```
//! use tinker_pdf::trim::{self, TrimOptions};
//! use tinker_pdf::{Document, DocumentBuilder, Rect};
//!
//! let mut builder = DocumentBuilder::new();
//! builder.add_page(200.0, 100.0, |page| {
//!     page.raw(b"10 10 30 30 re f 90 10 30 30 re f 150 10 30 30 re f");
//! });
//! let document = Document::open(builder.finish())?;
//! let mut editor = document.editor();
//! let left_half = Rect { x0: 0.0, y0: 0.0, x1: 100.0, y1: 100.0 };
//! let report = trim::apply(&mut editor, &TrimOptions::to(left_half))?;
//! assert_eq!((report.removed, report.clipped), (1, 1));
//! let page = editor.page_ref(0).expect("the page");
//! let content = editor.stream_bytes(editor.page_contents(page)[0]).expect("its content");
//! assert_eq!(content, b"q\n0 0 100 100 re\nW\nn\n10 10 30 30 re f 90 10 30 30 re f\nQ\n");
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use std::collections::BTreeSet;
use std::fmt;
use std::sync::Arc;

use tinker_pdf_content::{FontSource, GraphicsState, Operation, Token};
use tinker_pdf_cos::pages as cos_pages;
use tinker_pdf_cos::{ObjRef, Object, PageBoundary};

use crate::content_filter::{
    is_bounded, paints_path, union, Bounds, CameTo, Drawn, DrawnFilter, FilterError, How, Mark,
    Marked, Objects, Pass, Running, Through, EVERYWHERE,
};
use crate::fonts::{Faces, FontProvider};
use crate::outline_text::{knocks_out, Paint};
use crate::{DocumentEditor, Rect};

mod crop;
mod held;
mod names;
mod runs;

pub use crop::{auto_crop, auto_crop_page, CropOptions, CropReport};
use held::{Held, Now, Show, Stands, Tally};
use runs::{Image, Kind};

/// The part of a page that a trimming is about ([`TrimOptions::area`]).
///
/// What a page draws outside of its crop box goes, but for a margin of a centimetre:
///
/// ```
/// # use tinker_pdf::trim::{self, TrimArea, TrimMargins, TrimOptions};
/// # use tinker_pdf::{Document, DocumentBuilder, PageBoundary};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 300.0, |page| {
/// #     page.set_crop_box(50.0, 50.0, 150.0, 250.0);
/// #     page.fill_rect(60.0, 60.0, 20.0, 20.0, 0.5);
/// #     page.fill_rect(30.0, 60.0, 10.0, 10.0, 0.5);
/// #     page.fill_rect(0.0, 0.0, 10.0, 10.0, 0.5);
/// # });
/// # let mut editor = Document::open(builder.finish())?.editor();
/// let area = TrimArea::PageBox(PageBoundary::CropBox, TrimMargins::all(28.35));
/// let done = trim::apply(&mut editor, &TrimOptions::to(area))?;
/// // Of three marks one is in the box, one in the margin, and one outside of both.
/// assert_eq!(done.removed, 1);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TrimArea {
    /// A rectangle in the space the content of a page begins in (8.3.2.3), as
    /// [`crate::Page::crop_box`] states one, before the page is rotated.
    Rect(Rect),
    /// One of the boxes that each page has (14.11.2), with a margin around it.
    PageBox(PageBoundary, TrimMargins),
}

/// How far each side of a box is moved outward, in points, or inward where that is negative
/// ([`TrimArea::PageBox`]). The sides are those of the page before it is rotated.
///
/// ```
/// # use tinker_pdf::trim::{self, TrimArea, TrimMargins, TrimOptions};
/// # use tinker_pdf::{Document, DocumentBuilder, PageBoundary};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 300.0, |page| {
/// #     page.fill_rect(60.0, 280.0, 20.0, 10.0, 0.5);
/// #     page.fill_rect(60.0, 100.0, 20.0, 10.0, 0.5);
/// #     page.fill_rect(60.0, 5.0, 20.0, 10.0, 0.5);
/// # });
/// # let mut editor = Document::open(builder.finish())?.editor();
/// // The band at the head of every page is cut off, and the one at its foot stays.
/// let margins = TrimMargins { top: -30.0, ..TrimMargins::default() };
/// let area = TrimArea::PageBox(PageBoundary::MediaBox, margins);
/// assert_eq!(trim::apply(&mut editor, &TrimOptions::to(area))?.removed, 1);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TrimMargins {
    /// The left side.
    pub left: f64,
    /// The lower side.
    pub bottom: f64,
    /// The right side.
    pub right: f64,
    /// The upper side.
    pub top: f64,
}

impl TrimMargins {
    /// The same for every side.
    ///
    /// ```
    /// # use tinker_pdf::trim::TrimMargins;
    /// // A centimetre round everything, and two at the side where the pages are bound.
    /// let margins = TrimMargins { left: 56.7, ..TrimMargins::all(28.35) };
    /// assert_eq!((margins.left, margins.right, margins.top), (56.7, 28.35, 28.35));
    /// ```
    #[must_use]
    pub fn all(margin: f64) -> TrimMargins {
        TrimMargins {
            left: margin,
            bottom: margin,
            right: margin,
            top: margin,
        }
    }
}

impl From<Rect> for TrimArea {
    fn from(rect: Rect) -> TrimArea {
        TrimArea::Rect(rect)
    }
}

impl From<PageBoundary> for TrimArea {
    /// The box as it is.
    fn from(boundary: PageBoundary) -> TrimArea {
        TrimArea::PageBox(boundary, TrimMargins::default())
    }
}

impl TrimArea {
    /// The rectangle that this is of `page`; `None` where that has no area.
    fn of(&self, page: &cos_pages::Page) -> Option<Bounds> {
        match self {
            TrimArea::Rect(rect) => area_of(rect),
            TrimArea::PageBox(boundary, by) => {
                let Rect { x0, y0, x1, y1 } = page.boundary(*boundary);
                let moved = [x0 - by.left, y0 - by.bottom, x1 + by.right, y1 + by.top];
                let has_area = is_bounded(&moved) && moved[0] < moved[2] && moved[1] < moved[3];
                has_area.then_some(moved)
            }
        }
    }
}

/// The box of `rect`, whichever way its corners are given; `None` where it has no area.
fn area_of(rect: &Rect) -> Option<Bounds> {
    let Rect { x0, y0, x1, y1 } = *rect;
    let area = [x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)];
    let has_area = is_bounded(&[x0, y0, x1, y1]) && area[0] < area[2] && area[1] < area[3];
    has_area.then_some(area)
}

/// How pages are trimmed ([`apply`]).
#[derive(Clone)]
pub struct TrimOptions {
    /// The part of each page that is kept, or taken out.
    pub area: TrimArea,
    /// Whether it is taken out: what is inside of it goes, and all around it stays.
    pub excludes: bool,
    /// Faces for the text whose font the document does not embed, as
    /// [`crate::OpenOptions::fonts`] gives them to a document that is opened: how far a
    /// glyph reaches is read from its outline. One that no face is found for is taken to
    /// reach a fifth of an em past its em box.
    pub fonts: Option<Arc<dyn FontProvider>>,
    /// Whether those glyphs are fitted to the font they stand for, as
    /// [`crate::OpenOptions::metric_matching`] has a render draw them.
    pub metric_matching: bool,
}

impl TrimOptions {
    /// Those that keep `area`, with no faces for text without a program.
    #[must_use]
    pub fn to(area: impl Into<TrimArea>) -> TrimOptions {
        TrimOptions {
            area: area.into(),
            excludes: false,
            fonts: None,
            metric_matching: false,
        }
    }

    /// Those that take `area` out, with no faces for text without a program.
    ///
    /// ```
    /// # use tinker_pdf::trim::{self, TrimOptions};
    /// # use tinker_pdf::{Document, DocumentBuilder, Rect};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 300.0, |page| {
    /// #     page.fill_rect(60.0, 60.0, 20.0, 20.0, 0.5);
    /// #     page.fill_rect(120.0, 200.0, 20.0, 20.0, 0.5);
    /// # });
    /// # let mut editor = Document::open(builder.finish())?.editor();
    /// // The picture in the lower half of the page goes, and what is around it stays.
    /// let picture = Rect { x0: 50.0, y0: 50.0, x1: 100.0, y1: 100.0 };
    /// let done = trim::apply(&mut editor, &TrimOptions::without(picture))?;
    /// assert_eq!((done.removed, done.clipped), (1, 0));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn without(area: impl Into<TrimArea>) -> TrimOptions {
        TrimOptions {
            excludes: true,
            ..TrimOptions::to(area)
        }
    }
}

impl fmt::Debug for TrimOptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let fonts = self.fonts.as_ref().map(|_| "FontProvider");
        f.debug_struct("TrimOptions")
            .field("area", &self.area)
            .field("excludes", &self.excludes)
            .field("fonts", &fonts)
            .field("metric_matching", &self.metric_matching)
            .finish()
    }
}

/// What a trimming did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrimReport {
    /// The objects written: each content stream that changed, or the copy made of one that
    /// is drawn in more ways than one; and each page and each resource dictionary that
    /// names something else than it did, or less.
    pub written: Vec<ObjRef>,
    /// How many objects are gone: paths, runs of text, images and shadings, each once for
    /// every place it was drawn at, and a form with the last of what it drew.
    pub removed: usize,
    /// How many of those stay that cross the edge between what is kept and what is not: all
    /// of each is still in the page, under a clip.
    pub clipped: usize,
    /// What stays that was not looked at.
    pub left: Vec<TrimLeft>,
}

/// Something that a trimming left as it was.
///
/// Which pages stay as they were, and what is said of each:
///
/// ```
/// # use tinker_pdf::trim::{self, TrimArea, TrimLeft, TrimMargins, TrimOptions, WhyLeft};
/// # use tinker_pdf::{Document, DocumentBuilder, PageBoundary};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 300.0, |page| page.fill_rect(60.0, 60.0, 20.0, 20.0, 0.5));
/// # builder.add_page(50.0, 50.0, |page| page.fill_rect(10.0, 10.0, 20.0, 20.0, 0.5));
/// # let document = Document::open(builder.finish())?;
/// # let mut editor = document.editor();
/// // Of two pages the second is smaller than the margin that is taken off it.
/// let area = TrimArea::PageBox(PageBoundary::MediaBox, TrimMargins::all(-30.0));
/// let left: Vec<TrimLeft> = trim::apply(&mut editor, &TrimOptions::to(area))?.left;
/// let small = editor.page_ref(1).ok_or("no page")?;
/// assert_eq!(left, [TrimLeft { within: small, why: WhyLeft::NoArea }]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TrimLeft {
    /// The page or the content stream it is in.
    pub within: ObjRef,
    /// Why it stays.
    pub why: WhyLeft,
}

/// Why something stays that may not be in what is kept.
///
/// ```
/// # use tinker_pdf::trim::{self, TrimOptions, WhyLeft};
/// # use tinker_pdf::{Document, DocumentBuilder, Rect};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 300.0, |page| page.raw(b"BT /Gone 12 Tf 60 260 Td (Dear Ada) Tj ET"));
/// # let mut editor = Document::open(builder.finish())?.editor();
/// // The text of a page is in a font that the document does not have.
/// let kept = Rect { x0: 0.0, y0: 0.0, x1: 200.0, y1: 100.0 };
/// let done = trim::apply(&mut editor, &TrimOptions::to(kept))?;
/// assert_eq!(done.removed, 0);
/// let is_unread = done.left.iter().any(|left| left.why == WhyLeft::Unread);
/// assert!(is_unread, "it is under a clip, and still in the file");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum WhyLeft {
    /// Not all of it is read. Text in no font that is found, or shown with more operands
    /// than are read of an operator; a form that stands deeper in others than any is run;
    /// and an image written into the content which that ends inside: it stays, under the
    /// clip. Or a page has a stream that does not decode, beside which it is trimmed.
    ///
    /// Remedy: look at what stands outside the part that is kept: it is
    /// clipped, and still in the file. Get a whole copy where a stream does not
    /// decode.
    Unread,
    /// Something goes on from where a path ends that is not kept, or from where nothing is
    /// drawn yet: the page stays as it was.
    ///
    /// Remedy: none is needed for the look of the page. Redact the page
    /// (`redact`) where what is outside has to go.
    Follows,
    /// What stays would be painted another way without something that is not kept: an image
    /// that is put together with others, on the edge between which a render has both, stays
    /// under the clip; and a page stays as it was where that does not do, or where text that
    /// is painted as one (9.3.8) goes on past some that is not kept.
    ///
    /// Remedy: none is needed for the look of the page. Redact the page
    /// (`redact`) where what is outside has to go.
    Together,
    /// A stream the page draws draws itself, which is drawn once (8.10), and the procedure
    /// of a glyph would draw it once more where what is around it is drawn by another
    /// stream: the page stays as it was.
    ///
    /// Remedy: none is needed for the look of the page. Redact the page
    /// (`redact`) where what is outside has to go.
    DrawsItself,
    /// The page would come out larger than it may
    /// ([`tinker_pdf_content::splice::MAX_REPLACED_BYTES`]) or changed in more places than
    /// are told apart ([`tinker_pdf_content::filter::MAX_PLACES`]), and stays as it was.
    ///
    /// Remedy: trim fewer pages at a time, or crop the page alone
    /// (`DocumentEditor::set_crop_box`).
    TooLarge,
    /// The part of the page that is meant has no area, as a box has none whose margins are
    /// as far into it as it is wide, and what a page draws that draws nothing: the page stays
    /// as it was.
    ///
    /// Remedy: give a box that has an area.
    NoArea,
}

impl fmt::Display for TrimLeft {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let TrimLeft { within, why } = self;
        write!(f, "{} {} R is not trimmed: {why}", within.num, within.gen)
    }
}

impl fmt::Display for WhyLeft {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            WhyLeft::Unread => "not all of it is read",
            WhyLeft::Follows => "something goes on from where a path ends that is not kept",
            WhyLeft::Together => "something in it is painted together with what is not kept",
            WhyLeft::DrawsItself => "something it draws draws itself",
            WhyLeft::TooLarge => "it would come out larger than it may",
            WhyLeft::NoArea => "the part of it that is meant has no area",
        })
    }
}

/// Trims every page as `options` say: the objects of its content that are wholly in what is
/// not to be kept are taken out of the streams they are written in, and where one crosses
/// the edge of that the content of the page is put under a clip to the rest.
///
/// What a page draws by forms and by the groups of soft masks is trimmed where it is drawn,
/// so that a form shared by pages, or drawn in two places, is another for each that it comes
/// to something else for. What it draws again and again is as it was, the cell of a tiling
/// pattern and the procedure of a glyph, and so are its annotations and its boxes.
///
/// # Errors
///
/// [`FilterError::NoArea`] for a rectangle that has none, or margins that are no numbers,
/// [`FilterError::Unreadable`] where the editor's document does not read back, and
/// [`FilterError::TooLarge`] where what stays as it was would take more copies of what it
/// draws than may be written ([`crate::content_filter::MAX_DRAWN_BYTES`]). Nothing is
/// changed then.
pub fn apply(
    editor: &mut DocumentEditor,
    options: &TrimOptions,
) -> Result<TrimReport, FilterError> {
    let _entry = editor.enter("trim::apply");
    trimmed(editor, options, None)
}

/// Trims page `index` as [`apply`] does every page: what other pages draw too is copied for
/// this one.
///
/// ```
/// # use tinker_pdf::content_filter::FilterError;
/// # use tinker_pdf::trim::{self, TrimOptions};
/// # use tinker_pdf::{Document, DocumentBuilder, Rect};
/// # let mut builder = DocumentBuilder::new();
/// # for _ in 0..2 {
/// #     builder.add_page(200.0, 300.0, |page| page.fill_rect(60.0, 260.0, 20.0, 20.0, 0.5));
/// # }
/// # let mut editor = Document::open(builder.finish())?.editor();
/// // The first page loses what stands above the middle, and the second does not.
/// let lower = Rect { x0: 0.0, y0: 0.0, x1: 200.0, y1: 150.0 };
/// let options = TrimOptions::to(lower);
/// assert_eq!(trim::page(&mut editor, 0, &options)?.removed, 1);
/// let past = trim::page(&mut editor, 2, &options);
/// assert_eq!(past.err(), Some(FilterError::NoSuchPage { page: 2, pages: 2 }));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Errors
///
/// Those of [`apply`], and [`FilterError::NoSuchPage`] past the last page.
pub fn page(
    editor: &mut DocumentEditor,
    index: u32,
    options: &TrimOptions,
) -> Result<TrimReport, FilterError> {
    let _entry = editor.enter("trim::page");
    trimmed(editor, options, Some(index))
}

fn trimmed(
    editor: &mut DocumentEditor,
    options: &TrimOptions,
    index: Option<u32>,
) -> Result<TrimReport, FilterError> {
    let may_have_area = match &options.area {
        TrimArea::Rect(rect) => area_of(rect).is_some(),
        TrimArea::PageBox(_, by) => is_bounded(&[by.left, by.bottom, by.right, by.top]),
    };
    if !may_have_area {
        return Err(FilterError::NoArea);
    }
    let faces = Faces::of(options.fonts.clone(), options.metric_matching);
    let mut trims = Trims {
        area: options.area,
        excludes: options.excludes,
        here: None,
        around: EVERYWHERE,
        stays: false,
        tally: Tally::default(),
    };
    let pass = Pass::new(editor);
    let applied = match index {
        Some(index) => pass.filter_drawn_on(index, faces.as_ref(), &mut trims),
        None => pass.filter_drawn(faces.as_ref(), &mut trims),
    }?;
    let Tally {
        removed,
        clipped,
        left,
        gone,
    } = trims.tally;
    let mut written = applied.written;
    written.extend(names::forget(editor, &gone));
    let mut seen = BTreeSet::new();
    written.retain(|object| seen.insert(*object));
    Ok(TrimReport {
        written,
        removed,
        clipped,
        left: left.into_iter().collect(),
    })
}

/// The path of `bounds` (8.5.2.1), whose sides are where they are to the bit.
fn rectangle([x0, y0, x1, y1]: Bounds) -> Vec<(Vec<Token>, &'static [u8])> {
    let written = |operands: &[f64], operator: &'static [u8]| {
        let operands = operands.iter().map(|side| Token::Number(*side));
        (operands.collect(), operator)
    };
    let (width, height) = (x1 - x0, y1 - y0);
    if x0 + width == x1 && y0 + height == y1 {
        return vec![written(&[x0, y0, width, height], b"re")];
    }
    vec![
        written(&[x0, y0], b"m"),
        written(&[x1, y0], b"l"),
        written(&[x1, y1], b"l"),
        written(&[x0, y1], b"l"),
        written(&[], b"h"),
    ]
}

/// How far the clip to what is around an area reaches past the page, in points: as far as a page
/// goes at most (Annex C.2), so that what stays shows still where the page is made larger.
const PAST_PAGE: f64 = 14_400.0;

/// The trimming, as the run over what is drawn hears it.
struct Trims {
    area: TrimArea,
    excludes: bool,
    /// The area that is meant of the page at hand; `None` where it has none.
    here: Option<Bounds>,
    /// What an area is taken out of there.
    around: Bounds,
    /// Whether it stays as it was, for it has none.
    stays: bool,
    tally: Tally,
}

impl Trims {
    /// Where what is painted in `bounds` stands. What has no area in common with the area
    /// that is meant is apart from it, and so is a point or a line on its edge.
    fn stands(&self, [x0, y0, x1, y1]: Bounds) -> Stands {
        let Some([left, bottom, right, top]) = self.here else {
            return Stands::Inside;
        };
        let is_apart = x0 >= right || left >= x1 || y0 >= top || bottom >= y1;
        let is_held = left <= x0 && bottom <= y0 && x1 <= right && y1 <= top;
        match (self.excludes, is_apart, is_held) {
            (false, true, _) | (true, _, true) => Stands::Outside,
            (false, _, true) | (true, true, _) => Stands::Inside,
            _ => Stands::Across,
        }
    }

    /// Whether nothing shows that is not kept of what is drawn where the clips let `through`
    /// what they do.
    fn is_hidden(&self, through: &Through) -> bool {
        let area = self.here.filter(|_| self.excludes);
        area.is_some_and(|area| through.leaves_out(area))
            || (through.bounds()).is_none_or(|bounds| self.stands(bounds) == Stands::Inside)
    }

    /// The clip to what is kept of the page (8.5.4).
    fn clip(&self) -> Vec<(Vec<Token>, &'static [u8])> {
        let around = self.excludes.then_some(self.around);
        let boxes = around.into_iter().chain(self.here);
        let mut clip: Vec<_> = boxes.flat_map(rectangle).collect();
        let rule: &[u8] = if self.excludes { b"W*" } else { b"W" };
        clip.extend([(Vec::new(), rule), (Vec::new(), b"n")]);
        clip
    }

    /// What `operation` is to what is drawn, one of the stream at hand, which runs in
    /// `state`.
    fn now(
        at: &Running<Held>,
        operation: &Operation<'_>,
        state: &GraphicsState,
        objects: &Objects<'_>,
    ) -> Now {
        let named = |category: &'static [u8]| match operation.operands.last() {
            Some(Token::Name(name)) => objects.own(at, (category, name)),
            _ => None,
        };
        let object = |named: Option<Object>| named.as_ref().and_then(Object::as_objref);
        match operation.operator {
            b"" => Now::Ends,
            operator if paints_path(operator) => Now::Paints,
            b"sh" => Now::Shades(object(named(b"Shading"))),
            b"Do" => {
                let image = named(b"XObject");
                let kind = image.as_ref().map(|image| objects.resolve(image));
                let kind = kind.map_or(Kind::Unknown, |image| kind_of(at, &image, objects));
                Now::Draws(object(image), kind)
            }
            b"BI" => {
                let parts = operation.inline_image_parts();
                let dict = parts.and_then(|(dict, _)| at.names().inline_dict(dict));
                let kind = dict.map(|dict| kind_of(at, &Object::Dict(dict), objects));
                Now::Draws(None, kind.unwrap_or(Kind::Unknown))
            }
            _ => {
                // No rendering mode has an effect on the text of a Type 3 font (9.3.6).
                let font = state.text.font.as_deref().unwrap_or_default();
                let is_filled = || FontSource::type3_matrix(&**at.names(), font).is_some();
                let clips = || state.text.render_mode.clips() && !is_filled();
                Show::of(operation, clips).map_or(Now::Nothing, Now::Shows)
            }
        }
    }
}

/// What kind of image `image` is, which the stream at hand draws.
fn kind_of(at: &Running<Held>, image: &Object, objects: &Objects<'_>) -> Kind {
    let Some(image) = image.as_dict() else {
        return Kind::Unknown;
    };
    let masks: [&[u8]; 3] = [b"SMask", b"SMaskInData", b"Mask"];
    if at.names().is_stencil(image) {
        Kind::Stencil
    } else if masks
        .iter()
        .any(|key| image.contains_key(objects.intern(key)))
    {
        Kind::Masked
    } else {
        Kind::Whole
    }
}

impl DrawnFilter for Trims {
    type Held = Held;

    fn begin(&mut self, how: How, around: Option<&mut Running<Held>>) -> Held {
        match around {
            Some(around) => around.held.of_nested(how),
            None => Held::of_root(how != How::Page || self.stays),
        }
    }

    fn operation(
        &mut self,
        at: &mut Running<Held>,
        operation: &Operation<'_>,
        state: &GraphicsState,
        objects: &mut Objects<'_>,
    ) {
        if at.held.is_apart {
            return;
        }
        at.held.begins(at.how() != How::Form || at.is_boxed());
        let is_hidden = self.is_hidden(at.through());
        let now = Trims::now(at, operation, state, objects);
        let now = (now, at.saves(), is_hidden);
        at.held.reads(operation, now, &mut at.edits);
    }

    fn draws(&mut self, at: &mut Running<Held>, drawn: Drawn<'_>) {
        at.held.shows_procedure |= matches!(drawn, Drawn::Procedure);
    }

    fn passes(&mut self, at: &mut Running<Held>, operation: &Operation<'_>) {
        at.held.passes(operation);
    }

    /// Only what a page draws is trimmed, where it draws it.
    fn leaves_alone(&self) -> bool {
        true
    }

    fn page(&mut self, page: Option<&cos_pages::Page>) {
        self.here = page.and_then(|page| self.area.of(page));
        self.stays = page.is_some() && self.here.is_none();
        let (Some(page), Some(here)) = (page, self.here) else {
            let within = page.map(|page| page.reference);
            let why = WhyLeft::NoArea;
            self.tally
                .left
                .extend(within.map(|within| TrimLeft { within, why }));
            return;
        };
        let boxes = [page.media_box, page.crop_box];
        let boxes = boxes.iter().filter_map(area_of);
        let [x0, y0, x1, y1] = boxes.fold(here, union);
        self.around = [
            (x0 - PAST_PAGE).floor(),
            (y0 - PAST_PAGE).floor(),
            (x1 + PAST_PAGE).ceil(),
            (y1 + PAST_PAGE).ceil(),
        ];
    }

    fn reads_marks(&self) -> bool {
        true
    }

    fn marks(&mut self, at: &mut Running<Held>, mark: &Mark<'_>) {
        let held = &mut at.held;
        if held.is_apart {
            return;
        }
        held.painted.reach(self.stands(mark.bounds), mark.shows);
        let (fills, strokes) = (mark.what != Marked::Stroked, mark.what == Marked::Stroked);
        let (image, paint) = match mark.what {
            // What it paints is told each by itself.
            Marked::Procedure => return,
            Marked::Glyph => (None, Paint::of_text(mark.state)),
            Marked::Image => {
                let kind = held.now.kind();
                let image = Image::of(mark.state, kind);
                (image, Paint { fills, strokes })
            }
            Marked::Filled | Marked::Stroked | Marked::Shading => (None, Paint { fills, strokes }),
        };
        let knocks_out = paint.paints().then(|| knocks_out(mark.state, paint));
        held.painted.add(held::Paint { image, knocks_out });
    }

    fn ran(&mut self, at: &mut Running<Held>, passed_over: bool) {
        if at.held.is_apart {
            return;
        }
        let has_ended = matches!(at.held.now, Now::Ends);
        at.held.has_run(passed_over, &mut at.edits);
        if has_ended && at.how() == How::Page && at.held.crosses {
            let saves = at.saves();
            at.held.enclose(&self.clip(), saves, &mut at.edits);
        }
    }

    fn goes(&self, held: &Held) -> bool {
        held.goes()
    }

    fn declines(&self, held: &mut Held, repeats: bool) -> bool {
        held.repeats = repeats && held.has_procedures;
        held.repeats || held.path.follows || held.is_lost
    }

    fn ended(&mut self, held: Held, came_to: CameTo, around: Option<&mut Running<Held>>) {
        if held.is_apart {
            return;
        }
        if let (Some(around), CameTo::This(within)) = (around, came_to) {
            let goes = self.goes(&held);
            around.held.ended(held, goes, within);
            return;
        }
        let (within, why) = match came_to {
            CameTo::This(within) => return self.tally.add(held.tally(within)),
            CameTo::Refused(within) if held.repeats => (within, WhyLeft::DrawsItself),
            CameTo::Refused(within) if held.path.follows => (within, WhyLeft::Follows),
            CameTo::Refused(within) if held.is_lost => (within, WhyLeft::Together),
            CameTo::Refused(within) => (within, WhyLeft::TooLarge),
            CameTo::Unread(within) => (within, WhyLeft::Unread),
        };
        self.tally.left.insert(TrimLeft { within, why });
    }
}
