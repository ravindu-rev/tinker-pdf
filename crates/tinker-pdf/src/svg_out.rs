//! A page written as SVG 1.1: [`Page::to_svg`] and [`DisplayList::to_svg`].
//!
//! # A device, fed from the retained page
//!
//! The writer is a [`Device`] like the renderer and the text extractor
//! (ruling 7), and it is fed by replaying the page's display list rather
//! than by interpreting the page a third time: the list's calls, its
//! resources and its annotations' resource scopes are exactly what a device
//! needs, and a caller who already holds a [`DisplayList`] for rendering pays
//! nothing more to write it out.
//!
//! # What the output is, decided
//!
//! - **Coordinates are the page's displayed points**, crop box, `/Rotate`
//!   and `/UserUnit` applied and `y` running down — the transform a render at
//!   scale 1 places the page with — with a root `width` and `height` in `pt`
//!   and a `viewBox` of the same numbers, so one user unit is one point and
//!   the picture has the page's physical size. Every path is written with its
//!   transform already applied; only an image, a gradient and a stroke under
//!   a map that is not a similarity carry a `transform`, because a unit
//!   square and a gradient axis are not points and such a pen is not one page
//!   width.
//! - **Numbers are written to four decimal places** — a ten-thousandth of a
//!   point — rounded, with trailing zeros dropped. Deterministic on every
//!   target (ruling 4): the rounding is `f64::round` and the printing is the
//!   shortest representation, both exact.
//! - **Text is written as paths**, one `<path>` per glyph, from the outline
//!   the renderer draws. Not as `<text>`: a positioned glyph needs its font
//!   in the SVG to look like the page, SVG 1.1's way of carrying one is
//!   `@font-face` or `<font>`, and `tinker-pdf-svg` — the reader this writer
//!   is held to — refuses the first and reads neither. Paths are exact and
//!   need nothing; the trade, named, is that the text in the file is not
//!   text any more: not selectable and not searchable.
//! - **Fills and strokes** carry colour, opacity, the fill rule, and a
//!   stroke's width, caps, joins, miter limit and dashes. 8.4.3.2 measures the
//!   pen in user space. Under a similarity that is one page width, and a
//!   stroke's width and dashes are scaled by the transform's expansion into
//!   page space, which is what the renderer does. Under any other map —
//!   `tinker_pdf_render::user_space_pen` decides, for both — the path is
//!   written in user space scaled by the map's largest stretch, a space
//!   where the pen is round, with the width and dashes scaled alike, under a
//!   `transform` that takes it to the page and only shrinks: SVG 1.1 §11.4
//!   strokes in the element's user space, which is the clause's reading. The
//!   linear part of that transform is written to twelve places, because its
//!   smaller stretch can be far under four. A zero-width line, 8.4.3.2's
//!   "thinnest line", is written at the renderer's own thinnest, 0.8 of a
//!   point, in page space — and under a map that is not a similarity, its
//!   dashes are cut in user space and written as the pieces, because no one
//!   dash array says them.
//! - **A clip is a `<clipPath>`** in page space, referenced by every element
//!   drawn under it. A clip inside a clip names its parent with `clip-path` on
//!   the `<clipPath>` element, which is SVG 1.1 §14.3.5's intersection.
//!   A clipped stroke written under its pen's `transform` sits inside a `<g>`
//!   that names the clip, for the reason an image does, below.
//! - **An image is an `<image>` with a PNG `data:` URI**, its samples as
//!   decoded — a stencil in the fill colour, a soft-masked image with its
//!   alpha — placed on the unit square by the image's own transform. A
//!   clipped image sits inside a `<g>` that names the clip, never with
//!   `clip-path` on the `<image>`: §14.3.5 reads a `userSpaceOnUse` clip in
//!   the naming element's user space, which includes its own `transform`, so
//!   the page-space clip would be carried through the unit square with the
//!   picture. (`tinker-pdf-svg` carries no clip on an image node, and reads
//!   the `<g>`'s clip as a group around it — so a clipped image reads back
//!   clipped, in page space.)
//! - **A picture drawn again is not embedded again.** An image's PNG, or a
//!   rasterised paint's, of `REUSE_AT` (512 bytes) or more is written once, as
//!   an `<image id>` on the unit square in `<defs>`, and every draw of the
//!   same bytes is a `<use>` of it carrying that draw's transform and opacity
//!   (SVG 1.1 §5.6). Without it a short content stream drawing one large
//!   image four hundred times is four hundred copies of the image in the
//!   markup. Smaller pictures are written in place, where a reference would
//!   save less than it costs, and so is every picture past the
//!   number that `tinker-pdf-svg` expands, so a file this
//!   writes is never one its reader refuses for having too many.
//! - **A number is never `inf` or `NaN`.** A path segment with a point that
//!   is not finite is dropped, as the rasterizer's path builder drops it, so
//!   the outline is the render's; any other non-finite value is written as 0,
//!   and one past 10^11 as a whole number, so a hostile page's coordinates
//!   still make a document a reader parses.
//! - **An axial or radial shading is a gradient where that is exact**: the
//!   colour space is DeviceRGB or DeviceGray, the function is piecewise
//!   linear (type 2 with `N` 1, stitched or arrayed), its values stay inside
//!   0 to 1, both ends extend, and — radial — the first circle is a point
//!   inside the second. Stops sit at the function's breakpoints, a
//!   discontinuity is two stops at one offset. Anything else is **rasterised**
//!   at [`SvgOptions::raster_scale`] through the renderer, clipped as the page
//!   clips it, and embedded as an image — a mesh, a function-based shading, a
//!   CMYK ramp, a tiling pattern — and each is named ([`SvgWarning::Rasterised`]).
//! - **A transparency group is a `<g>`** with the group's constant alpha as
//!   `opacity`, which is 11.4's group compositing for the normal blend mode.
//! - **A soft mask is a `<mask>`** in page space (`svg_out/masks.rs`): its
//!   group's content in the greys that the mask's values are, `/BC` a rectangle
//!   of the page under it, and `/TR` applied to each grey. SVG 1.1 §14.4 and CSS
//!   Masking read a luminance in two ways, and of a grey they read the same. A
//!   mask that no such content states — a `/TR` that is no straight line, a
//!   blend mode or a knockout in the group — is one picture of its values at
//!   [`SvgOptions::raster_scale`], and named
//!   ([`SvgWarning::SoftMaskRasterised`]). It masks each element drawn under it,
//!   as 11.6.4.3 has it: elements that lie apart share a `<g>` that names it.
//!
//! # What is refused, by name
//!
//! The writer never emits a `<pattern>` or a `<filter>`. The first is its own
//! choice, since `tinker-pdf-svg` reads one; the second no reader here draws,
//! so a file this writes is one this repository can read back whole. Where a
//! page needs one, the writer says so instead of dropping it silently
//! (ruling 10):
//!
//! - a **blend mode** other than `Normal` needs `<filter>`'s `feBlend`; the
//!   element is drawn with the normal one — [`SvgWarning::BlendModeRefused`];
//! - a **knockout group** has no SVG spelling at all; it is drawn as an
//!   ordinary group — [`SvgWarning::KnockoutRefused`], and
//!   [`SvgWarning::AppearanceKnockoutRefused`] for one that is an annotation's
//!   appearance;
//! - a **tiling pattern** would be a `<pattern>`; it is rasterised instead,
//!   which is the fallback and not a refusal, and named as one.
//!
//! What a render of the same page would report — an image codec this build
//! lacks (drawn as the renderer's grey placeholder), a shading or pattern it
//! does not paint, a font with no outline, a damaged image, a hidden layer,
//! a text clip with no glyphs, and anything the renderer said while drawing a
//! rasterised paint — is reported in the renderer's own words, as
//! [`SvgWarning::Render`], so one vocabulary names one fact.
//!
//! # How large the output may be
//!
//! **At most [`MAX_SVG_BYTES`] of elements**, or the smaller
//! [`SvgOptions::max_bytes`] a caller asks for. Markup is the one thing the
//! writer allocates in proportion to what the page *does* rather than to what
//! the file holds — every operator is an element, every image draw a picture,
//! every rasterised paint a page-sized raster — so a short content stream,
//! and a shorter one through a fan of forms, asks for as much as it likes. An
//! element that would take the markup past the budget is not written, and
//! nothing after it is: the writer reports [`SvgWarning::Truncated`] and
//! tells the replay to stop, and the document it hands back is well-formed
//! and ends where the budget did. The root element, `<defs>`' own tags and
//! the `</g>` of each group still open are outside the count, a few hundred
//! bytes in all. One element is built in pieces that could each outrun the
//! budget — a zero-width dashed line under a stretch, whose dashes are cut
//! and written one by one — and its cutting stops where the budget has no
//! room left, so it never holds more than the budget before it is refused.

use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::Arc;

use tinker_pdf_color::{ColorSpace, Function};
use tinker_pdf_content::{
    interpret, replay, BlendMode, Device, Glyph, GraphicsState, Group, ImageRef, LineCap, LineJoin,
    MarkedProps, MaskGroup, Matrix, PathSegment, TextRenderMode,
};
use tinker_pdf_cos::pages as cos_pages;
use tinker_pdf_render::{
    page_pixels_within, page_scale_within, region_canvas_clear, user_space_pen, DecodedImage,
    GlyphSource, ImageRequest, PatternPaint, PixelRegion, Renderer, Shading,
};

use crate::analysis::raster_cap;
use crate::annots::{self, AppearanceDevice};
use crate::resources::PageResources;
use crate::{DisplayList, LayerOptions, Page, PixelFormat, RenderWarning, Sheet};

mod masks;

use masks::{Drawing, Held, Keeping, MaskEntry};

/// How a page is written as SVG. See [`Page::to_svg`].
///
/// A page for the web, without the notes that are on it, and in no more than a megabyte:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder};
/// use tinker_pdf::SvgOptions;
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| page.raw(b"20 20 60 60 re f"));
/// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
/// let mut options = SvgOptions::default();
/// options.annotations = false;
/// options.max_bytes = 1 << 20;
/// let svg = page.to_svg(&options);
/// assert!(svg.markup.len() < options.max_bytes && svg.warnings.is_empty());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct SvgOptions {
    /// Whether annotations' appearances are written after the content, as
    /// [`crate::RenderOptions::annotations`] decides for a render. On by
    /// default.
    ///
    /// The annotations written are those a render naming no usage draws, for
    /// the screen (12.5.3): not `/Hidden`, not `/NoView`, not `/Invisible` on a
    /// subtype ISO 32000 does not define, and not one whose `/OC`, or whose
    /// appearance's, the default configuration's initial states turn off,
    /// which is named as `SvgWarning::Render` of
    /// `RenderWarning::HiddenOptionalContent`; nor a reply to another
    /// annotation of the page (Table 170). A 3D
    /// annotation is written as its normal appearance
    /// ([`ArtworkRendering::Never`](crate::three_d::ArtworkRendering::Never)).
    pub annotations: bool,
    /// Pixels per point for what is rasterised — a shading no gradient can
    /// state exactly, a tiling pattern, a soft mask no `<mask>` of vectors
    /// states. 2 by default, which is 144 dpi;
    /// clamped to `0.25..=16`, and a value that is not a finite positive
    /// number is read as the default.
    pub raster_scale: f64,
    /// The most markup the writer may produce, in bytes of elements: see the
    /// module documentation's *How large the output may be*.
    /// [`MAX_SVG_BYTES`] by default, and never more — a larger value is read
    /// as that cap, so this lowers the ceiling and cannot raise it.
    pub max_bytes: usize,
}

impl Default for SvgOptions {
    fn default() -> Self {
        SvgOptions {
            annotations: true,
            raster_scale: 2.0,
            max_bytes: MAX_SVG_BYTES,
        }
    }
}

/// The most markup one page's SVG may hold, in bytes of elements.
///
/// What a page's markup costs is what the page *does*: every operator an
/// element, every image `Do` a picture, every rasterised paint a raster the
/// size of the region it paints. So a short content stream — and a shorter
/// one through a fan of forms — asks for as much as it likes, which a render
/// of the same page, holding one canvas, never does. Past this the writer
/// stops, says so ([`SvgWarning::Truncated`]) and hands back the well-formed
/// document it has.
///
/// A larger number is read as this one, so a program that asks for more says what it gets:
///
/// ```
/// use tinker_pdf::MAX_SVG_BYTES;
///
/// let asked_for = 1usize << 30;
/// let told = format!("At most {} MB a page.", asked_for.min(MAX_SVG_BYTES) >> 20);
/// assert_eq!(told, "At most 256 MB a page.");
/// ```
///
/// | | Bytes of markup |
/// | --- | --- |
/// | The most any fixture in this repository spends | 266 127 |
/// | A 200-page comic, whose largest page is a 2000 x 3000 scan | 32 100 000 |
/// | A dense 200-page fixed document, a 300 dpi US Letter scan on the page | 46 000 000 |
/// | A 300-page reflowable book, the same plate on a page of text | 46 000 000 |
/// | **This cap** | **256 MiB** |
///
/// The yardsticks are pictures, because a picture is the largest thing one
/// element can be: every image is embedded as an RGBA PNG, so the worst case
/// is its samples incompressible — four bytes a pixel and one a row, in
/// base64's four characters for three. A 2000 x 3000 comic scan is 24 003 000
/// bytes of PNG and 32 004 000 of markup, rounded up for the chunks; a
/// 2 550 x 3 300 full-page scan at 300 dpi is 33 663 300 and 44 884 400, and a
/// fixed page's two thousand elements and forty thousand segments, or a
/// book page's text as glyph outlines, add about a megabyte. The cap clears
/// the largest by 5.8x. The fixtures' figure is the largest page any suite
/// writes at this cap, measured 2 October 2026: `svg_output.rs`'s 4 100 draws
/// of one picture, 4 096 of them references. The test that fires this cap
/// lowers [`SvgOptions::max_bytes`] rather than writing a quarter of a
/// gigabyte, and a unit test holds the lowering to never being a raising.
///
/// Reachable: a content stream as long as `MAX_DECODED_STREAM` allows of
/// `0 0 m 1 1 l S`, fourteen bytes an operator, writes a stroked `<path>` of
/// about seventy bytes for each — 640 MiB, two and a half times this cap,
/// before any form multiplies it.
pub const MAX_SVG_BYTES: usize = 256 << 20;

/// The size from which a picture — an image's PNG, or a rasterised paint's —
/// is written once and referenced after, in bytes of PNG.
///
/// A `<use>` and its transform are about a hundred bytes, and a picture
/// written in place is its PNG in base64 — a third larger — and a hundred and
/// fifty bytes of attributes. From half a kilobyte, a reference costs an
/// eighth of a copy.
const REUSE_AT: usize = 512;

/// How many `<use>` references one page's markup may make: as many as
/// `tinker-pdf-svg` expands, so the reader never refuses a file for them.
const MAX_REFERENCES: usize = 4_096;

/// How many nodes and how many segments of paths `tinker-pdf-svg` draws of one file.
const DRAWN: (usize, usize) = (65_536, 1 << 20);

/// The reader's own numbers, which this writer keeps to in a build without it.
#[cfg(feature = "svg")]
const _: () = {
    let limits = tinker_pdf_svg::Limits::DEFAULT;
    assert!(MAX_REFERENCES == limits.max_uses);
    assert!(DRAWN.0 == limits.max_nodes && DRAWN.1 == limits.max_segments);
};

/// The budget a write runs under: the caller's, and never more than the cap.
fn budget(options: &SvgOptions) -> usize {
    options.max_bytes.min(MAX_SVG_BYTES)
}

/// A page as SVG 1.1.
///
/// A page in the middle of another page of the web, at the size that it is:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder};
/// use tinker_pdf::{Svg, SvgOptions};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| page.raw(b"20 20 60 60 re f"));
/// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
/// let svg: Svg = page.to_svg(&SvgOptions::default());
/// let at = svg.markup.find("<svg").ok_or("it is no drawing")?;
/// let html = format!("<div style=\"width: {}pt\">{}</div>", svg.width, &svg.markup[at..]);
/// assert!(html.starts_with("<div style=\"width: 200pt\"><svg "));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct Svg {
    /// The document, UTF-8.
    pub markup: String,
    /// The page's displayed width in points, which is the root's `width` and
    /// the first `viewBox` extent.
    pub width: f64,
    /// Its height, likewise.
    pub height: f64,
    /// Everything the page asked for that SVG 1.1, as this writer and
    /// `tinker-pdf-svg` understand it, could not say.
    pub warnings: Vec<SvgWarning>,
}

/// Something the page drew that the SVG says differently or not at all.
///
/// Deduplicated: each distinct warning once per page, however many times the
/// page asked — and each names the object it touched (ruling 10), so two
/// shadings rasterised are two warnings and a caller can tell which.
///
/// What of a page is a picture in its drawing, and is not as sharp as the rest when it is
/// looked at closely:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, SvgOptions, TilingPattern, TilingType};
/// use tinker_pdf::{Rasterised, SvgWarning};
///
/// # let mut builder = DocumentBuilder::new();
/// # let dots = TilingPattern {
/// #     bbox: [0.0, 0.0, 4.0, 4.0],
/// #     x_step: 4.0,
/// #     y_step: 4.0,
/// #     matrix: None,
/// #     tiling_type: TilingType::ConstantSpacing,
/// #     content: b"1 1 2 2 re f",
/// # };
/// # builder.add_tiling_pattern(b"Dots", &dots);
/// # builder.add_page(200.0, 100.0, |page| {
/// #     page.set_fill_pattern(b"Dots");
/// #     page.raw(b"20 20 60 60 re f");
/// # });
/// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
/// let svg = page.to_svg(&SvgOptions::default());
/// let is_a_pattern = |warning: &SvgWarning| {
///     matches!(warning, SvgWarning::Rasterised { what: Rasterised::TilingPattern, .. })
/// };
/// assert_eq!(svg.warnings.iter().filter(|warning| is_a_pattern(warning)).count(), 1);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum SvgWarning {
    /// Drawn as an embedded raster at [`SvgOptions::raster_scale`] rather
    /// than as vectors.
    ///
    /// Remedy: raise `SvgOptions::raster_scale`, where the picture is to be
    /// looked at from close by.
    Rasterised {
        /// What was.
        what: Rasterised,
        /// Its resource name: the shading `sh` painted, or the pattern a fill
        /// or a stroke was painted with, in the scope it was drawn in.
        name: String,
    },
    /// A soft mask (11.6.5) written as one picture of its values at
    /// [`SvgOptions::raster_scale`] rather than as vectors: one whose `/TR` is
    /// no straight line, whose group has a blend mode or a knockout that its
    /// values depend on, or whose content is more than is kept of a page or than a
    /// reader of the file would expand for everything it masks.
    ///
    /// Remedy: raise `SvgOptions::raster_scale`, where the picture is to be
    /// looked at from close by.
    SoftMaskRasterised {
        /// The mask's transparency group, the `/SMask` dictionary's `/G`, by
        /// reference; `None` for one reached without one. The group rather
        /// than the `ExtGState` that installed it, because a device is handed
        /// the state a `gs` made and never the `gs`.
        group: Option<crate::ObjRef>,
    },
    /// A blend mode other than `Normal` (11.3.5) — `feBlend`, a `<filter>` —
    /// drawn with the normal one.
    ///
    /// Named by the mode alone. The `ExtGState` that set it is the object a
    /// caller would want, and a device never learns it: the interpreter
    /// applies a `gs` to the state and hands every device the result.
    ///
    /// Remedy: render that part of the page as a picture, where the blending
    /// counts.
    BlendModeRefused {
        /// The mode's name as ISO 32000 writes it.
        mode: &'static str,
    },
    /// A knockout transparency group (11.4.5), drawn as an ordinary one.
    ///
    /// Remedy: render that part of the page as a picture, where the group
    /// counts.
    KnockoutRefused {
        /// The group's form XObject, by the resource name it was invoked
        /// with.
        form: String,
    },
    /// An annotation's appearance that is a knockout group (12.5.5), drawn as an
    /// ordinary one.
    ///
    /// Remedy: render that part of the page as a picture, where the group
    /// counts.
    AppearanceKnockoutRefused {
        /// The annotation, by its position in the page's `/Annots`: no resource
        /// name invokes its appearance.
        annotation: usize,
    },
    /// The markup reached its budget — [`SvgOptions::max_bytes`], at most
    /// [`MAX_SVG_BYTES`] — and what the page drew from that point on is not
    /// in it. The document is well-formed and ends there.
    ///
    /// Remedy: raise `SvgOptions::max_bytes`, or render the page as a picture.
    Truncated {
        /// The budget, in bytes of elements.
        limit: usize,
    },
    /// What a render of the page says, in the renderer's own words, about
    /// something the writer met too: a font with no outline, an image this
    /// build cannot decode (a grey placeholder stands in for it, as on a
    /// render), a shading or pattern it does not paint, an image decoded
    /// with damage tolerated, a hidden layer, a text clip with no glyphs —
    /// and whatever the renderer said while drawing a rasterised paint.
    Render(RenderWarning),
}

/// What [`SvgWarning::Rasterised`] rasterised.
///
/// What to tell somebody of a drawing that is part picture:
///
/// ```
/// use tinker_pdf::Rasterised;
///
/// let told = |what: Rasterised| match what {
///     Rasterised::Shading => "a blend of colours",
///     Rasterised::TilingPattern => "a pattern",
///     Rasterised::PatternedStroke => "a line drawn in a pattern",
///     Rasterised::PatternedStencil => "a stencil filled with a pattern",
///     _ => "a part of it",
/// };
/// assert_eq!(told(Rasterised::Shading), "a blend of colours");
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Rasterised {
    /// A shading painted by `sh` or as a shading pattern, whose function,
    /// colour space, extension or geometry no SVG gradient states exactly.
    Shading,
    /// A tiling pattern (8.7.3), whose SVG spelling is the `<pattern>` this
    /// writer does not emit.
    TilingPattern,
    /// A stroke painted with a pattern.
    PatternedStroke,
    /// A stencil mask painted with a pattern (8.9.6.2).
    PatternedStencil,
}

impl Page {
    /// The page as SVG 1.1. See the module documentation of `svg_out` for
    /// every decision the output makes, and [`SvgWarning`] for what it says
    /// when it cannot.
    ///
    /// Records the page as [`Page::display_list`] does and writes the
    /// recording; a caller that already holds a list calls
    /// [`DisplayList::to_svg`] and interprets nothing.
    ///
    /// A page as a drawing that stays sharp however near it is looked at:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder, SvgOptions};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |page| page.raw(b"1 0 0 rg 20 20 60 60 re f"));
    /// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
    /// let svg = page.to_svg(&SvgOptions::default());
    /// assert_eq!((svg.width, svg.height), (200.0, 100.0));
    /// assert!(svg.markup.contains("<path ") && svg.markup.ends_with("</svg>\n"));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn to_svg(&self, options: &SvgOptions) -> Svg {
        self.display_list().to_svg(options)
    }
}

impl DisplayList {
    /// The recorded page as SVG 1.1. See [`Page::to_svg`].
    ///
    /// A list that is not retained ([`DisplayList::is_retained`]) has no
    /// recording to replay, so the page is interpreted into the writer
    /// directly, as [`Page::render`] interprets it into the renderer; and so
    /// is one recorded for a usage ([`DisplayList::usage`]), whose calls carry
    /// that usage's optional-content states where SVG draws no usage's.
    ///
    /// A drawing beside the picture of a page, both of one recording:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder, RenderOptions, SvgOptions};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |page| page.raw(b"20 20 60 60 re f"));
    /// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
    /// let list = page.display_list();
    /// let (svg, bitmap) =
    ///     (list.to_svg(&SvgOptions::default()), list.render(&RenderOptions::default()));
    /// assert_eq!((svg.width, svg.height), (f64::from(bitmap.width), f64::from(bitmap.height)));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn to_svg(&self, options: &SvgOptions) -> Svg {
        let page = self.page();
        let (width, height) = page.size();
        let base = page.base_at(1.0);
        if !self.is_retained()
            || self.usage().is_some()
            || *self.layers() != LayerOptions::default()
        {
            let resources = PageResources::new(&page.doc, &page.inner, page.fonts.as_ref());
            let mut writer = Writer::new(&resources, base, page, options);
            let content = cos_pages::content_bytes(&page.doc, &page.inner);
            interpret(&content, Matrix::IDENTITY, &mut writer, &resources);
            if options.annotations {
                annots::draw(
                    &page.doc,
                    &page.inner,
                    page.fonts.as_ref(),
                    &mut writer,
                    resources.operation(),
                    self.placement(1.0),
                    annots::Kinds::ALL,
                );
            }
            return writer.finish_with(&resources, width, height);
        }
        // Resources of this write's own over the list's caches, so what it
        // reports is what it met — `DisplayList::render`'s reason exactly —
        // and each annotation's kept scope bound to this write's operation.
        let resources = self.resources().for_one_render();
        resources.note_missing_fonts(self.interpreted_missing());
        resources.note_repaired_spaces(self.interpreted_repairs());
        let mut writer = Writer::new(&resources, base, page, options);
        replay(self.content(), &mut writer);
        if options.annotations {
            for annotation in self.annotation_layers() {
                let Some(kept) = annotation.plain() else {
                    continue;
                };
                writer.annotation(annotation.index, annotation.widget);
                // An SVG is the page at magnification 1, its `/Rotate` applied:
                // `/NoRotate` places an annotation, `/NoZoom` does not move one.
                let (faces, placement) = (page.fonts.as_ref(), self.placement(1.0));
                kept.draw(&page.doc, faces, placement, &resources, &mut writer);
            }
        }
        writer.finish_with(&resources, width, height)
    }
}

impl AppearanceDevice for Writer<'_> {
    fn push_scope(&mut self, scope: Arc<PageResources>) {
        self.push_resources(scope);
    }

    fn pop_scope(&mut self) {
        self.pop_resources();
    }

    fn annotation(&mut self, index: usize, _widget: bool) {
        self.annotation = Some(index);
    }
}

/// The resource scope names resolve in: the page's, a form's, an
/// annotation's. The renderer's `Scope`, for the same reason.
enum Scope<'a> {
    Borrowed(&'a PageResources),
    Owned(Arc<PageResources>),
}

impl core::ops::Deref for Scope<'_> {
    type Target = PageResources;

    fn deref(&self) -> &PageResources {
        match self {
            Scope::Borrowed(resources) => resources,
            Scope::Owned(resources) => resources,
        }
    }
}

/// What the glyphs a text object showed in a clipping mode clip by (9.3.6): their
/// outlines, and whether there was any, whether or not it had one.
#[derive(Default)]
struct TextClip {
    path: Vec<PathSegment>,
    is_asked: bool,
}

/// One clip in force: its `<clipPath>`, and the path again in page space so
/// a rasterised paint can be clipped as the page clips it.
#[derive(Clone)]
struct ClipEntry {
    id: u32,
    path: Vec<PathSegment>,
    even_odd: bool,
    /// The clip's bounding box in SVG units, `[x0, y0, x1, y1]`.
    bounds: [f64; 4],
}

/// Some of the page's pixels, for what is rasterised.
struct Pixels {
    region: PixelRegion,
    /// The whole page's size in pixels.
    page: (u32, u32),
    /// The page's transform to them.
    base: Matrix,
    /// Where the region is in SVG units, as the unit square's transform.
    to_page: Matrix,
}

/// The page's geometry, for a rasterised paint to be drawn in.
struct Geometry {
    sheet: Sheet,
    width: f64,
    height: f64,
}

/// The device.
struct Writer<'a> {
    /// The page's own resources, in whose scope its content begins.
    resources: &'a PageResources,
    glyphs: Scope<'a>,
    form_scopes: Vec<Option<Scope<'a>>>,
    /// The scope each Type 3 glyph procedure running in its font's own
    /// `/Resources` displaced (Table 121), `None` where it runs where shown.
    type3_scopes: Vec<Option<Scope<'a>>>,
    /// The resource name of every form entered and not yet ended, innermost
    /// last, so a refusal about a group can name the form that carries it.
    form_names: Vec<Vec<u8>>,
    /// The annotation whose appearance is being written, by its position in
    /// `/Annots`: `None` while the page's content is.
    annotation: Option<usize>,
    /// The scope each appearance displaced, and what was in force before it.
    pushed: Vec<(Scope<'a>, Held)>,
    /// PDF default space to SVG units: displayed points, `y` down.
    base: Matrix,
    geometry: Geometry,
    raster_scale: f64,
    defs: String,
    /// What is drawn into now: the page, or the content of a soft mask.
    now: Drawing,
    /// The bytes of what stands aside meanwhile.
    aside: usize,
    /// The soft masks that were set, each once.
    masks: Vec<MaskEntry>,
    /// The soft mask whose group is being run.
    keeping: Option<Keeping<'a>>,
    /// The bytes that the kept calls of `masks` hold.
    kept_bytes: usize,
    next_id: u32,
    /// Every `<g>` a group opened, for the group budget's report.
    opened: u32,
    warnings: Vec<SvgWarning>,
    /// The most bytes of elements there may be together.
    limit: usize,
    /// Whether an element was refused for the budget, after which nothing
    /// more is written and the replay is told to stop.
    spent: bool,
    /// Every picture written once into `defs`, by its PNG and its
    /// `image-rendering`, and the id it was written under.
    pictures: HashMap<(Vec<u8>, Option<&'static str>), u32>,
    /// `<use>` references written, against [`MAX_REFERENCES`].
    references: usize,
}

impl<'a> Writer<'a> {
    fn new(
        resources: &'a PageResources,
        base: Matrix,
        page: &Page,
        options: &SvgOptions,
    ) -> Writer<'a> {
        let (width, height) = page.size();
        let raster_scale = if options.raster_scale.is_finite() && options.raster_scale > 0.0 {
            options.raster_scale.clamp(0.25, 16.0)
        } else {
            SvgOptions::default().raster_scale
        };
        Writer {
            resources,
            glyphs: Scope::Borrowed(resources),
            form_scopes: Vec::new(),
            type3_scopes: Vec::new(),
            form_names: Vec::new(),
            annotation: None,
            pushed: Vec::new(),
            base,
            geometry: Geometry {
                sheet: page.sheet(),
                width,
                height,
            },
            raster_scale,
            defs: String::new(),
            now: Drawing::default(),
            aside: 0,
            masks: Vec::new(),
            keeping: None,
            kept_bytes: 0,
            next_id: 0,
            opened: 0,
            warnings: Vec::new(),
            limit: budget(options),
            spent: false,
            pictures: HashMap::new(),
            references: 0,
        }
    }

    /// Whether `more` bytes of elements fit in the budget. The first time
    /// they do not, the writer is spent: it says so once, writes nothing
    /// more, and answers the replay's `is_cancelled` with yes.
    fn room(&mut self, more: usize) -> bool {
        if self.spent {
            return false;
        }
        if more > self.room_left() {
            self.spent = true;
            let limit = self.limit;
            self.warn(SvgWarning::Truncated { limit });
            return false;
        }
        true
    }

    /// The bytes of elements the budget has left.
    fn room_left(&self) -> usize {
        let written = [self.defs.len(), self.now.body.len(), self.aside];
        self.limit
            .saturating_sub(written.into_iter().fold(0, usize::saturating_add))
    }

    /// Writes an element into the body, if the budget has room for it.
    fn put(&mut self, element: &str) -> bool {
        if !self.room(element.len()) {
            return false;
        }
        self.now.body.push_str(element);
        true
    }

    /// Writes a definition into `<defs>`, if the budget has room for it.
    fn define(&mut self, element: &str) -> bool {
        if !self.room(element.len()) {
            return false;
        }
        self.defs.push_str(element);
        true
    }

    /// A picture — PNG bytes on the unit square — placed by `to_page`, as the
    /// element that draws it: an `<image>` in place, or a `<use>` of the one
    /// written into `<defs>` the first time these bytes were drawn (see the
    /// module documentation for which). `extra` is the draw's own
    /// attributes. `None` when the budget had no room for the definition.
    fn picture(
        &mut self,
        png: &[u8],
        rendering: Option<&'static str>,
        to_page: &Matrix,
        extra: &str,
    ) -> Option<String> {
        let rendering_attr = rendering
            .map(|r| format!(" image-rendering=\"{r}\""))
            .unwrap_or_default();
        let placed = matrix_attr(to_page);
        if png.len() < REUSE_AT || self.references >= MAX_REFERENCES {
            // Checked before the base64 is made, which is a third larger
            // than what it encodes and pointless to build past the budget.
            if !self.room(png.len().saturating_mul(4) / 3) {
                return None;
            }
            return Some(format!(
                "<image x=\"0\" y=\"0\" width=\"1\" height=\"1\" preserveAspectRatio=\"none\"\
                 {rendering_attr} transform=\"{placed}\"{extra} \
                 xlink:href=\"data:image/png;base64,{}\"/>",
                base64(png)
            ));
        }
        let key = (png.to_vec(), rendering);
        let id = match self.pictures.get(&key) {
            Some(&id) => id,
            None => {
                if !self.room(png.len().saturating_mul(4) / 3) {
                    return None;
                }
                let id = self.id();
                let definition = format!(
                    "<image id=\"p{id}\" x=\"0\" y=\"0\" width=\"1\" height=\"1\" \
                     preserveAspectRatio=\"none\"{rendering_attr} \
                     xlink:href=\"data:image/png;base64,{}\"/>\n",
                    base64(png)
                );
                if !self.define(&definition) {
                    return None;
                }
                self.pictures.insert(key, id);
                id
            }
        };
        self.references += 1;
        Some(format!(
            "<use xlink:href=\"#p{id}\" transform=\"{placed}\"{extra}/>"
        ))
    }

    /// Begins an appearance, which names its resources in `resources` and which no
    /// clip that the page's content leaves in force, or leaves a text object open to
    /// make, cuts: `Renderer::push_resources` has why.
    fn push_resources(&mut self, resources: Arc<PageResources>) {
        let outer = std::mem::replace(&mut self.glyphs, Scope::Owned(resources));
        self.pushed.push((outer, self.now.put_aside()));
    }

    fn pop_resources(&mut self) {
        if let Some((outer, held)) = self.pushed.pop() {
            self.glyphs = outer;
            self.now.put_back(held);
        }
    }

    /// [`Writer::finish`], after what `Page::render` adds once its renderer
    /// finishes, for the same two reasons: a glyph a font could not name is a
    /// `.notdef` outline and never reaches the device's own count, and a
    /// damaged image is drawn and named (ruling 10).
    fn finish_with(mut self, resources: &PageResources, width: f64, height: f64) -> Svg {
        if !resources.missing_fonts().is_empty() {
            self.warn(SvgWarning::Render(RenderWarning::UnreadableFont));
        }
        let mut refused = resources.refused_scripts();
        crate::sort::ascending(&mut refused);
        for (font, script) in refused {
            self.warn(SvgWarning::Render(RenderWarning::ScriptNotDrawn {
                font,
                script,
            }));
        }
        for (name, reason) in resources.damaged_images() {
            self.warn(SvgWarning::Render(RenderWarning::DamagedImage {
                name,
                reason,
            }));
        }
        for (name, reason) in resources.repaired_spaces() {
            self.warn(SvgWarning::Render(RenderWarning::RepairedColorSpace {
                name,
                reason,
            }));
        }
        // Every list the resources keep of what they tolerated is said, as a
        // render says it. A write keeps what it computes for itself, so no
        // budget takes an image it embeds below its full size.
        for (name, factor) in resources.reduced_images() {
            self.warn(SvgWarning::Render(RenderWarning::ReducedImage {
                name,
                factor,
            }));
        }
        self.finish(width, height)
    }

    fn finish(mut self, width: f64, height: f64) -> Svg {
        self.now.close();
        let (w, h) = (num(width), num(height));
        let mut markup = String::with_capacity(self.defs.len() + self.now.body.len() + 256);
        markup.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
        let _ = writeln!(
            markup,
            "<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" \
             version=\"1.1\" width=\"{w}pt\" height=\"{h}pt\" viewBox=\"0 0 {w} {h}\">"
        );
        if !self.defs.is_empty() {
            markup.push_str("<defs>\n");
            markup.push_str(&self.defs);
            markup.push_str("</defs>\n");
        }
        markup.push_str(&self.now.body);
        markup.push_str("</svg>\n");
        Svg {
            markup,
            width,
            height,
            warnings: self.warnings,
        }
    }

    fn warn(&mut self, warning: SvgWarning) {
        if !self.warnings.contains(&warning) {
            self.warnings.push(warning);
        }
    }

    fn id(&mut self) -> u32 {
        self.next_id = self.next_id.saturating_add(1);
        self.next_id
    }

    /// The `clip-path` attribute for what is in force.
    fn clip_attr(&self) -> String {
        let clip = self.now.clips.last();
        clip.map_or(String::new(), |clip| {
            format!(" clip-path=\"url(#c{})\"", clip.id)
        })
    }

    /// The clip's bounding box in SVG units, or the page.
    fn clip_bounds(&self) -> [f64; 4] {
        let page = [0.0, 0.0, self.geometry.width, self.geometry.height];
        self.now.clips.iter().fold(page, |acc, clip| {
            [
                acc[0].max(clip.bounds[0]),
                acc[1].max(clip.bounds[1]),
                acc[2].min(clip.bounds[2]),
                acc[3].min(clip.bounds[3]),
            ]
        })
    }

    fn note_blend(&mut self, mode: BlendMode) {
        // In a mask's content no mode is met that its values depend on.
        if mode != BlendMode::Normal && self.now.tone.is_none() {
            self.warn(SvgWarning::BlendModeRefused {
                mode: blend_name(mode),
            });
        }
    }

    /// A filled area: a solid colour, or a pattern.
    fn fill(&mut self, path: &[PathSegment], even_odd: bool, state: &GraphicsState) {
        if self.spent {
            return;
        }
        self.note_blend(state.blend);
        if let Some(name) = &state.fill_pattern {
            let name = name.clone();
            self.pattern_fill(path, even_odd, &name, state);
            return;
        }
        let d = path_data(path, &self.base);
        if d.is_empty() {
            return;
        }
        let colour = self.colour(state.fill_color);
        let mut element = format!("<path d=\"{d}\" fill=\"{colour}\"");
        if even_odd {
            element.push_str(" fill-rule=\"evenodd\"");
        }
        push_opacity(&mut element, "fill-opacity", state.fill_alpha);
        element.push_str(&self.clip_attr());
        element.push_str("/>\n");
        self.draw(&element, path.len(), path_bounds(path, &self.base));
    }

    /// A stroked outline.
    fn stroke(&mut self, path: &[PathSegment], state: &GraphicsState) {
        if self.spent {
            return;
        }
        self.note_blend(state.blend);
        let to_page = state.ctm.then(&self.base);
        let scale = to_page.expansion();
        // 8.4.3.2 measures the pen in user space. Under a similarity that is
        // one width in page space, the user width times the expansion, which
        // is how the renderer strokes it too; under any other map it is not,
        // and `user_space_pen` — the renderer's own decision — says so with
        // the map's largest stretch `k`.
        let pen = user_space_pen(&to_page).and_then(|k| Some((k, inverse(&state.ctm)?)));
        if let Some(pattern) = &state.stroke_pattern {
            let pattern = pattern.clone();
            let reach = pen.map_or(scale, |(k, _)| k);
            let bounds = grow(path_bounds(path, &self.base), state.line_width * reach);
            let path = path.to_vec();
            let state = state.clone();
            self.rasterise(
                bounds,
                Rasterised::PatternedStroke,
                &pattern,
                move |renderer| {
                    renderer.stroke_path(&path, &state);
                },
            );
            return;
        }
        let dashed = state.dashes.iter().all(|d| d.is_finite() && *d >= 0.0)
            && state.dashes.iter().any(|d| *d > 0.0);
        let path = &*with_dots(path, state.line_cap);
        // What is written: the path data, the width, the factor the dash
        // array is scaled by, the `transform` the path is under, and whether
        // the dashes are already cut.
        let (d, width, factor, under, cut) = match pen {
            // Under a map that is not a similarity the path is written in a
            // space `k` times user space — a similarity of it, so the pen is
            // round there and SVG 1.1 §11.4 strokes it in user space exactly
            // as 8.4.3.2 does — and carried to the page by `transform`, which
            // only shrinks: its stretches are 1 and the ratio of the two. The
            // coordinates are page-sized, so four places are as fine as a
            // page-space path's.
            Some((k, back)) if state.line_width.is_finite() && state.line_width > 0.0 => (
                path_data(path, &back.then(&Matrix::scale(k, k))),
                state.line_width * k,
                k,
                Some(Matrix::scale(1.0 / k, 1.0 / k).then(&to_page)),
                false,
            ),
            // A zero width is 8.4.3.2's thinnest line, which is the device's
            // and the same in every direction, so it is written in page
            // space. Its dashes are user-space lengths, and under this map no
            // one dash array says them, so the dashes are cut here — in user
            // space, as the renderer cuts them — and written as the pieces.
            Some((k, back)) if dashed => (
                dashed_pieces(path, &back, &to_page, state, k, self.room_left()),
                THINNEST,
                k,
                None,
                true,
            ),
            _ => (
                path_data(path, &self.base),
                if state.line_width * scale > 0.0 {
                    state.line_width * scale
                } else {
                    THINNEST
                },
                scale,
                None,
                false,
            ),
        };
        if d.is_empty() {
            return;
        }
        let mut element = format!(
            "<path d=\"{d}\" fill=\"none\" stroke=\"{}\" stroke-width=\"{}\"",
            self.colour(state.stroke_color),
            num(width)
        );
        if let Some(under) = &under {
            let _ = write!(element, " transform=\"{}\"", pen_matrix_attr(under));
        }
        match state.line_cap {
            LineCap::Butt => {}
            LineCap::Round => element.push_str(" stroke-linecap=\"round\""),
            LineCap::Square => element.push_str(" stroke-linecap=\"square\""),
        }
        match state.line_join {
            LineJoin::Miter => {}
            LineJoin::Round => element.push_str(" stroke-linejoin=\"round\""),
            LineJoin::Bevel => element.push_str(" stroke-linejoin=\"bevel\""),
        }
        let miter = state.miter_limit;
        if miter.is_finite() && miter >= 1.0 {
            let _ = write!(element, " stroke-miterlimit=\"{}\"", num(miter));
        }
        let dashes: Vec<f64> = if cut {
            Vec::new()
        } else {
            state.dashes.iter().map(|d| d * factor).collect()
        };
        if dashes.iter().all(|d| d.is_finite() && *d >= 0.0) && dashes.iter().any(|d| *d > 0.0) {
            let list: Vec<String> = dashes.iter().map(|d| num(*d)).collect();
            let _ = write!(element, " stroke-dasharray=\"{}\"", list.join(","));
            let phase = state.dash_phase * factor;
            if phase != 0.0 && phase.is_finite() {
                let _ = write!(element, " stroke-dashoffset=\"{}\"", num(phase));
            }
        }
        push_opacity(&mut element, "stroke-opacity", state.stroke_alpha);
        // How far the pen reaches from the path: a mitre as far as its limit
        // allows, a cap or a corner to the end of a diagonal.
        let reach = match state.line_join {
            LineJoin::Miter => state.miter_limit.max(2.0),
            LineJoin::Round | LineJoin::Bevel => 2.0,
        };
        let bounds = reaching(path_bounds(path, &self.base), width * reach / 2.0);
        let segments = if cut { d.len() / 4 } else { path.len() };
        let clip = self.clip_attr();
        if under.is_some() && !clip.is_empty() {
            // Not `clip-path` on the `<path>` that carries the pen's
            // `transform`: SVG 1.1 §14.3.5 reads a `userSpaceOnUse` clip in
            // the naming element's user space, its own `transform` included,
            // so the page-space clip would be carried through the pen's map
            // and cut in the wrong place. A `<g>` with no transform names it
            // in page space, as an image's `<g>` does.
            element.push_str("/>");
            self.draw(&format!("<g{clip}>{element}</g>\n"), segments, bounds);
            return;
        }
        element.push_str(&clip);
        element.push_str("/>\n");
        self.draw(&element, segments, bounds);
    }

    /// A fill with `/Pattern`: a gradient where one is exact, a raster
    /// otherwise.
    fn pattern_fill(
        &mut self,
        path: &[PathSegment],
        even_odd: bool,
        name: &[u8],
        state: &GraphicsState,
    ) {
        let d = path_data(path, &self.base);
        if d.is_empty() {
            return;
        }
        match self.glyphs.pattern(name) {
            Some(PatternPaint::Shading(shading, matrix)) => {
                // 8.7.2: placed in the default space of the stream the fill
                // is in, as the renderer places it.
                let to_page = matrix.then(&state.pattern_space).then(&self.base);
                if let Some(gradient) = self.gradient(&shading, &to_page) {
                    let mut element = format!("<path d=\"{d}\" fill=\"url(#g{gradient})\"");
                    if even_odd {
                        element.push_str(" fill-rule=\"evenodd\"");
                    }
                    push_opacity(&mut element, "fill-opacity", state.fill_alpha);
                    element.push_str(&self.clip_attr());
                    element.push_str("/>\n");
                    self.draw(&element, path.len(), path_bounds(path, &self.base));
                    return;
                }
                self.rasterise_fill(path, even_odd, state, Rasterised::Shading, name);
            }
            Some(PatternPaint::Tiling(_)) => {
                self.rasterise_fill(path, even_odd, state, Rasterised::TilingPattern, name);
            }
            Some(PatternPaint::Unsupported) | None => self.unpainted_pattern(name),
        }
    }

    /// Says that what the pattern `name` was to paint is not painted.
    fn unpainted_pattern(&mut self, name: &[u8]) {
        self.warn(SvgWarning::Render(RenderWarning::UnsupportedPattern {
            name: String::from_utf8_lossy(name).into_owned(),
        }));
    }

    /// The pattern `name` where the stencil mask `image` paints: in the fill
    /// colour (8.9.6.2), which is a pattern here.
    fn stencil_fill(&mut self, image: &ImageRef, name: &[u8], state: &GraphicsState) {
        match self.glyphs.pattern(name) {
            Some(PatternPaint::Shading(..) | PatternPaint::Tiling(_)) => {
                let bounds = path_bounds(&UNIT_SQUARE, &state.ctm.then(&self.base));
                self.rasterise(bounds, Rasterised::PatternedStencil, name, |renderer| {
                    renderer.draw_image(image, state);
                });
            }
            Some(PatternPaint::Unsupported) | None => self.unpainted_pattern(name),
        }
    }

    fn rasterise_fill(
        &mut self,
        path: &[PathSegment],
        even_odd: bool,
        state: &GraphicsState,
        what: Rasterised,
        name: &[u8],
    ) {
        let bounds = path_bounds(path, &self.base);
        let path = path.to_vec();
        let state = state.clone();
        self.rasterise(bounds, what, name, move |renderer| {
            renderer.fill_path(&path, &state, even_odd);
        });
    }

    /// Registers a gradient for `shading` seen through `to_page`, or `None`
    /// where no gradient is exact.
    fn gradient(&mut self, shading: &Shading, to_page: &Matrix) -> Option<u32> {
        if !to_page.is_finite() {
            return None;
        }
        let (element, stops) = match shading {
            Shading::Axial {
                space,
                function,
                coords,
                extend,
            } => {
                if *extend != (true, true) || !coords.iter().all(|v| v.is_finite()) {
                    return None;
                }
                let [x0, y0, x1, y1] = *coords;
                if x0 == x1 && y0 == y1 {
                    return None;
                }
                let stops = gradient_stops(space, function)?;
                (
                    format!(
                        "<linearGradient id=\"g{{id}}\" gradientUnits=\"userSpaceOnUse\" \
                         x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" gradientTransform=\"{}\">",
                        num(x0),
                        num(y0),
                        num(x1),
                        num(y1),
                        matrix_attr(to_page)
                    ),
                    stops,
                )
            }
            Shading::Radial {
                space,
                function,
                coords,
                extend,
            } => {
                let [fx, fy, r0, cx, cy, r1] = *coords;
                if !coords.iter().all(|v| v.is_finite()) || !extend.1 || r0 != 0.0 || r1 <= 0.0 {
                    return None;
                }
                // SVG 1.1 §13.2.3 moves a focal point outside the circle onto
                // it, which is a different picture from 8.7.4.5.4's cone; only
                // a focus strictly inside is the same one.
                if (fx - cx) * (fx - cx) + (fy - cy) * (fy - cy) >= r1 * r1 {
                    return None;
                }
                let stops = gradient_stops(space, function)?;
                (
                    format!(
                        "<radialGradient id=\"g{{id}}\" gradientUnits=\"userSpaceOnUse\" \
                         cx=\"{}\" cy=\"{}\" r=\"{}\" fx=\"{}\" fy=\"{}\" gradientTransform=\"{}\">",
                        num(cx),
                        num(cy),
                        num(r1),
                        num(fx),
                        num(fy),
                        matrix_attr(to_page)
                    ),
                    stops,
                )
            }
            _ => return None,
        };
        let id = self.id();
        let closing = if element.starts_with("<linear") {
            "</linearGradient>\n"
        } else {
            "</radialGradient>\n"
        };
        let mut definition = element.replace("{id}", &id.to_string());
        definition.push('\n');
        for (offset, rgb) in stops {
            let _ = writeln!(
                definition,
                "<stop offset=\"{}\" stop-color=\"{}\"/>",
                num(offset),
                colour_bytes(self.toned(rgb))
            );
        }
        definition.push_str(closing);
        // A gradient the budget has no room for is no gradient; the caller's
        // fallback is a raster, which the spent budget refuses in turn.
        self.define(&definition).then_some(id)
    }

    /// The pixels of the page at [`SvgOptions::raster_scale`] that `bounds`, in
    /// SVG units, meet; `None` where they meet none.
    fn pixels_in(&self, bounds: [f64; 4]) -> Option<Pixels> {
        let Geometry {
            sheet,
            width,
            height,
        } = self.geometry;
        let most = self.resources.limits().drawing.max_page_pixels;
        let scale = page_scale_within(width, height, self.raster_scale, most);
        let page = page_pixels_within(width, height, scale, most);
        let pixel = |v: f64, limit: u32| (v * scale).clamp(0.0, f64::from(limit));
        let (x0, y0) = (
            pixel(bounds[0], page.0).floor(),
            pixel(bounds[1], page.1).floor(),
        );
        let (x1, y1) = (
            pixel(bounds[2], page.0).ceil(),
            pixel(bounds[3], page.1).ceil(),
        );
        (x1 > x0 && y1 > y0).then(|| Pixels {
            // Both corners are inside the page's pixels, which `page_pixels`
            // bounds far below `u32::MAX`.
            region: PixelRegion::new(x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32),
            page,
            base: sheet.base_at(scale),
            to_page: Matrix {
                a: (x1 - x0) / scale,
                b: 0.0,
                c: 0.0,
                d: (y1 - y0) / scale,
                e: x0 / scale,
                f: y0 / scale,
            },
        })
    }

    /// Draws `paint` through the renderer over `bounds` (SVG units), clipped
    /// as the page is clipped, and embeds the pixels.
    fn rasterise(
        &mut self,
        bounds: [f64; 4],
        what: Rasterised,
        name: &[u8],
        paint: impl FnOnce(&mut Renderer<'_>),
    ) {
        if self.spent {
            return;
        }
        let clip = self.clip_bounds();
        let bounds = [
            bounds[0].max(clip[0]),
            bounds[1].max(clip[1]),
            bounds[2].min(clip[2]),
            bounds[3].min(clip[3]),
        ];
        let Some(pixels) = self.pixels_in(bounds) else {
            return;
        };
        let canvas = region_canvas_clear(pixels.region, PixelFormat::Rgba8);
        let mut renderer = Renderer::new(canvas, pixels.base, &*self.glyphs)
            .with_page_size(pixels.page.0, pixels.page.1);
        let unclipped = GraphicsState::default();
        for clip in &self.now.clips {
            renderer.clip_path(&clip.path, &unclipped, clip.even_odd);
        }
        paint(&mut renderer);
        let (mut canvas, warnings) = renderer.finish();
        for warning in warnings {
            self.warn(SvgWarning::Render(warning));
        }
        for pixel in canvas.data.chunks_exact_mut(4) {
            let (r, g, b) = self.toned((pixel[0], pixel[1], pixel[2]));
            pixel[..3].copy_from_slice(&[r, g, b]);
        }
        let Some(png) = png(canvas.width, canvas.height, canvas.stride, &canvas.data) else {
            return;
        };
        // The pixels' rectangle in SVG units, as the unit square's transform,
        // so a raster drawn again — the same `sh` four hundred times — is a
        // picture written once.
        let to_page = pixels.to_page;
        let Some(mut element) = self.picture(&png, None, &to_page, "") else {
            return;
        };
        element.push('\n');
        if self.draw(&element, 0, path_bounds(&UNIT_SQUARE, &to_page)) {
            self.warn(SvgWarning::Rasterised {
                what,
                name: String::from_utf8_lossy(name).into_owned(),
            });
        }
    }

    /// A decoded image on the unit square of `state.ctm`.
    fn image(&mut self, image: &DecodedImage, state: &GraphicsState) {
        if self.spent {
            return;
        }
        let (w, h) = (image.width, image.height);
        let pixels = (w as usize).saturating_mul(h as usize);
        let held = match &image.two_colour {
            Some(two) => two.samples.len(),
            None => image.rgb.len() / 3,
        };
        if pixels == 0 || held < pixels {
            return;
        }
        let mut rgba = Vec::with_capacity(pixels.saturating_mul(4));
        let mut put = |[r, g, b]: [u8; 3], alpha: u8| {
            let (r, g, b) = self.toned((r, g, b));
            rgba.extend_from_slice(&[r, g, b, alpha]);
        };
        let tint = [state.fill_color.r, state.fill_color.g, state.fill_color.b];
        if let Some(two) = &image.two_colour {
            // A bilevel image is held as its two colours; its PNG is the image
            // expanded to them, a sample at a time, each with its own alpha.
            for &sample in two.samples.iter().take(pixels) {
                let [r, g, b, alpha] = two.colours[usize::from(sample != 0)];
                put(if image.stencil { tint } else { [r, g, b] }, alpha);
            }
        } else {
            for index in 0..pixels {
                let alpha = if image.alpha.is_empty() {
                    255
                } else {
                    image.alpha.get(index).copied().unwrap_or(255)
                };
                let own = image.rgb.get(index * 3..index * 3 + 3);
                let own = own.map_or([0; 3], |rgb| [rgb[0], rgb[1], rgb[2]]);
                put(if image.stencil { tint } else { own }, alpha);
            }
        }
        let Some(png) = png(w, h, w as usize * 4, &rgba) else {
            return;
        };
        // SVG's image runs its first row at the top of the rectangle; PDF's
        // unit square runs it at `y = 1` (8.9.5.2). The flip maps one onto the
        // other before the image's own transform.
        let flip = Matrix {
            a: 1.0,
            b: 0.0,
            c: 0.0,
            d: -1.0,
            e: 0.0,
            f: 1.0,
        };
        let to_page = flip.then(&state.ctm).then(&self.base);
        if !to_page.is_finite() {
            return;
        }
        let rendering = if image.interpolate {
            "optimizeQuality"
        } else {
            "optimizeSpeed"
        };
        let mut opacity = String::new();
        push_opacity(&mut opacity, "opacity", state.fill_alpha);
        let Some(element) = self.picture(&png, Some(rendering), &to_page, &opacity) else {
            return;
        };
        // Not `clip-path` on the `<image>` (or the `<use>`) itself: SVG 1.1
        // §14.3.5 reads a `userSpaceOnUse` clip in the user space of the
        // element that names it, and an element's own `transform` is part of
        // that space — so the page-space clip would be carried through the
        // unit square's transform with the picture. A `<g>` with no transform
        // names it in page space instead.
        let clip = self.clip_attr();
        let element = if clip.is_empty() {
            format!("{element}\n")
        } else {
            format!("<g{clip}>{element}</g>\n")
        };
        self.draw(&element, 0, path_bounds(&UNIT_SQUARE, &to_page));
    }

    /// The grey rectangle the renderer draws for an image it could not read.
    fn placeholder(&mut self, state: &GraphicsState) {
        let to_page = state.ctm.then(&self.base);
        let d = path_data(&UNIT_SQUARE, &to_page);
        if d.is_empty() {
            return;
        }
        let grey = colour_bytes(self.toned((0xBF, 0xBF, 0xBF)));
        let mut element = format!("<path d=\"{d}\" fill=\"{grey}\"");
        push_opacity(&mut element, "fill-opacity", state.fill_alpha);
        element.push_str(&self.clip_attr());
        element.push_str("/>\n");
        let bounds = path_bounds(&UNIT_SQUARE, &to_page);
        self.draw(&element, UNIT_SQUARE.len(), bounds);
    }
}

/// 8.4.3.2's thinnest line, at the renderer's own thinnest at scale 1.
const THINNEST: f64 = 0.8;

/// The square an image is drawn into, in the user space of its draw (8.9.5.2).
const UNIT_SQUARE: [PathSegment; 5] = [
    PathSegment::MoveTo { x: 0.0, y: 0.0 },
    PathSegment::LineTo { x: 1.0, y: 0.0 },
    PathSegment::LineTo { x: 1.0, y: 1.0 },
    PathSegment::LineTo { x: 0.0, y: 1.0 },
    PathSegment::Close,
];

impl Device for Writer<'_> {
    fn show_glyph(&mut self, glyph: &Glyph, state: &GraphicsState) {
        if let Some(kept) = self.kept() {
            return kept.show_glyph(glyph, state);
        }
        let mode = state.text.render_mode;
        if matches!(mode, TextRenderMode::Invisible) || (!mode.paints() && !mode.clips()) {
            return;
        }
        // In a hidden layer it paints nothing, and clips as it would in one that
        // is shown (8.11.3.2).
        if self.now.hidden > 0 && !mode.clips() {
            return;
        }
        if mode.clips() {
            self.now.text_clips.gathered().is_asked = true;
        }
        let Some(outline) = self.glyphs.outline(glyph.font_id, glyph.code) else {
            // As the renderer counts it: every glyph but one whose text is
            // known to be a space, which no face draws anything of. Text that
            // nothing maps may stand for anything.
            let space = !glyph.text.is_empty() && glyph.text.trim().is_empty();
            if !space {
                self.warn(SvgWarning::Render(RenderWarning::UnreadableFont));
            }
            return;
        };
        if outline.is_empty() || !glyph.transform.is_finite() {
            return;
        }
        let path = glyph_path(&outline, &glyph.transform);
        if mode.fills() && self.now.hidden == 0 {
            self.fill(&path, false, state);
        }
        if mode.strokes() && self.now.hidden == 0 {
            self.stroke(&path, state);
        }
        if mode.clips() {
            self.now.text_clips.gathered().path.extend(path);
        }
    }

    fn begin_text(&mut self) {
        if let Some(kept) = self.kept() {
            return kept.begin_text();
        }
        self.now.text_clips.begin();
    }

    fn end_text(&mut self) {
        if let Some(kept) = self.kept() {
            return kept.end_text();
        }
        let TextClip { path, is_asked } = self.now.text_clips.end();
        if !is_asked {
            return;
        }
        // 9.3.6: no glyph, so the clip is empty and clips everything away —
        // spec-correct, and named as the renderer names it.
        if path.is_empty() {
            self.warn(SvgWarning::Render(RenderWarning::EmptyTextClip));
        }
        self.add_clip(path, false);
    }

    fn fill_path(&mut self, path: &[PathSegment], state: &GraphicsState, even_odd: bool) {
        if let Some(kept) = self.kept() {
            return kept.fill_path(path, state, even_odd);
        }
        if self.now.hidden == 0 {
            self.fill(path, even_odd, state);
        }
    }

    fn stroke_path(&mut self, path: &[PathSegment], state: &GraphicsState) {
        if let Some(kept) = self.kept() {
            return kept.stroke_path(path, state);
        }
        if self.now.hidden == 0 {
            self.stroke(path, state);
        }
    }

    fn clip_path(&mut self, path: &[PathSegment], state: &GraphicsState, even_odd: bool) {
        if let Some(kept) = self.kept() {
            return kept.clip_path(path, state, even_odd);
        }
        // As the renderer answers: `W n` with no path its rasterizer would
        // build — none at all, or one whose every point is not finite —
        // installs no clip. A path of moves alone is a clip of no area, which
        // clips everything, and so is a text object that clips and shows no
        // glyph (`end_text`) — both written as a `<clipPath>` with nothing in
        // it. The finiteness is judged at this writer's scale, one point to a
        // unit; a render at a larger one can overflow a point this keeps,
        // within a factor of the scale of `f64::MAX`.
        if !survives(path, &self.base) {
            return;
        }
        self.add_clip(path.to_vec(), even_odd);
    }

    fn save_state(&mut self) {
        if let Some(kept) = self.kept() {
            return kept.save_state();
        }
        self.now.text_clips.save();
        self.now.save();
    }

    fn restore_state(&mut self) {
        if let Some(kept) = self.kept() {
            return kept.restore_state();
        }
        self.now.text_clips.restore();
        self.now.restore();
    }

    fn draw_image(&mut self, image: &ImageRef, state: &GraphicsState) {
        if let Some(kept) = self.kept() {
            return kept.draw_image(image, state);
        }
        if self.now.hidden > 0 {
            return;
        }
        self.note_blend(state.blend);
        // The renderer's answer and its words: `Ok(None)` is a name that is
        // not an image, reported under the name, and `Err` the codec. Its
        // colours convert as a render's draw of it does, in the image's own
        // `/Intent` or else the intent in force at the draw (8.6.5.8).
        let intent = state.stored_parameters().rendering_intent;
        let decoded = if image.inline {
            match self.glyphs.inline_image(
                &image.inline_dict,
                &image.inline_data,
                &ImageRequest::FULL,
                intent,
            ) {
                Ok(Some(decoded)) => Ok(decoded),
                Ok(None) => Err("inline".to_string()),
                Err(codec) => Err(codec),
            }
        } else {
            match self.glyphs.image(&image.name, &ImageRequest::FULL, intent) {
                Ok(Some(decoded)) => Ok(decoded),
                Ok(None) => Err(String::from_utf8_lossy(&image.name).into_owned()),
                Err(codec) => Err(codec),
            }
        };
        match decoded {
            Ok(decoded) => match &state.fill_pattern {
                Some(name) if decoded.stencil => self.stencil_fill(image, name, state),
                _ => self.image(&decoded, state),
            },
            Err(codec) => {
                self.warn(SvgWarning::Render(RenderWarning::UnsupportedImage {
                    codec,
                }));
                self.placeholder(state);
            }
        }
    }

    fn draw_shading(&mut self, name: &[u8], state: &GraphicsState) {
        if let Some(kept) = self.kept() {
            return kept.draw_shading(name, state);
        }
        if self.now.hidden > 0 {
            return;
        }
        self.note_blend(state.blend);
        let shading = match self.glyphs.shading(name) {
            Ok(Some(shading)) => shading,
            Ok(None) => return,
            Err(kind) => {
                self.warn(SvgWarning::Render(RenderWarning::UnsupportedShading {
                    kind,
                }));
                return;
            }
        };
        let to_page = state.ctm.then(&self.base);
        if let Some(gradient) = self.gradient(&shading, &to_page) {
            // 8.7.4.2: `sh` paints the whole clip, and the page where there
            // is none.
            let [x0, y0, x1, y1] = [0.0, 0.0, self.geometry.width, self.geometry.height];
            let mut element = format!(
                "<path d=\"M{} {}H{}V{}H{}Z\" fill=\"url(#g{gradient})\"",
                num(x0),
                num(y0),
                num(x1),
                num(y1),
                num(x0)
            );
            push_opacity(&mut element, "fill-opacity", state.fill_alpha);
            element.push_str(&self.clip_attr());
            element.push_str("/>\n");
            self.draw(&element, UNIT_SQUARE.len(), [x0, y0, x1, y1]);
            return;
        }
        let page = [0.0, 0.0, self.geometry.width, self.geometry.height];
        let shading = name.to_vec();
        let state = state.clone();
        self.rasterise(page, Rasterised::Shading, name, move |renderer| {
            renderer.draw_shading(&shading, &state);
        });
    }

    fn begin_marked_content(
        &mut self,
        tag: &[u8],
        visible: bool,
        hidden_layer: Option<&str>,
        props: Option<&MarkedProps>,
    ) {
        if let Some(kept) = self.kept() {
            return kept.begin_marked_content(tag, visible, hidden_layer, props);
        }
        if let Some(layer) = hidden_layer {
            self.warn(SvgWarning::Render(RenderWarning::HiddenOptionalContent {
                layer: layer.to_string(),
            }));
        }
        self.now.marked.push(!visible);
        if !visible {
            self.now.hidden = self.now.hidden.saturating_add(1);
        }
    }

    fn end_marked_content(&mut self) {
        if let Some(kept) = self.kept() {
            return kept.end_marked_content();
        }
        if self.now.marked.pop() == Some(true) {
            self.now.hidden = self.now.hidden.saturating_sub(1);
        }
    }

    fn begin_form(&mut self, id: u64, name: &[u8]) -> bool {
        if let Some(kept) = self.kept() {
            return kept.begin_form(id, name);
        }
        self.now.text_clips.enter();
        self.now.save();
        let nested = self.glyphs.form_resources(name);
        self.form_scopes
            .push(nested.map(|scope| std::mem::replace(&mut self.glyphs, Scope::Owned(scope))));
        self.form_names.push(name.to_vec());
        true
    }

    fn end_form(&mut self, id: u64) {
        if let Some(kept) = self.kept() {
            return kept.end_form(id);
        }
        self.now.text_clips.leave();
        self.form_names.pop();
        if let Some(Some(outer)) = self.form_scopes.pop() {
            self.glyphs = outer;
        }
        self.now.restore();
    }

    fn begin_type3_glyph(&mut self, font: u64) {
        if let Some(kept) = self.kept() {
            return kept.begin_type3_glyph(font);
        }
        // Table 121: the procedure's names are its font's own `/Resources`,
        // asked as the renderer asks.
        let nested = self.glyphs.object_resources(font);
        self.type3_scopes
            .push(nested.map(|scope| std::mem::replace(&mut self.glyphs, Scope::Owned(scope))));
    }

    fn end_type3_glyph(&mut self) {
        if let Some(kept) = self.kept() {
            return kept.end_type3_glyph();
        }
        if let Some(Some(outer)) = self.type3_scopes.pop() {
            self.glyphs = outer;
        }
    }

    fn begin_group(&mut self, group: Group, state: &GraphicsState) -> bool {
        if let Some(kept) = self.kept() {
            return kept.begin_group(group, state);
        }
        // As the renderer answers: a group inside hidden content paints
        // nothing, so there is nothing to wrap.
        if self.now.hidden > 0 {
            return false;
        }
        self.note_blend(state.blend);
        if group.knockout {
            // The interpreter offers a group as the form that carries it,
            // so the form most recently entered is this group's, and before
            // any an annotation's appearance is the group itself.
            let form = self.form_names.last();
            self.warn(match (form, self.annotation) {
                (None, Some(annotation)) => SvgWarning::AppearanceKnockoutRefused { annotation },
                (form, _) => SvgWarning::KnockoutRefused {
                    form: form
                        .map(|name| String::from_utf8_lossy(name).into_owned())
                        .unwrap_or_default(),
                },
            });
        }
        self.now.close_run();
        let mut element = String::from("<g");
        push_opacity(&mut element, "opacity", state.fill_alpha);
        // 11.6.6: the soft mask in force masks the group's result, and none is
        // in force inside it.
        if let Some(mask) = self.now.soft {
            let Some(id) = self.mask_id(mask) else {
                return false;
            };
            let _ = write!(element, " mask=\"url(#m{id})\"");
        }
        element.push_str(">\n");
        // Declined when the budget has no room, so no `end_group` arrives for
        // a `<g>` that was never opened. The closing tags are outside the
        // count for that reason: each answers an opening tag that was in it.
        if !self.put(&element) {
            return false;
        }
        let soft = self.now.soft.take();
        self.now.groups.push(soft);
        self.opened = self.opened.saturating_add(1);
        true
    }

    fn end_group(&mut self) {
        if let Some(kept) = self.kept() {
            return kept.end_group();
        }
        if let Some(soft) = self.now.groups.pop() {
            self.now.close_run();
            self.now.body.push_str("</g>\n");
            self.now.soft = soft;
        }
    }

    fn begin_soft_mask(
        &mut self,
        mask: &MaskGroup,
        bbox: &[PathSegment],
        state: &GraphicsState,
    ) -> bool {
        self.begin_mask(mask, bbox, state)
    }

    fn end_soft_mask(&mut self) {
        self.end_mask();
    }

    fn clear_soft_mask(&mut self) {
        if let Some(kept) = self.kept() {
            return kept.clear_soft_mask();
        }
        self.now.soft = None;
    }

    /// The interpreter passed groups over for the page's group budget: said
    /// as the renderer says it, with the `<g>`s this write opened.
    fn group_budget_spent(&mut self) {
        if let Some(kept) = self.kept() {
            return kept.group_budget_spent();
        }
        let opened = self.opened;
        self.warn(SvgWarning::Render(RenderWarning::GroupBudgetSpent {
            opened,
        }));
    }

    /// A nested stream that named itself was written once: said as the
    /// renderer says it.
    fn recursion_refused(&mut self) {
        if let Some(kept) = self.kept() {
            return kept.recursion_refused();
        }
        self.warn(SvgWarning::Render(RenderWarning::RecursiveContent));
    }

    /// The interpreter passed runs over for its nested-content budget: said
    /// as the renderer says it.
    fn nested_budget_spent(&mut self) {
        if let Some(kept) = self.kept() {
            return kept.nested_budget_spent();
        }
        self.warn(SvgWarning::Render(RenderWarning::NestedBudgetSpent));
    }

    /// The interpreter passed a stream over past its depth cap: said as the
    /// renderer says it.
    fn depth_refused(&mut self) {
        if let Some(kept) = self.kept() {
            return kept.depth_refused();
        }
        self.warn(SvgWarning::Render(RenderWarning::NestedTooDeep));
    }

    /// Yes once the budget is spent: nothing more would be written, so
    /// nothing more is worth replaying or interpreting.
    fn is_cancelled(&self) -> bool {
        self.spent
    }
}

impl Writer<'_> {
    /// Adds a clip — a path, or a text object's glyphs — to what is in force.
    fn add_clip(&mut self, path: Vec<PathSegment>, even_odd: bool) {
        if self.spent {
            return;
        }
        let id = self.id();
        let d = path_data(&path, &self.base);
        let bounds = path_bounds(&path, &self.base);
        let parent = self.clip_attr();
        let rule = if even_odd {
            " clip-rule=\"evenodd\""
        } else {
            ""
        };
        // Pushed whether or not the budget had room for it: a refusal spends
        // the budget, so nothing is written after it that could name the
        // missing `<clipPath>`, and the stack stays balanced against `Q`.
        self.define(&format!(
            "<clipPath id=\"c{id}\" clipPathUnits=\"userSpaceOnUse\"{parent}><path d=\"{d}\"{rule}/></clipPath>\n"
        ));
        self.now.clips.push(ClipEntry {
            id,
            path,
            even_odd,
            bounds,
        });
    }
}

/// A number as SVG writes it: rounded to four decimal places, trailing
/// zeros dropped, never `-0`, and `0` for anything not finite.
fn num(value: f64) -> String {
    if !value.is_finite() {
        return "0".to_string();
    }
    // Past 10^11 the fourth place is below an `f64`'s own precision, and the
    // product would overflow to infinity before it got there — which prints
    // as `inf`, a number no SVG reader parses. A whole number is exact there.
    let rounded = if value.abs() < 1e11 {
        (value * 10_000.0).round() / 10_000.0
    } else {
        value.round()
    };
    if rounded == 0.0 {
        return "0".to_string();
    }
    format!("{rounded}")
}

fn matrix_attr(m: &Matrix) -> String {
    format!(
        "matrix({} {} {} {} {} {})",
        num(m.a),
        num(m.b),
        num(m.c),
        num(m.d),
        num(m.e),
        num(m.f)
    )
}

fn colour_bytes((r, g, b): (u8, u8, u8)) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn push_opacity(element: &mut String, attribute: &str, alpha: f64) {
    let alpha = if alpha.is_finite() {
        alpha.clamp(0.0, 1.0)
    } else {
        1.0
    };
    if alpha < 1.0 {
        let _ = write!(element, " {attribute}=\"{}\"", num(alpha));
    }
}

/// Path data for `path` through `m`, or empty when it draws nothing.
///
/// **A segment with a point that is not finite is dropped**, which is what
/// the rasterizer's path builder does with the verb, so the picture is the
/// render's: a fill keeps the rest of its outline, and the next segment
/// carries on from the last point kept. Writing such a point as `0`, which
/// [`num`] would, made it a spurious corner at the origin. A path whose first
/// drawing segment has no move before it starts at the origin, where the
/// rasterizer's pen starts, because SVG path data must begin with one.
fn path_data(path: &[PathSegment], m: &Matrix) -> String {
    let mut out = String::new();
    let mut drew = false;
    let finite = |points: &[(f64, f64)]| points.iter().all(|(x, y)| x.is_finite() && y.is_finite());
    let start = |out: &mut String| {
        if out.is_empty() {
            out.push_str("M0 0");
        }
    };
    for segment in path {
        match *segment {
            PathSegment::MoveTo { x, y } => {
                let (x, y) = m.apply(x, y);
                if finite(&[(x, y)]) {
                    let _ = write!(out, "M{} {}", num(x), num(y));
                }
            }
            PathSegment::LineTo { x, y } => {
                let (x, y) = m.apply(x, y);
                if finite(&[(x, y)]) {
                    start(&mut out);
                    let _ = write!(out, "L{} {}", num(x), num(y));
                    drew = true;
                }
            }
            PathSegment::CurveTo {
                x1,
                y1,
                x2,
                y2,
                x3,
                y3,
            } => {
                let (x1, y1) = m.apply(x1, y1);
                let (x2, y2) = m.apply(x2, y2);
                let (x3, y3) = m.apply(x3, y3);
                if finite(&[(x1, y1), (x2, y2), (x3, y3)]) {
                    start(&mut out);
                    let _ = write!(
                        out,
                        "C{} {} {} {} {} {}",
                        num(x1),
                        num(y1),
                        num(x2),
                        num(y2),
                        num(x3),
                        num(y3)
                    );
                    drew = true;
                }
            }
            // A close with nothing open closes nothing, and SVG path data may
            // not begin with one.
            PathSegment::Close if !out.is_empty() => out.push('Z'),
            PathSegment::Close => {}
        }
    }
    if drew {
        out
    } else {
        String::new()
    }
}

/// `path` for a stroke with `cap`, its subpaths of no length as that has them
/// (8.5.3.2): under a round cap a line from the point to itself, which SVG
/// draws as a dot too, and under any other nothing, where SVG draws a square
/// under a square one. A move alone is no line, and SVG draws nothing of it.
fn with_dots(path: &[PathSegment], cap: LineCap) -> Cow<'_, [PathSegment]> {
    let is_dot = |subpath: &[PathSegment]| {
        let Some(&PathSegment::MoveTo { x, y }) = subpath.first() else {
            return false;
        };
        let is_there = |at: (f64, f64)| at == (x, y);
        subpath.iter().all(|segment| match *segment {
            PathSegment::MoveTo { x, y } | PathSegment::LineTo { x, y } => is_there((x, y)),
            PathSegment::CurveTo {
                x1,
                y1,
                x2,
                y2,
                x3,
                y3,
            } => is_there((x1, y1)) && is_there((x2, y2)) && is_there((x3, y3)),
            PathSegment::Close => true,
        })
    };
    let subpaths = || path.chunk_by(|_, next| !matches!(next, PathSegment::MoveTo { .. }));
    if !subpaths().any(is_dot) {
        return Cow::Borrowed(path);
    }
    let mut written = Vec::with_capacity(path.len());
    for subpath in subpaths() {
        match *subpath {
            [PathSegment::MoveTo { x, y }, _, ..] if is_dot(subpath) && cap == LineCap::Round => {
                written.extend([PathSegment::MoveTo { x, y }, PathSegment::LineTo { x, y }]);
            }
            _ if is_dot(subpath) => {}
            _ => written.extend_from_slice(subpath),
        }
    }
    Cow::Owned(written)
}

/// A stroke's dashes cut in user space and written as the pieces in page
/// space: a zero-width line's, under a map no one dash array can state.
///
/// `back` takes the page's points to user space, where 8.4.3.6 measures the
/// pattern, and `to_page` takes the pieces out to this writer's units; `k` is
/// `to_page`'s largest stretch, so flattening at a hundredth over it keeps
/// every chord within a hundredth of a point of its curve once mapped.
///
/// **The cutting stops once the path data passes `room`**, the bytes the
/// budget has left: the dash bound is per segment, so a short content stream
/// of long segments under a fine pattern is millions of pieces, and an
/// element longer than `room` is refused by [`Writer::put`] whatever else it
/// says. What comes back then is longer than `room` by at most one piece, so
/// the writer refuses it, says `Truncated` and stops, having held a budget's
/// worth of markup rather than every piece.
///
/// That bounds the *time* only while pieces keep coming, since this writer
/// has no cancel hook and the budget is asked once a piece. They do: a dash of
/// no length is a piece under a cap that draws it, and under a butt one
/// [`tinker_pdf_raster::dash`] takes it out before the walk, or says without
/// walking that a pattern of no other has none. So the steps between one piece
/// and the next are two, besides the segments a dash or a gap crosses, and
/// the budget stops the time with the markup.
fn dashed_pieces(
    path: &[PathSegment],
    back: &Matrix,
    to_page: &Matrix,
    state: &GraphicsState,
    k: f64,
    room: usize,
) -> String {
    let mut user = tinker_pdf_raster::Path::new();
    let at = |x: f64, y: f64| back.apply(x, y);
    for segment in path {
        match *segment {
            PathSegment::MoveTo { x, y } => {
                let (x, y) = at(x, y);
                user.move_to(x, y);
            }
            PathSegment::LineTo { x, y } => {
                let (x, y) = at(x, y);
                user.line_to(x, y);
            }
            PathSegment::CurveTo {
                x1,
                y1,
                x2,
                y2,
                x3,
                y3,
            } => {
                let (x1, y1) = at(x1, y1);
                let (x2, y2) = at(x2, y2);
                let (x3, y3) = at(x3, y3);
                user.curve_to(x1, y1, x2, y2, x3, y3);
            }
            PathSegment::Close => user.close(),
        }
    }
    let mut out = String::new();
    let (dashes, phase) = (&state.dashes, state.dash_phase);
    let cap = raster_cap(state.line_cap);
    tinker_pdf_raster::dash(&user, dashes, phase, cap, 0.01 / k, &mut |piece| {
        let mut verb = 'M';
        for point in piece {
            let (x, y) = to_page.apply(point.x, point.y);
            if x.is_finite() && y.is_finite() {
                let _ = write!(out, "{verb}{} {}", num(x), num(y));
                verb = 'L';
            }
        }
        out.len() <= room
    });
    out
}

/// `m`'s inverse, or `None` where it is not finite.
fn inverse(m: &Matrix) -> Option<Matrix> {
    let det = m.a * m.d - m.b * m.c;
    if !det.is_finite() || det == 0.0 {
        return None;
    }
    let inverse = Matrix {
        a: m.d / det,
        b: -m.b / det,
        c: -m.c / det,
        d: m.a / det,
        e: (m.c * m.f - m.d * m.e) / det,
        f: (m.b * m.e - m.a * m.f) / det,
    };
    inverse.is_finite().then_some(inverse)
}

/// A pen's `transform`: the linear part to twelve places, because it is a
/// shrink whose smaller stretch can be far below a ten-thousandth, which four
/// places would round to nothing; the translation in points, as [`num`]
/// writes every page coordinate.
fn pen_matrix_attr(m: &Matrix) -> String {
    let fine = |v: f64| {
        if !v.is_finite() {
            return "0".to_string();
        }
        let text = format!("{v:.12}");
        let text = text.trim_end_matches('0').trim_end_matches('.');
        if text == "-0" || text.is_empty() {
            "0".to_string()
        } else {
            text.to_string()
        }
    };
    format!(
        "matrix({} {} {} {} {} {})",
        fine(m.a),
        fine(m.b),
        fine(m.c),
        fine(m.d),
        num(m.e),
        num(m.f)
    )
}

/// Whether the rasterizer would build anything of `path` through `m`: a
/// segment whose points are all finite, or a close, which its path builder
/// keeps whatever came before it.
fn survives(path: &[PathSegment], m: &Matrix) -> bool {
    let finite = |x: f64, y: f64| {
        let (x, y) = m.apply(x, y);
        x.is_finite() && y.is_finite()
    };
    path.iter().any(|segment| match *segment {
        PathSegment::MoveTo { x, y } | PathSegment::LineTo { x, y } => finite(x, y),
        PathSegment::CurveTo {
            x1,
            y1,
            x2,
            y2,
            x3,
            y3,
        } => finite(x1, y1) && finite(x2, y2) && finite(x3, y3),
        PathSegment::Close => true,
    })
}

/// The bounding box of `path` through `m`, as `[x0, y0, x1, y1]`; empty (the
/// corners crossed) for a path with no finite point.
fn path_bounds(path: &[PathSegment], m: &Matrix) -> [f64; 4] {
    let mut bounds = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    let mut take = |x: f64, y: f64| {
        let (x, y) = m.apply(x, y);
        if x.is_finite() && y.is_finite() {
            bounds = [
                bounds[0].min(x),
                bounds[1].min(y),
                bounds[2].max(x),
                bounds[3].max(y),
            ];
        }
    };
    for segment in path {
        match *segment {
            PathSegment::MoveTo { x, y } | PathSegment::LineTo { x, y } => take(x, y),
            PathSegment::CurveTo {
                x1,
                y1,
                x2,
                y2,
                x3,
                y3,
            } => {
                // A Bézier stays inside its control polygon.
                take(x1, y1);
                take(x2, y2);
                take(x3, y3);
            }
            PathSegment::Close => {}
        }
    }
    bounds
}

/// A box widened by `by` on every side, or by nothing where that is no number.
fn reaching(bounds: [f64; 4], by: f64) -> [f64; 4] {
    let by = if by.is_finite() { by.abs() } else { 0.0 };
    [
        bounds[0] - by,
        bounds[1] - by,
        bounds[2] + by,
        bounds[3] + by,
    ]
}

/// A box widened by half a stroke's width, and a point more for its caps and
/// joins' reach and for rounding.
fn grow(bounds: [f64; 4], width: f64) -> [f64; 4] {
    let by = if width.is_finite() {
        width.abs() * 5.0 + 1.0
    } else {
        1.0
    };
    [
        bounds[0] - by,
        bounds[1] - by,
        bounds[2] + by,
        bounds[3] + by,
    ]
}

/// A glyph's outline as a path in PDF default space, its quadratics raised to
/// cubics exactly.
pub(crate) fn glyph_path(
    outline: &tinker_pdf_font::Outline,
    transform: &Matrix,
) -> Vec<PathSegment> {
    use tinker_pdf_font::Segment;
    let mut out = Vec::with_capacity(outline.segments.len());
    let (mut pen, mut start) = ((0.0, 0.0), (0.0, 0.0));
    for segment in outline.drawn() {
        match segment {
            Segment::MoveTo { x, y } => {
                pen = (x, y);
                start = pen;
                let (x, y) = transform.apply(x, y);
                out.push(PathSegment::MoveTo { x, y });
            }
            Segment::LineTo { x, y } => {
                pen = (x, y);
                let (x, y) = transform.apply(x, y);
                out.push(PathSegment::LineTo { x, y });
            }
            Segment::QuadTo { cx, cy, x, y } => {
                // The one cubic a quadratic is: each control two thirds of the
                // way from an end to the quadratic's control.
                let (c1x, c1y) = (
                    pen.0 + 2.0 / 3.0 * (cx - pen.0),
                    pen.1 + 2.0 / 3.0 * (cy - pen.1),
                );
                let (c2x, c2y) = (x + 2.0 / 3.0 * (cx - x), y + 2.0 / 3.0 * (cy - y));
                pen = (x, y);
                let (x1, y1) = transform.apply(c1x, c1y);
                let (x2, y2) = transform.apply(c2x, c2y);
                let (x3, y3) = transform.apply(x, y);
                out.push(PathSegment::CurveTo {
                    x1,
                    y1,
                    x2,
                    y2,
                    x3,
                    y3,
                });
            }
            Segment::CurveTo {
                c1x,
                c1y,
                c2x,
                c2y,
                x,
                y,
            } => {
                pen = (x, y);
                let (x1, y1) = transform.apply(c1x, c1y);
                let (x2, y2) = transform.apply(c2x, c2y);
                let (x3, y3) = transform.apply(x, y);
                out.push(PathSegment::CurveTo {
                    x1,
                    y1,
                    x2,
                    y2,
                    x3,
                    y3,
                });
            }
            Segment::Close => {
                pen = start;
                out.push(PathSegment::Close);
            }
        }
    }
    out
}

/// One gradient stop: its offset and its colour.
type Stop = (f64, (u8, u8, u8));

/// A gradient's stops, when one states `function` in `space` exactly: see
/// the module documentation for the conditions.
fn gradient_stops(space: &ColorSpace, function: &Function) -> Option<Vec<Stop>> {
    if !matches!(space, ColorSpace::DeviceRgb | ColorSpace::DeviceGray) || !linear(function) {
        return None;
    }
    let mut points = vec![0.0, 1.0];
    breakpoints(function, &mut points);
    points.retain(|t| t.is_finite() && (0.0..=1.0).contains(t));
    crate::sort::by(&mut points, f64::total_cmp);
    points.dedup();
    // Linear between breakpoints, so inside `[0, 1]` everywhere exactly when
    // it is at every breakpoint and on each side of one.
    let values = |t: f64| -> Option<(u8, u8, u8)> {
        let out = function.eval(&[t]);
        out.iter()
            .all(|v| v.is_finite() && (0.0..=1.0).contains(v))
            .then(|| space.to_rgb(&out))
    };
    const SIDE: f64 = 1e-9;
    let mut stops = Vec::with_capacity(points.len() + 2);
    for &t in &points {
        let at = values(t)?;
        let before = if t > 0.0 { values(t - SIDE)? } else { at };
        let after = if t < 1.0 { values(t + SIDE)? } else { at };
        if before != after {
            stops.push((t, before));
            stops.push((t, after));
        } else {
            stops.push((t, at));
        }
    }
    Some(stops)
}

/// Whether a function is linear between its breakpoints.
fn linear(function: &Function) -> bool {
    match function {
        Function::Exponential { n, .. } => *n == 1.0,
        Function::Stitching { functions, .. } | Function::Array(functions) => {
            !functions.is_empty() && functions.iter().all(linear)
        }
        _ => false,
    }
}

/// Where a piecewise-linear function may bend, in its own input space.
fn breakpoints(function: &Function, out: &mut Vec<f64>) {
    match function {
        Function::Exponential { domain, .. } => {
            out.push(domain.0);
            out.push(domain.1);
        }
        Function::Stitching {
            domain,
            functions,
            bounds,
            encode,
        } => {
            out.push(domain.0);
            out.push(domain.1);
            out.extend(bounds.iter().copied());
            for (index, piece) in functions.iter().enumerate() {
                let lo = if index == 0 {
                    domain.0
                } else {
                    bounds.get(index - 1).copied().unwrap_or(domain.1)
                };
                let hi = bounds.get(index).copied().unwrap_or(domain.1);
                let Some(&(e0, e1)) = encode.get(index) else {
                    continue;
                };
                if e1 == e0 || hi <= lo {
                    continue;
                }
                let mut inner = Vec::new();
                breakpoints(piece, &mut inner);
                for s in inner {
                    let t = lo + (s - e0) * (hi - lo) / (e1 - e0);
                    if t > lo && t < hi {
                        out.push(t);
                    }
                }
            }
        }
        Function::Array(functions) => {
            for piece in functions {
                breakpoints(piece, out);
            }
        }
        _ => {}
    }
}

pub(crate) fn blend_name(mode: BlendMode) -> &'static str {
    match mode {
        BlendMode::Normal => "Normal",
        BlendMode::Multiply => "Multiply",
        BlendMode::Screen => "Screen",
        BlendMode::Overlay => "Overlay",
        BlendMode::Darken => "Darken",
        BlendMode::Lighten => "Lighten",
        BlendMode::ColorDodge => "ColorDodge",
        BlendMode::ColorBurn => "ColorBurn",
        BlendMode::HardLight => "HardLight",
        BlendMode::SoftLight => "SoftLight",
        BlendMode::Difference => "Difference",
        BlendMode::Exclusion => "Exclusion",
        BlendMode::Hue => "Hue",
        BlendMode::Saturation => "Saturation",
        BlendMode::Color => "Color",
        BlendMode::Luminosity => "Luminosity",
    }
}

/// RGBA samples as a PNG.
fn png(width: u32, height: u32, stride: usize, data: &[u8]) -> Option<Vec<u8>> {
    use tinker_pdf_filters::{png_encode, PngColour, PngSource};
    png_encode(&PngSource {
        width,
        height,
        colour: PngColour::Rgba,
        stride,
        data,
    })
    .ok()
}

/// RFC 4648 §4's base64, padded, which is what a `data:` URI carries
/// (RFC 2397).
pub(crate) fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk.first().copied().unwrap_or(0),
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        let sextet = |shift: u32| char::from(ALPHABET[((n >> shift) & 0x3F) as usize]);
        out.push(sextet(18));
        out.push(sextet(12));
        out.push(if chunk.len() > 1 { sextet(6) } else { '=' });
        out.push(if chunk.len() > 2 { sextet(0) } else { '=' });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RFC 4648 §10's test vectors, every one.
    #[test]
    fn base64_is_rfc_4648_s_own() {
        for (plain, coded) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64(plain.as_bytes()), coded, "{plain:?}");
        }
    }

    /// **A two-colour image is written as its RGB expansion.**
    ///
    /// A bilevel image held as its two colours writes the markup — and so the
    /// PNG — the same samples expanded to RGB write, for four colour pairs,
    /// one with a transparent colour each way round, as an image and as a
    /// stencil in the fill colour, with and without `/Interpolate`. One
    /// holding fewer samples than its dimensions claim writes nothing, as an
    /// RGB image short of its samples writes nothing.
    #[test]
    fn a_two_colour_image_is_written_as_its_rgb_expansion() {
        use tinker_pdf_render::TwoColourSamples;

        let mut builder = tinker_pdf_cos::DocumentBuilder::new();
        builder.add_page(40.0, 30.0, |page| page.fill_rect(1.0, 1.0, 2.0, 2.0, 0.0));
        let doc = crate::subset::tests_support::written_support::authored(
            "a page the two-colour images are written on",
            builder.finish(),
        );
        let page = doc.page(0).expect("a page");
        let resources = PageResources::new(&page.doc, &page.inner, None);
        let write = |image: &DecodedImage, state: &GraphicsState| {
            let mut writer =
                Writer::new(&resources, Matrix::IDENTITY, &page, &SvgOptions::default());
            writer.image(image, state);
            (writer.defs, writer.now.body)
        };
        let state = GraphicsState {
            fill_color: tinker_pdf_content::Rgb {
                r: 200,
                g: 30,
                b: 90,
            },
            ctm: Matrix {
                a: 26.0,
                b: 0.0,
                c: 0.0,
                d: 18.0,
                e: 3.0,
                f: 4.0,
            },
            // The initial state's opaque fill: the derived default's alpha
            // of 0 writes every picture at `opacity="0"`.
            ..GraphicsState::new(Matrix::IDENTITY)
        };

        let (width, height) = (13u32, 9u32);
        let samples: Vec<u8> = (0..width * height)
            .map(|i| u8::from((i * 7 + i / 5) % 3 == 0))
            .collect();
        for colours in [
            [[0, 0, 0, 255], [255, 255, 255, 255]],
            [[31, 58, 147, 255], [242, 201, 76, 255]],
            [[0, 0, 0, 255], [0, 0, 0, 0]],
            [[0, 0, 0, 0], [250, 9, 128, 255]],
        ] {
            let mut rgb = Vec::new();
            let mut alpha = Vec::new();
            for &sample in &samples {
                let [r, g, b, a] = colours[usize::from(sample != 0)];
                rgb.extend_from_slice(&[r, g, b]);
                alpha.push(a);
            }
            for stencil in [false, true] {
                for interpolate in [false, true] {
                    let two = DecodedImage {
                        wide: None,
                        width,
                        height,
                        rgb: Vec::new(),
                        alpha: Vec::new(),
                        two_colour: Some(TwoColourSamples {
                            samples: samples.clone(),
                            colours,
                        }),
                        stencil,
                        interpolate,
                        reduced: None,
                        family: if stencil {
                            tinker_pdf_content::ColorFamily::Other
                        } else {
                            tinker_pdf_content::ColorFamily::Rgb
                        },
                        soft_masked: false,
                        window: None,
                        plates: None,
                    };
                    let expanded = DecodedImage {
                        wide: None,
                        width,
                        height,
                        rgb: rgb.clone(),
                        alpha: alpha.clone(),
                        two_colour: None,
                        stencil,
                        interpolate,
                        reduced: None,
                        family: if stencil {
                            tinker_pdf_content::ColorFamily::Other
                        } else {
                            tinker_pdf_content::ColorFamily::Rgb
                        },
                        soft_masked: false,
                        window: None,
                        plates: None,
                    };
                    let written = write(&two, &state);
                    // A PNG under `REUSE_AT` is written in place, in the
                    // body, and one at or over it defined once and used:
                    // either way the body draws the picture.
                    assert!(
                        written.1.contains("<image ") || written.1.contains("<use "),
                        "{colours:?}, stencil {stencil}: the picture is written"
                    );
                    assert_eq!(
                        written,
                        write(&expanded, &state),
                        "{colours:?}, stencil {stencil}, interpolate {interpolate}: \
                         the two forms write different pictures"
                    );
                }
            }
        }

        let short = DecodedImage {
            wide: None,
            width,
            height,
            rgb: Vec::new(),
            alpha: Vec::new(),
            two_colour: Some(TwoColourSamples {
                samples: samples[..samples.len() - 1].to_vec(),
                colours: [[0, 0, 0, 255], [255, 255, 255, 255]],
            }),
            stencil: false,
            interpolate: false,
            reduced: None,
            family: tinker_pdf_content::ColorFamily::Rgb,
            soft_masked: false,
            window: None,
            plates: None,
        };
        assert_eq!(
            write(&short, &state),
            (String::new(), String::new()),
            "a short image writes nothing"
        );
    }

    /// The caller's budget lowers the cap and never raises it — the half of
    /// `svg_output.rs`'s budget test that no page short of a quarter of a
    /// gigabyte of markup could show.
    #[test]
    fn a_budget_past_the_cap_is_the_cap() {
        let at = |max_bytes| {
            budget(&SvgOptions {
                max_bytes,
                ..SvgOptions::default()
            })
        };
        assert_eq!(at(usize::MAX), MAX_SVG_BYTES);
        assert_eq!(at(MAX_SVG_BYTES + 1), MAX_SVG_BYTES);
        assert_eq!(at(MAX_SVG_BYTES), MAX_SVG_BYTES);
        assert_eq!(at(4_096), 4_096);
        assert_eq!(at(0), 0);
        assert_eq!(budget(&SvgOptions::default()), MAX_SVG_BYTES);
    }

    #[test]
    fn numbers_are_four_places_and_never_negative_zero() {
        assert_eq!(num(1.0), "1");
        assert_eq!(num(-0.00001), "0");
        assert_eq!(num(12.345_67), "12.3457");
        assert_eq!(num(-3.5), "-3.5");
        assert_eq!(num(f64::NAN), "0");
        assert_eq!(num(612.0), "612");
        // Where four places would overflow the product, a whole number --
        // and never `inf`, which no reader parses.
        assert_eq!(num(1e305).len(), 306);
        assert!(num(-1e305).starts_with("-1000"));
        assert_eq!(num(123_456_789_012.7), "123456789013");
    }

    /// An exponential of `N` 1 is two stops; a stitch of two is three, and a
    /// discontinuity is two stops at one offset; `N` 2, CMYK, or a value
    /// outside `0..=1` is no gradient at all.
    #[test]
    fn a_gradient_is_written_only_where_it_is_exact() {
        let ramp = |c0: Vec<f64>, c1: Vec<f64>, n: f64| Function::Exponential {
            domain: (0.0, 1.0),
            c0,
            c1,
            n,
        };
        let rgb = ColorSpace::DeviceRgb;
        assert_eq!(
            gradient_stops(&rgb, &ramp(vec![1.0, 0.0, 0.0], vec![0.0, 0.0, 1.0], 1.0)),
            Some(vec![(0.0, (255, 0, 0)), (1.0, (0, 0, 255))])
        );
        assert_eq!(
            gradient_stops(&rgb, &ramp(vec![1.0, 0.0, 0.0], vec![0.0, 0.0, 1.0], 2.0)),
            None
        );
        assert_eq!(
            gradient_stops(
                &ColorSpace::DeviceCmyk,
                &ramp(vec![0.0; 4], vec![1.0; 4], 1.0)
            ),
            None
        );
        assert_eq!(
            gradient_stops(&rgb, &ramp(vec![-0.5, 0.0, 0.0], vec![1.0, 0.0, 0.0], 1.0)),
            None
        );
        let stitched = Function::Stitching {
            domain: (0.0, 1.0),
            functions: vec![
                ramp(vec![0.0, 0.0, 0.0], vec![1.0, 1.0, 1.0], 1.0),
                ramp(vec![0.0, 0.0, 1.0], vec![0.0, 1.0, 0.0], 1.0),
            ],
            bounds: vec![0.25],
            encode: vec![(0.0, 1.0), (0.0, 1.0)],
        };
        assert_eq!(
            gradient_stops(&rgb, &stitched),
            Some(vec![
                (0.0, (0, 0, 0)),
                (0.25, (255, 255, 255)),
                (0.25, (0, 0, 255)),
                (1.0, (0, 255, 0)),
            ])
        );
    }
}
