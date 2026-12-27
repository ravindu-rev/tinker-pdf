//! The images a page draws, with their samples as decoded and the colour
//! space they are in, behind [`Page::images`].
//!
//! Feature documentation: `docs/features/content-and-text.md`.
//!
//! # Why neither existing type is this one
//!
//! The renderer's `DecodedImage` is converted colour by the time it exists:
//! the colour conversion is the last step of the decode, so a CMYK scan, an
//! indexed palette and a spot-colour separation all arrive as three bytes a
//! pixel, or a one-bit image as its two converted colours, and the space they
//! were in is gone. The writer's `ImageData` is the other
//! direction — what a caller hands the builder — and carries no placement and
//! no reference. [`PageImage`] is the read side's own: the samples **before**
//! any conversion, the space they were written in, and where the page put
//! them.
//!
//! # One decode, not two
//!
//! The samples come from the same functions the renderer's decode calls —
//! `stream_samples`, `jpeg_samples`, `jpx_samples` and `inline_samples` in
//! `resources.rs`, each split out of the renderer's path for this — so a
//! filter chain, a fax's polarity or a JBIG2 inversion is one rule read in
//! one place. What the renderer does *after* them (`/Decode`, the colour
//! conversion, masks) is not done here: those are reported, not applied.
//!
//! # What is walked
//!
//! The page's content and every form XObject it draws, through the same
//! interpreter the renderer and the text extractor use, with a device that
//! follows form scopes the way the renderer's does; the cell of each tiling
//! pattern a fill, a stroke or a glyph paints with; and the group of each soft
//! mask a `gs` installs, which the interpreter runs at that `gs` once the
//! device accepts it (11.6.5.2); and after the content, the normal appearance
//! of each annotation a render with the default options draws, walked by the
//! code [`Page::render`] draws annotations with (`annots::draw`: the `/AS`
//! state, 12.5.5's fit onto `/Rect`, the appearance's own `/Resources`).
//! [`PageImage::paths`] says which drew each placement.
//!
//! # The space as stated and the space as painted
//!
//! A scope's `/DefaultGray`, `/DefaultRGB` and `/DefaultCMYK` (8.6.5.6) put a
//! space in for each device space an image states, and the renderer draws
//! the samples in it. [`PageImage::color_space`] stays the stated space and
//! [`PageImage::substituted_space`] says what was put in, read by the same
//! rules the renderer's painted reading follows, so an XObject one page draws
//! under a default and a form draws without one is two entries, one for each
//! space.
//!
//! # An image as a file
//!
//! [`Page::image_file`] and [`Page::image_files`] hand a listed image back as
//! a file a reader opens (`docs/design/image-files.md`): an image a codec
//! coded leaves as that codec's own file, the codec's input passed through —
//! read again for the file, an XObject's through
//! [`tinker_pdf_cos::CosDocument::stream_image_input`] and an inline image's
//! through the chain its listing ran, so the listing keeps no bytes for it —
//! a fax wrapped in a TIFF and a JBIG2 stream framed as a file with its
//! globals — and every other image leaves as a PNG of its samples at their
//! own depth, its palette, its profile and its soft mask carried and nothing
//! colour-converted. What the image's dictionary says that the file does not
//! is named beside it ([`NotCarried`]), never dropped in silence.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use tinker_pdf_content::{
    interpret, Device, FontSource, Glyph, GraphicsState, ImageRef, MarkedProps, MaskGroup, Matrix,
    PathSegment,
};
use tinker_pdf_cos::{Dict, ObjRef};
use tinker_pdf_filters::PictureShown;

use crate::annots::{self, AppearanceDevice};
use crate::resources::{Operation, PageResources};
use crate::stats::{Stats, Work};
use crate::Page;

/// One image a page draws (8.9), with its samples and the space they are in.
///
/// **The samples are not converted.** They are the image's samples as its
/// filters leave them: rows from the top, each row padded to a whole byte,
/// [`Self::components`] values a pixel interleaved, [`Self::bits_per_component`]
/// bits a value, sixteen-bit values big-endian — 8.9.3's layout, which is the
/// layout the stream itself has once decoded. `/Decode` is carried in
/// [`Self::decode`] and not applied, and no colour space has been evaluated.
///
/// Three codecs describe themselves rather than the dictionary, and their
/// samples are what the decoder produces, as [`Self::codec`] says:
///
/// - **`/DCTDecode`**: eight bits a component, the frame's own components
///   with the colour transform its marker or `/ColorTransform` states undone
///   (Table 13) — YCbCr turned into RGB, YCCK into CMYK — and nothing else: a
///   CMYK sample is as it is coded, and [`Self::decode`] says which end of it
///   is ink;
/// - **`/JPXDecode`**: the codestream's own components at its own precision,
///   8 or 16 bits (8.9.5.4 makes `/BitsPerComponent` meaningless here), an
///   opacity channel the file carried kept apart in [`Self::opacity`] and
///   colour a premultiplied channel multiplied listed as decoded;
/// - **`/CCITTFaxDecode` and `/JBIG2Decode`**: one bit a pixel whatever the
///   dictionary said, in PDF's polarity (0 is black under `/DeviceGray`),
///   which for JBIG2 is the inverse of T.88's own.
///
/// A stream shorter than its geometry needs is reported as it is — the
/// samples are then fewer than `width × height` asks for — and one longer is
/// cut to the geometry. An image that could not be decoded at all is still
/// listed, with no samples and [`Self::refused`] saying why (ruling 2); one
/// that decoded only with a leniency says which in [`Self::warnings`]
/// (ruling 10).
///
/// What there is to say of each picture on a page:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, ImageData};
/// use tinker_pdf::{ImageSpace, PageImage, SampleCodec};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_image(
/// #     b"Im",
/// #     &ImageData::Rgb8 { width: 2, height: 1, data: &[255, 0, 0, 0, 0, 255] },
/// # );
/// # builder.add_page(200.0, 100.0, |page| page.image(b"Im", 20.0, 20.0, 60.0, 30.0));
/// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
/// let image: PageImage = page.images().remove(0);
/// assert_eq!((image.width, image.height, image.codec), (2, 1, SampleCodec::Stream));
/// assert_eq!(image.sample_space(), Some(&ImageSpace::DeviceRgb));
/// assert_eq!(image.samples, [255, 0, 0, 0, 0, 255]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct PageImage {
    /// The image XObject's reference, or `None` for an inline image (8.9.7).
    pub reference: Option<ObjRef>,
    /// The resource name the page first drew it under, or empty for an
    /// inline image and for a mask.
    pub name: Vec<u8>,
    /// Width in samples.
    pub width: u32,
    /// Height in samples.
    pub height: u32,
    /// Bits a value in [`Self::samples`]: 1, 2, 4, 8 or 16.
    pub bits_per_component: u8,
    /// Values a pixel in [`Self::samples`].
    pub components: u8,
    /// The colour space, as the image states it — `None` for a stencil mask
    /// (8.9.6.2), which has none, and for a JPEG 2000 image whose dictionary
    /// leaves the space to the codestream (8.9.5.4). Where the drawing's
    /// scope puts a default space in for a device space in it,
    /// [`Self::substituted_space`] says what the samples are drawn in.
    pub color_space: Option<ImageSpace>,
    /// The stated space with each device space in it that the drawing's
    /// scope remaps (8.6.5.6) replaced by the scope's default, described as
    /// any space is: an image in `[/Indexed /DeviceRGB …]` under a
    /// `/DefaultRGB [/ICCBased …]` is `Indexed` over that profile. `None`
    /// where nothing was replaced — a scope with no default, an image in no
    /// device space, a refused default, a stencil, a mask and a soft mask —
    /// so a page with no default lists exactly what it lists without one.
    /// [`Self::sample_space`] answers whichever the samples are in.
    pub substituted_space: Option<ImageSpace>,
    /// `/Decode` as written, one `(min, max)` a component, or empty when the
    /// dictionary has none (8.9.5.2). Not applied to the samples.
    pub decode: Vec<(f64, f64)>,
    /// Whether this is a stencil mask, `/ImageMask true` (8.9.6.2): one bit a
    /// pixel, painted in the fill colour where the sample is 0.
    pub stencil: bool,
    /// The samples, laid out as the type's documentation says.
    pub samples: Vec<u8>,
    /// Which decoder produced the samples.
    pub codec: SampleCodec,
    /// `/Mask`: a colour-key range per component (8.9.6.4) or a stencil mask
    /// image (8.9.6.3).
    pub mask: Option<ImageMask>,
    /// `/SMask`: the soft mask image whose samples are this one's opacity
    /// (11.6.5.3).
    pub soft_mask: Option<Box<PageImage>>,
    /// A JPEG 2000 image's own opacity channel, where its codestream's `cdef`
    /// box types one (T.800 I.5.3.6), as the decoder produced it beside
    /// [`Self::samples`] and with what `/SMaskInData` says of it (8.9.5.4);
    /// `None` for every other image and for a codestream with none. Listed
    /// whatever `/SMaskInData` says: what the channel is *for* is the
    /// dictionary's rule, which the page applies and this reports.
    pub opacity: Option<ImageOpacity>,
    /// Where the page draws it: the current transformation matrix at each
    /// `Do` or `BI`, as `[a b c d e f]`, mapping the image's unit square into
    /// the page's default user space (8.9.5.2). One entry per drawing, in
    /// content order, so an image drawn twice is listed once with two.
    pub placements: Vec<[f64; 6]>,
    /// What drew each of [`Self::placements`], one each, in the same order:
    /// the page's content, the cell of a tiling pattern the page paints
    /// with, whose placement is the origin cell's, the group of a soft mask a
    /// `gs` installs, or an annotation's normal appearance. Empty for a mask.
    pub paths: Vec<ImagePath>,
    /// The marked-content sequence each of [`Self::placements`] is drawn in,
    /// one each, in the same order (14.7.4.2): the innermost open at its `Do`
    /// or `BI` with an `/MCID`, as the content stream it is numbered in — 0
    /// for the page's own, and a form XObject's reference packed as
    /// [`crate::TextChar::stream`] packs one — and the `/MCID`. It is what a
    /// structure element names the drawing by. `None` for a drawing in no
    /// such sequence and for one an annotation's appearance makes, which
    /// numbers its sequences for itself; a pattern's cell is in the sequence
    /// it is painted in. Empty for a mask.
    pub sequences: Vec<Option<(u64, u32)>>,
    /// Whether each of [`Self::placements`] is drawn in an `/Artifact` scope
    /// (14.8.2.2), one each, in the same order: a drawing that is no part of
    /// what the page says. Empty for a mask.
    pub artifacts: Vec<bool>,
    /// Whether each of [`Self::placements`] is one the page shows as an image,
    /// one each, in the same order: not one a layer hides (8.11.3.2), nor one
    /// a Type 3 glyph's procedure draws, the ink of a character the page's
    /// text has. Empty for a mask.
    pub(crate) shown: Vec<bool>,
    /// Each of [`Self::placements`]' effective resolution, one each, in the
    /// same order: samples an inch along the image's own `x` and `y` axes,
    /// [`Self::width`] over the length of the placement's `x` axis in inches
    /// and [`Self::height`] over its `y` axis's. The placement draws the unit
    /// square through `[a b c d e f]` (8.9.5.2), so its axes are `√(a² + b²)`
    /// and `√(c² + d²)` units of default user space long — a square root of a
    /// sum of squares, not `hypot` (ruling 4) — and a unit is the page's
    /// `/UserUnit` seventy-seconds of an inch (7.7.3.3), so a turned, skewed
    /// or mirrored placement is measured along the image's own axes, which is
    /// a sample's size on the paper. `None` for a placement whose axis is
    /// degenerate or whose numbers are not finite. Empty for a mask.
    pub resolutions: Vec<Option<(f64, f64)>>,
    /// What the image's own coded file says of how it is shown, by
    /// [`picture_shown`](crate::picture_shown): a JPEG's Exif and JFIF
    /// segments, which a `/DCTDecode` stream keeps, and nothing for any other
    /// codec. A page does not act on it: it draws the samples as they are
    /// stored (8.9.5.2), as large as [`Self::placements`] has them, and
    /// [`Self::resolutions`] is what comes of that.
    pub stated: PictureShown,
    /// Why the samples could not be decoded, when they could not.
    pub refused: Option<String>,
    /// What the decoder tolerated to produce [`Self::samples`] — a fax row
    /// that did not decode and was replicated from the one above, a JBIG2
    /// segment skipped, a JPEG or a JPEG 2000 codestream cut short, a Flate
    /// stream cut short before the samples or the codec — each named as
    /// [`crate::RenderWarning::DamagedImage`]'s `reason` names it when the
    /// page is rendered, and each once. Empty for a clean decode (ruling 10):
    /// an image decoded with a leniency is listed with its samples, and this
    /// is what tells it from one that needed none. A mask's own warnings are
    /// on the mask. After them, why a default the image's scope refused for a
    /// device space it is drawn in was refused, as
    /// [`crate::RenderWarning::RepairedColorSpace`]'s `reason` names it
    /// (`DefaultSpaceFamily`, `DefaultSpaceComponents`,
    /// `DefaultSpaceUnreadable`): the samples are then in the device space.
    pub warnings: Vec<String>,
}

/// One drawing of an image, as it is put on the image's entry.
struct Drawing {
    placement: [f64; 6],
    path: ImagePath,
    marked: Marked,
}

/// The marked content open where something is drawn (14.6).
#[derive(Clone, Copy, Default)]
struct Marked {
    /// [`PageImage::sequences`]'s.
    sequence: Option<(u64, u32)>,
    /// Whether an `/Artifact` scope is open.
    artifact: bool,
    /// Whether a scope that hides what it holds is.
    hidden: bool,
}

impl PageImage {
    /// Adds a drawing of it.
    fn draw(&mut self, drawing: Drawing) {
        self.placements.push(drawing.placement);
        self.paths.push(drawing.path);
        self.sequences.push(drawing.marked.sequence);
        self.artifacts.push(drawing.marked.artifact);
        self.shown.push(!drawing.marked.hidden);
    }

    /// The space the samples are drawn in: [`Self::substituted_space`] where
    /// the drawing's scope put a default in, [`Self::color_space`]
    /// otherwise.
    #[must_use]
    pub fn sample_space(&self) -> Option<&ImageSpace> {
        self.substituted_space
            .as_ref()
            .or(self.color_space.as_ref())
    }
}

/// A JPEG 2000 image's own opacity channel (8.9.5.4), as its codestream
/// carries it: [`PageImage::opacity`].
///
/// The channel is the decoder's, one sample a pixel in the layout of
/// [`PageImage::samples`] — rows from the top, at the image's
/// [`PageImage::bits_per_component`], sixteen-bit values big-endian — and
/// nothing has been done with it: the colour samples are not divided by it
/// where `cdef` says they were multiplied, as `/Decode` is not applied to
/// them, and it is not applied as a mask. [`ImageOpacity::premultiplied`] and
/// [`ImageOpacity::smask_in_data`] say what a reader does with it.
///
/// Whether a picture brings its own transparency, for a program that has to keep it:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, ImageData};
/// use tinker_pdf::ImageOpacity;
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_image(b"Im", &ImageData::Gray8 { width: 1, height: 1, data: &[90] });
/// # builder.add_page(200.0, 100.0, |page| page.image(b"Im", 20.0, 20.0, 60.0, 30.0));
/// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
/// let is_clear = |opacity: &ImageOpacity| opacity.samples.iter().any(|&sample| sample < 255);
/// let image = page.images().remove(0);
/// assert!(!image.opacity.as_ref().is_some_and(is_clear), "only a JPEG 2000 image can");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ImageOpacity {
    /// One sample a pixel, as the decoder produced it.
    pub samples: Vec<u8>,
    /// Whether `cdef` typed the channel 2 rather than 1 (T.800 I.5.3.6): the
    /// codestream's colour has already been multiplied by it, and
    /// [`PageImage::samples`] holds that colour as decoded.
    pub premultiplied: bool,
    /// `/SMaskInData` as the image's dictionary writes it (Table 89), or
    /// `None` where it writes none, as an integer: 0, its default, has the
    /// page ignore the channel, 1 draw with it as the image's soft mask, and
    /// 2 draw with it after dividing the colour by it.
    pub smask_in_data: Option<i64>,
}

/// What drew a placement of a [`PageImage`] ([`PageImage::paths`]).
///
/// Which of a page's pictures are its own, and which were put on it with a note:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, ImageData};
/// use tinker_pdf::ImagePath;
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_image(b"Im", &ImageData::Gray8 { width: 1, height: 1, data: &[90] });
/// # builder.add_page(200.0, 100.0, |page| page.image(b"Im", 20.0, 20.0, 60.0, 30.0));
/// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
/// let images = page.images();
/// let own = images.iter().filter(|image| image.paths.contains(&ImagePath::Content));
/// assert_eq!(own.count(), 1);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum ImagePath {
    /// The page's content: its stream, a form it runs, or a Type 3 glyph's
    /// procedure. The placement is where it is drawn.
    Content,
    /// The cell of a tiling pattern (8.7.3) that a fill, a stroke or a glyph
    /// on the page paints with. The placement is the cell's at the pattern
    /// space's origin, in default user space, and the pattern repeats it
    /// `xstep` across and `ystep` up in pattern space, through the pattern's
    /// `/Matrix`; how many cells the painted area shows is the renderer's
    /// business, not the list's.
    TilingCell {
        /// The pattern's stream.
        pattern: ObjRef,
        /// `/XStep`.
        xstep: f64,
        /// `/YStep`.
        ystep: f64,
    },
    /// The group of a soft mask (11.6.5) that a `gs` on the page installs:
    /// the transparency group XObject its `/SMask` dictionary's `/G` names,
    /// which the interpreter runs at that `gs` (11.6.5.2). The placement is
    /// where the group draws the image there — its `cm` onto `/G`'s
    /// `/Matrix` onto the CTM at the `gs` — in default user space; the mask
    /// it makes shapes what the page paints after, and the image is not
    /// painted itself.
    SoftMask {
        /// The group's stream, `/G`.
        group: ObjRef,
    },
    /// The normal appearance of an annotation (12.5.5), drawn after the
    /// page's content as [`Page::render`] draws it with the default options:
    /// the stream `/AS` selects, fitted onto `/Rect` by 12.5.5's algorithm,
    /// its names resolved in its own `/Resources`. The placement is where the
    /// appearance draws the image, in default user space. An annotation the
    /// render does not draw — its flags (12.5.3), a pop-up, a reply, its `/OC` under
    /// the default configuration, no normal appearance — draws nothing here.
    Annotation {
        /// Its position in the page's `/Annots`, as
        /// [`Page::render_annotation`] counts it.
        index: usize,
    },
}

/// Which decoder produced a [`PageImage`]'s samples.
///
/// Which pictures of a page were scanned as a fax is, and can be read by a program for that:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, ImageData};
/// use tinker_pdf::SampleCodec;
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_image(b"Im", &ImageData::Gray8 { width: 1, height: 1, data: &[90] });
/// # builder.add_page(200.0, 100.0, |page| page.image(b"Im", 20.0, 20.0, 60.0, 30.0));
/// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
/// let is_a_scan =
///     |codec: SampleCodec| matches!(codec, SampleCodec::CcittFax | SampleCodec::Jbig2);
/// assert_eq!(page.images().iter().filter(|image| is_a_scan(image.codec)).count(), 0);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SampleCodec {
    /// The stream's filters, whatever they were, produced the samples
    /// directly — flate, LZW, run-length, ASCII, or none.
    Stream,
    /// `/DCTDecode` (7.4.8).
    Dct,
    /// `/JPXDecode` (7.4.9).
    Jpx,
    /// `/CCITTFaxDecode` (7.4.6).
    CcittFax,
    /// `/JBIG2Decode` (7.4.7).
    Jbig2,
}

/// A colour space as an image states it (8.6), with what an extractor needs
/// to interpret its samples — the names, the profile, the palette — and
/// nothing evaluated.
///
/// What a sample of a picture is, for a program that writes pictures of its own:
///
/// ```
/// use tinker_pdf::ImageSpace;
///
/// let told = |space: &ImageSpace| match space {
///     ImageSpace::Indexed { base, .. } => {
///         format!("one of a palette, of {:?} values", base.components())
///     }
///     ImageSpace::Separation { colorant, .. } => String::from_utf8_lossy(colorant).into_owned(),
///     other => format!("{:?} values", other.components()),
/// };
/// let base = Box::new(ImageSpace::DeviceRgb);
/// let palette = ImageSpace::Indexed { base, high: 1, lookup: vec![255, 255, 255, 200, 30, 30] };
/// assert_eq!(told(&palette), "one of a palette, of Some(3) values");
/// assert_eq!(palette.components(), Some(1));
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum ImageSpace {
    /// `/DeviceGray`.
    DeviceGray,
    /// `/DeviceRGB`.
    DeviceRgb,
    /// `/DeviceCMYK`.
    DeviceCmyk,
    /// `[/CalGray << ... >>]` (8.6.5.2).
    CalGray {
        /// `/WhitePoint`.
        white: [f64; 3],
        /// `/Gamma`.
        gamma: f64,
    },
    /// `[/CalRGB << ... >>]` (8.6.5.3).
    CalRgb {
        /// `/WhitePoint`.
        white: [f64; 3],
        /// `/Gamma`, one per component.
        gamma: [f64; 3],
        /// `/Matrix`, as Table 64 writes it, column by column.
        matrix: [f64; 9],
    },
    /// `[/Lab << ... >>]` (8.6.5.4).
    Lab {
        /// `/WhitePoint`.
        white: [f64; 3],
        /// `/Range`: `[amin amax bmin bmax]`.
        range: [f64; 4],
    },
    /// `[/ICCBased stream]` (8.6.5.5): the profile's bytes, as embedded.
    Icc {
        /// `/N`.
        components: u8,
        /// The profile, decoded from its stream; empty when the stream would
        /// not decode.
        profile: Vec<u8>,
        /// `/Alternate`, when the stream names one.
        alternate: Option<Box<ImageSpace>>,
    },
    /// `[/Indexed base hival lookup]` (8.6.6.3): each sample an index into
    /// `lookup`, which holds `base`'s components for each of `high + 1`
    /// entries.
    Indexed {
        /// The space the table's entries are in.
        base: Box<ImageSpace>,
        /// `hival`, the largest index.
        high: u8,
        /// The table, as stored.
        lookup: Vec<u8>,
    },
    /// `[/Separation name alternate tint]` (8.6.6.4): each sample one tint of
    /// the named colorant.
    Separation {
        /// The colorant's name.
        colorant: Vec<u8>,
        /// The space the tint transform maps into.
        alternate: Box<ImageSpace>,
    },
    /// `[/DeviceN [names] alternate tint ...]` (8.6.6.5): each sample one tint
    /// per colorant, in this order.
    DeviceN {
        /// The colorants' names.
        colorants: Vec<Vec<u8>>,
        /// The space the tint transform maps into.
        alternate: Box<ImageSpace>,
    },
    /// A space this reader could not describe: the family name as written,
    /// or empty when there was not even a name.
    Unreadable {
        /// The name the space was given.
        family: Vec<u8>,
    },
}

impl ImageSpace {
    /// Colour components a sample of this space has, where the space says.
    ///
    /// One for `/Indexed`, whose sample is an index whatever its base.
    #[must_use]
    pub fn components(&self) -> Option<u8> {
        match self {
            ImageSpace::DeviceGray
            | ImageSpace::CalGray { .. }
            | ImageSpace::Indexed { .. }
            | ImageSpace::Separation { .. } => Some(1),
            ImageSpace::DeviceRgb | ImageSpace::CalRgb { .. } | ImageSpace::Lab { .. } => Some(3),
            ImageSpace::DeviceCmyk => Some(4),
            ImageSpace::Icc { components, .. } => Some(*components),
            ImageSpace::DeviceN { colorants, .. } => u8::try_from(colorants.len()).ok(),
            ImageSpace::Unreadable { .. } => None,
        }
    }
}

/// An image's `/Mask` (8.9.6).
///
/// A picture whose white is to be left out, by the colour that its document says is not drawn:
///
/// ```
/// # use tinker_pdf::{CompressedImage, Document, DocumentBuilder, ImageColorSpace};
/// # use tinker_pdf::ImageData;
/// use tinker_pdf::ImageMask;
///
/// # let mut builder = DocumentBuilder::new();
/// # let image = CompressedImage {
/// #     width: 2,
/// #     height: 1,
/// #     bits_per_component: 8,
/// #     color_space: ImageColorSpace::DeviceGray,
/// #     filter: None,
/// #     data: &[90, 255],
/// #     color_key_mask: Some(&[(255, 255)]),
/// #     soft_mask: None,
/// # };
/// # builder.add_image(b"Im", &ImageData::Compressed(image));
/// # builder.add_page(200.0, 100.0, |page| page.image(b"Im", 20.0, 20.0, 60.0, 30.0));
/// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
/// let image = page.images().remove(0);
/// let Some(ImageMask::ColorKey(ranges)) = &image.mask else {
///     return Err("all of it is drawn".into());
/// };
/// let clear = image.samples.iter().map(|&sample| u32::from(sample));
/// let clear = clear.filter(|sample| (ranges[0].0..=ranges[0].1).contains(sample));
/// assert_eq!(clear.count(), 1);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum ImageMask {
    /// 8.9.6.4 colour-key masking: an inclusive `(min, max)` range of raw
    /// sample values per component. A pixel inside every range is not
    /// painted.
    ColorKey(Vec<(u32, u32)>),
    /// 8.9.6.3: a stencil mask image, painted where its samples are 0.
    Stencil(Box<PageImage>),
}

/// The device that collects images as the interpreter reaches them.
///
/// It keeps its own resource scope and swaps it at a form's `begin_form` and
/// `end_form`, as the renderer's device does, because an image named inside a
/// form is named in the form's `/Resources` and not the page's — at a soft
/// mask's `begin_soft_mask` and `end_soft_mask`, for its group's, and at an
/// annotation's appearance's `push_scope` and `pop_scope`, for its own.
struct Collector {
    scope: Arc<PageResources>,
    outer: Vec<Option<Arc<PageResources>>>,
    images: Vec<PageImage>,
    /// Where each XObject already listed sits in `images`, one entry for each
    /// space a scope drew it in, so one drawn twice in one space gains a
    /// placement rather than a second decode.
    listed: BTreeMap<ObjRef, Vec<usize>>,
    /// The tiling cells walked: each pattern's stream, and the scope its
    /// content named resources in — `None` for the pattern's own — held so
    /// that no other scope is ever taken for it. A cell is walked once for
    /// each, however often it is painted, and a cell that paints with its
    /// own pattern is not walked again (ruling 1).
    walked: Vec<(ObjRef, Option<Arc<PageResources>>)>,
    /// The tiling cells and soft masks' groups being run, innermost last:
    /// what an image drawn now was drawn by ([`ImagePath`]).
    paths: Vec<ImagePath>,
    /// What draws an image no cell or group being run draws: the content,
    /// and from the first annotation on, the annotation being drawn.
    base: ImagePath,
    /// Each marked-content scope open, innermost last, with what encloses it.
    marked: Vec<Marked>,
    /// Every drawing made and yet to be told a glyph's ink, as its entry's
    /// position in `images` and its own among the entry's placements.
    drawn: Vec<(usize, usize)>,
    /// How many of `drawn` there were at each `q` that is open.
    saved: Vec<usize>,
    /// How many there were at the `q` the last `Q` closed, where nothing has
    /// been drawn since: a Type 3 glyph is reported as the last thing its
    /// procedure's own bracket is followed by.
    closed: Option<usize>,
    /// Each inline image's dictionary and data, the bytes between `BI` and
    /// `ID` and between `ID` and `EI`, by its position in `images`: kept for
    /// a walk that hands images out as files, and `None` for a listing.
    inline: Option<Vec<InlineSource>>,
}

/// An inline image as its content stream wrote it, kept for its file.
struct InlineSource {
    /// Its position in the list.
    at: usize,
    /// The bytes between `BI` and `ID`.
    dict: Vec<u8>,
    /// The bytes between `ID` and `EI`.
    data: Vec<u8>,
}

#[cfg(test)]
thread_local! {
    /// How many tiling cells [`Collector::walk_cell`] has walked on this
    /// thread, for the test that holds it to once a cell.
    static CELL_WALKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl Collector {
    /// Walks the cell of the tiling pattern `name` selects in the current
    /// scope, painted under `state`, unless it has been walked in that scope
    /// already or the walk is as deep as a render nests patterns
    /// ([`crate::DrawingLimits::max_pattern_depth`]): its content interpreted
    /// from the cell at pattern space's origin — `/Matrix` onto the painting
    /// stream's pattern space, where the renderer anchors the lattice
    /// (8.7.2) — in the pattern's own `/Resources` or the painting scope
    /// (8.7.3.2), every image it draws placed by it.
    fn walk_cell(&mut self, name: &[u8], state: &GraphicsState) {
        let deep = self
            .paths
            .iter()
            .filter(|path| matches!(path, ImagePath::TilingCell { .. }))
            .count();
        let deepest = self.scope.limits().drawing.max_pattern_depth;
        if u32::try_from(deep).unwrap_or(u32::MAX) >= deepest {
            return;
        }
        let Some(walk) = self.scope.cell_walk(name) else {
            return;
        };
        let painting = walk.own.is_none().then(|| Arc::clone(&self.scope));
        let seen = self.walked.iter().any(|(pattern, scope)| {
            *pattern == walk.reference
                && match (scope, &painting) {
                    (None, None) => true,
                    (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                    _ => false,
                }
        });
        if seen {
            return;
        }
        self.walked.push((walk.reference, painting));
        let origin = walk.tiling.matrix.then(&state.pattern_space);
        if !origin.is_finite() {
            return;
        }
        #[cfg(test)]
        CELL_WALKS.with(|walks| walks.set(walks.get() + 1));
        let cell_scope = walk.own.unwrap_or_else(|| Arc::clone(&self.scope));
        let outer = std::mem::replace(&mut self.scope, Arc::clone(&cell_scope));
        self.paths.push(ImagePath::TilingCell {
            pattern: walk.reference,
            xstep: walk.tiling.xstep,
            ystep: walk.tiling.ystep,
        });
        interpret(&walk.content, origin, self, &*cell_scope);
        self.paths.pop();
        self.scope = outer;
    }

    /// What draws an image now: the innermost cell walked or mask group run,
    /// or the content or the annotation being drawn.
    fn path(&self) -> ImagePath {
        self.paths.last().copied().unwrap_or(self.base)
    }

    /// A drawing made now, of an image `state` places.
    fn drawing(&self, state: &GraphicsState) -> Drawing {
        let m = state.ctm;
        let mut marked = self.marked.last().copied().unwrap_or_default();
        if matches!(self.base, ImagePath::Annotation { .. }) {
            marked.sequence = None;
        }
        Drawing {
            placement: [m.a, m.b, m.c, m.d, m.e, m.f],
            path: self.path(),
            marked,
        }
    }

    /// Puts `drawing` on the entry `at`.
    fn draw(&mut self, at: usize, drawing: Drawing) {
        if let Some(image) = self.images.get_mut(at) {
            self.drawn.push((at, image.placements.len()));
            image.draw(drawing);
        }
        self.closed = None;
    }

    /// Lists the inline image `image`, drawn as `drawing` says.
    fn list_inline(&mut self, image: &ImageRef, drawing: Drawing) {
        let Some(found) = self
            .scope
            .extract_inline(&image.inline_dict, &image.inline_data)
        else {
            return;
        };
        let at = self.images.len();
        if let Some(kept) = &mut self.inline {
            kept.push(InlineSource {
                at,
                dict: image.inline_dict.clone(),
                data: image.inline_data.clone(),
            });
        }
        self.images.push(found);
        self.draw(at, drawing);
    }

    /// Lists the image XObject `reference` that `image` names, whose dictionary
    /// is `dict`, drawn as `drawing` says.
    fn list_named(&mut self, image: &ImageRef, dict: &Dict, reference: ObjRef, drawing: Drawing) {
        let space = self.scope.image_substitute(dict);
        let seen = self.listed.get(&reference).and_then(|at| {
            at.iter()
                .copied()
                .find(|at| self.images[*at].substituted_space == space)
        });
        if let Some(at) = seen {
            self.draw(at, drawing);
            return;
        }
        let Some(found) = self.scope.extract_image(dict, reference, &image.name) else {
            return;
        };
        let at = self.images.len();
        self.listed.entry(reference).or_default().push(at);
        self.images.push(found);
        self.draw(at, drawing);
    }
}

impl Device for Collector {
    fn draw_image(&mut self, image: &ImageRef, state: &GraphicsState) {
        let drawing = self.drawing(state);
        let dict = if image.inline {
            self.list_inline(image, drawing);
            self.scope.inline_dict(&image.inline_dict)
        } else {
            let Some((dict, reference)) = self.scope.xobject(&image.name) else {
                return;
            };
            self.list_named(image, &dict, reference, drawing);
            Some(dict)
        };
        // 8.9.6.2: a stencil mask is painted in the fill colour, which a pattern
        // can be, and its cell is then drawn as a fill's is.
        if let (Some(name), Some(dict)) = (&state.fill_pattern, dict) {
            if self.scope.is_stencil(&dict) {
                self.walk_cell(name, state);
            }
        }
    }

    fn begin_marked_content(
        &mut self,
        tag: &[u8],
        visible: bool,
        _hidden_layer: Option<&str>,
        props: Option<&MarkedProps>,
    ) {
        let outer = self.marked.last().copied().unwrap_or_default();
        let own = props.and_then(|props| Some((props.stream, props.mcid?)));
        self.marked.push(Marked {
            sequence: own.or(outer.sequence),
            artifact: outer.artifact || tag == b"Artifact",
            hidden: outer.hidden || !visible,
        });
    }

    fn end_marked_content(&mut self) {
        self.marked.pop();
    }

    fn save_state(&mut self) {
        self.saved.push(self.drawn.len());
    }

    fn restore_state(&mut self) {
        self.closed = self.saved.pop();
    }

    fn begin_text(&mut self) {
        self.closed = None;
    }

    // 9.6.5: the glyph's procedure has run, in a bracket of its own, and what
    // it drew is the glyph.
    fn show_type3_glyph(&mut self, _glyph: &Glyph, _state: &GraphicsState) {
        let Some(from) = self.closed.take() else {
            return;
        };
        for (at, placement) in self.drawn.drain(from.min(self.drawn.len())..) {
            let shown = self.images.get_mut(at);
            if let Some(shown) = shown.and_then(|image| image.shown.get_mut(placement)) {
                *shown = false;
            }
        }
    }

    // 8.7.3: a tiling pattern's cell draws where a fill, a stroke or a glyph
    // paints with it, so each paint is where its cell is walked.
    fn fill_path(&mut self, _path: &[PathSegment], state: &GraphicsState, _even_odd: bool) {
        if let Some(name) = &state.fill_pattern {
            self.walk_cell(name, state);
        }
    }

    fn stroke_path(&mut self, _path: &[PathSegment], state: &GraphicsState) {
        if let Some(name) = &state.stroke_pattern {
            self.walk_cell(name, state);
        }
    }

    fn show_glyph(&mut self, _glyph: &Glyph, state: &GraphicsState) {
        let mode = state.text.render_mode;
        if mode.fills() {
            if let Some(name) = &state.fill_pattern {
                self.walk_cell(name, state);
            }
        }
        if mode.strokes() {
            if let Some(name) = &state.stroke_pattern {
                self.walk_cell(name, state);
            }
        }
    }

    fn begin_form(&mut self, _id: u64, name: &[u8]) -> bool {
        let nested = FontSource::form_scope(&*self.scope, name);
        self.outer
            .push(nested.map(|scope| std::mem::replace(&mut self.scope, scope)));
        true
    }

    fn end_form(&mut self, _id: u64) {
        if let Some(Some(outer)) = self.outer.pop() {
            self.scope = outer;
        }
    }

    // 11.6.5.2: a soft mask's group is run at the `gs` that installs it, and
    // accepting it is what makes the interpreter run it. The group is a form
    // XObject, so it names what its own `/Resources` hold, or what the scope
    // that set the `gs` holds where it has none (8.10.1) — the question the
    // interpreter asks the scope at the same seam.
    fn begin_soft_mask(
        &mut self,
        mask: &MaskGroup,
        _bbox: &[PathSegment],
        _state: &GraphicsState,
    ) -> bool {
        // `/G` is a reference, or the `gs` sets no mask, and `Form::stream`
        // packs it as `structure::stream_id` does: the object's number above
        // the low sixteen bits, its generation in them. A group with no
        // identity is not one a page's `gs` names, and is not run.
        if mask.form.stream == 0 {
            return false;
        }
        let Ok(num) = u32::try_from(mask.form.stream >> 16) else {
            return false;
        };
        let group = ObjRef::new(num, (mask.form.stream & 0xFFFF) as u16);
        let nested = FontSource::mask_scope(&*self.scope, mask.form.stream);
        self.outer
            .push(nested.map(|scope| std::mem::replace(&mut self.scope, scope)));
        self.paths.push(ImagePath::SoftMask { group });
        true
    }

    fn end_soft_mask(&mut self) {
        self.paths.pop();
        if let Some(Some(outer)) = self.outer.pop() {
            self.scope = outer;
        }
    }

    // Table 121: an image a Type 3 glyph's procedure draws is named in its
    // font's own `/Resources` where it has them.
    fn begin_type3_glyph(&mut self, font: u64) {
        let nested = FontSource::type3_scope(&*self.scope, font);
        self.outer
            .push(nested.map(|scope| std::mem::replace(&mut self.scope, scope)));
    }

    fn end_type3_glyph(&mut self) {
        if let Some(Some(outer)) = self.outer.pop() {
            self.scope = outer;
        }
    }
}

/// 12.5.5: an appearance names images in its own `/Resources`, the scope
/// `annots::draw` hands over before it runs the appearance and takes back
/// after; and each annotation it reaches, drawn or hidden, is told first, so
/// every image after it is drawn by that annotation.
impl AppearanceDevice for Collector {
    fn push_scope(&mut self, scope: Arc<PageResources>) {
        self.outer
            .push(Some(std::mem::replace(&mut self.scope, scope)));
    }

    fn pop_scope(&mut self) {
        if let Some(Some(outer)) = self.outer.pop() {
            self.scope = outer;
        }
    }

    fn annotation(&mut self, index: usize, _widget: bool) {
        self.base = ImagePath::Annotation { index };
    }
}

impl Page {
    /// The images this page draws, in the order it first draws them, each
    /// with its samples as decoded and the colour space they are in.
    ///
    /// An image XObject drawn several times is listed once with every
    /// placement — once for each space it is drawn in, where a scope puts a
    /// default space in for it and another does not; each inline image is its
    /// own entry. Images inside form XObjects are included, found through the
    /// form's own resources, and so are those a tiling pattern's cell or a
    /// soft mask's group draws, and after the content, those the normal
    /// appearance of each annotation draws where [`Page::render`] draws it
    /// with the default options, each placement's [`ImagePath`] saying which. A
    /// 3D annotation's normal appearance is read whether or not a render has the
    /// artwork in its place, which is no image of the document's.
    /// An image the content and an appearance both draw is one entry with
    /// both placements. See [`PageImage`] for what the samples are and are
    /// not.
    ///
    /// An image the page's configuration hides — an `/OC` it is drawn under,
    /// or its own — is listed like any other: the list is of what the page's
    /// content draws, not of what a viewer shows.
    ///
    /// How large the pictures of a page are together, before a program holds them all:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder, ImageData};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_image(
    /// #     b"Im",
    /// #     &ImageData::Gray8 { width: 2, height: 2, data: &[0, 90, 180, 255] },
    /// # );
    /// # builder.add_page(200.0, 100.0, |page| {
    /// #     page.image(b"Im", 20.0, 20.0, 60.0, 60.0);
    /// #     page.image(b"Im", 90.0, 20.0, 60.0, 60.0);
    /// # });
    /// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
    /// let (images, stats) = page.images_counted();
    /// assert_eq!((images.len(), stats.images_decoded), (1, 1), "it is one, wherever it is drawn");
    /// // Where each of them is, without reading it.
    /// assert_eq!(page.image_blocks().len(), 2);
    /// assert_eq!(page.images().len(), images.len());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn images(&self) -> Vec<PageImage> {
        self.images_in(None)
    }

    /// [`Page::images`], counting: the page's images, and what extracting
    /// them did ([`Stats`]) — an image decoder run for each entry listed and
    /// for each inline image, the font dictionaries the page's scope
    /// resolved, and each form's scope asked for.
    ///
    /// A counted sibling, because [`Page::images`] takes nothing to ask
    /// with. The list is the one [`Page::images`] returns, to the byte.
    #[must_use]
    pub fn images_counted(&self) -> (Vec<PageImage>, Stats) {
        let work = Arc::new(crate::stats::begin());
        let images = self.images_in(Some(&work));
        (images, work.stats())
    }

    /// The images this page draws as blocks of its structured text
    /// (`docs/design/extraction-options.md`, option 10), for
    /// [`crate::TextWriter::page_with_images`]: one for each placement of
    /// each image [`Page::images`] lists, in that list's order and each
    /// image's placements in content order, each the image's size in samples
    /// and the box of the unit square its placement carries it to (8.9.5.2).
    /// Read from the walk [`Page::images`] makes, with no image's samples
    /// decoded.
    #[must_use]
    pub fn image_blocks(&self) -> Vec<tinker_pdf_content::ImageBlock> {
        self.images_undecoded()
            .iter()
            .flat_map(|image| {
                image.placements.iter().map(|placement| {
                    tinker_pdf_content::ImageBlock::placed(*placement, image.width, image.height)
                })
            })
            .collect()
    }

    /// What [`Page::images`] lists, with no image's samples decoded.
    pub(crate) fn images_undecoded(&self) -> Vec<PageImage> {
        self.listing_with(None, false, false).images
    }

    /// The images this page draws, counting into `work` when the operation
    /// is counting.
    fn images_in(&self, work: Option<&Arc<Work>>) -> Vec<PageImage> {
        self.listing(work, false).images
    }

    /// The walk behind [`Page::images`], each image's samples decoded.
    fn listing(&self, work: Option<&Arc<Work>>, keep_inline: bool) -> Listing<'_> {
        self.listing_with(work, keep_inline, true)
    }

    /// The walk behind [`Page::images`], counting into `work` when the
    /// operation is counting: the images, with their samples where `samples`
    /// asks and with none decoded where it does not, and with `keep_inline`
    /// each inline image's bytes as its content stream wrote them, for its
    /// file.
    fn listing_with(
        &self,
        work: Option<&Arc<Work>>,
        keep_inline: bool,
        samples: bool,
    ) -> Listing<'_> {
        let content = crate::stats::content(&self.doc, &self.inner, work);
        // One operation, whose every scope reads a stream once: a form's
        // content however often it is drawn, a profile two images share.
        let operation = Operation::new(work.cloned());
        let resources = Arc::new(PageResources::new_in(
            &self.doc,
            &self.inner,
            None,
            if samples {
                operation
            } else {
                operation.unsampled()
            },
        ));
        let mut collector = Collector {
            scope: Arc::clone(&resources),
            outer: Vec::new(),
            images: Vec::new(),
            listed: BTreeMap::new(),
            walked: Vec::new(),
            paths: Vec::new(),
            base: ImagePath::Content,
            marked: Vec::new(),
            drawn: Vec::new(),
            saved: Vec::new(),
            closed: None,
            inline: keep_inline.then(Vec::new),
        };
        interpret(&content, Matrix::IDENTITY, &mut collector, &*resources);
        // After the content, as a render draws the annotations over it: each
        // appearance prepared and placed as a render at magnification 1 with
        // the default options prepares and places it, in the same operation.
        annots::draw(
            &self.doc,
            &self.inner,
            None,
            &mut collector,
            resources.operation(),
            annots::Placement::new(1.0, self.inner.rotation),
            annots::Kinds::ALL,
        );
        // Each placement's resolution, at the samples the image listed with.
        let unit = self.user_unit();
        for image in &mut collector.images {
            image.resolutions = image
                .placements
                .iter()
                .map(|placement| placement_resolution(image.width, image.height, placement, unit))
                .collect();
        }
        Listing {
            page: self,
            images: collector.images,
            inline: collector.inline.unwrap_or_default(),
            resources,
        }
    }

    /// The image at `position` of [`Page::images`]'s list, handed back as a
    /// file a reader opens (`docs/design/image-files.md`), or why it is not.
    ///
    /// An image a codec coded leaves as that codec's own file, its input
    /// passed through as the codec takes it — after the filters before the
    /// codec and decryption, the bytes the page decoded:
    ///
    /// - **`/DCTDecode`**: the JPEG file as it stands ([`ImageFileKind::Jpeg`]);
    /// - **`/JPXDecode`**: the JP2 file ([`ImageFileKind::Jp2`]), the JPX file
    ///   where its file-type box's brand is `jpx ` ([`ImageFileKind::Jpf`]),
    ///   or the bare codestream ([`ImageFileKind::J2c`]), as it stands;
    /// - **`/CCITTFaxDecode`**: the coded data whole, one strip of a TIFF 6.0
    ///   file whose directory states its `/DecodeParms` as Table 11 reads them
    ///   ([`ImageFileKind::Tiff`]): `/K` as the compression and its options,
    ///   `/BlackIs1` as the photometric, which a `/Decode [1 0]` turns over
    ///   once more, `/Columns` as the width, which must be the image's, and
    ///   the image's first placement's resolution, samples an inch along its
    ///   own axes on a page of the page's `/UserUnit`, or 72 where no
    ///   placement has one;
    /// - **`/JBIG2Decode`**: T.88 Annex D's sequential file of the stream's
    ///   segments after its `/JBIG2Globals`' ([`ImageFileKind::Jbig2`]).
    ///
    /// Every other image is a PNG of [`PageImage::samples`] at their own
    /// depth ([`ImageFileKind::Png`]), nothing colour-converted: greyscale at
    /// 1, 2, 4, 8 or 16 bits for `/DeviceGray`, `/CalGray` and an `ICCBased`
    /// space of one component, and for an image mask; truecolour at 8 or 16
    /// bits for `/DeviceRGB`, `/CalRGB` and an `ICCBased` space of three, at
    /// 1, 2 or 4 bits each sample widened to 8 as `v · 255 / (2^b − 1)`, which
    /// is exact; indexed at its depth for an `/Indexed` space over one of
    /// those, its lookup table the `PLTE`, a grey base's entries as equal
    /// triples. An ICC profile is its `iCCP`, an `/Indexed` space's base's
    /// where the base is RGB, as 11.3.3.3 has an indexed PNG's be. An
    /// `/SMask` image of the image's
    /// size and depth, at 8 or 16 bits, over grey or RGB and with no
    /// `/Matte`, is its alpha; a colour-key `/Mask` that says one thing is its
    /// `tRNS`.
    ///
    /// An inline image (8.9.7) takes the same routes, its codec's input the
    /// bytes between `ID` and `EI` through the filters before it. What the
    /// image's dictionary says that the file does not is named in
    /// [`ImageFile::not_carried`].
    ///
    /// # Errors
    ///
    /// [`ImageFileRefusal::NoSuchImage`] past the list;
    /// [`ImageFileRefusal::Undecoded`] for an image the listing could not
    /// decode, with its [`PageImage::refused`]; [`ImageFileRefusal::Fax`] for
    /// `/DecodeParms` a TIFF cannot state; [`ImageFileRefusal::Jbig2`] for a
    /// stream and globals no file frames; [`ImageFileRefusal::Space`] for a
    /// space a PNG cannot carry unconverted; and [`ImageFileRefusal::Png`]
    /// for samples no PNG describes.
    ///
    /// The pictures of a page as files, by a name for each:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder, ImageData};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_image(b"Im", &ImageData::Gray8 { width: 1, height: 1, data: &[90] });
    /// # builder.add_page(200.0, 100.0, |page| page.image(b"Im", 20.0, 20.0, 60.0, 30.0));
    /// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
    /// let mut names = Vec::new();
    /// for (number, file) in page.image_files().into_iter().enumerate() {
    ///     let file = file?;
    ///     names.push(format!("image-{}.{}", number + 1, file.kind.extension()));
    /// }
    /// assert_eq!(names, ["image-1.png"]);
    /// assert!(page.image_file(0)?.bytes.starts_with(b"\x89PNG"));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn image_file(&self, position: usize) -> Result<ImageFile, ImageFileRefusal> {
        self.listing(None, true).file(position)
    }

    /// Every image of [`Page::images`]'s list as [`Page::image_file`] hands
    /// it back, in the list's order, from one walk of the page.
    #[must_use]
    pub fn image_files(&self) -> Vec<Result<ImageFile, ImageFileRefusal>> {
        let listing = self.listing(None, true);
        (0..listing.images.len())
            .map(|position| listing.file(position))
            .collect()
    }
}

// ---- Image files (FT-29, `docs/design/image-files.md`) ---------------------

/// An image a page draws, handed back as a file a reader opens:
/// [`Page::image_file`].
///
/// A picture out of a document, and what of it a file cannot say:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, PictureFile};
/// use tinker_pdf::{ImageFile, ImageFileKind};
///
/// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/picture.png");
/// # let picture = std::fs::read(path)?;
/// # let picture = PictureFile::read(&picture)?.picture(0)?;
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_image(b"Im", &picture.image());
/// # builder.add_page(200.0, 100.0, |page| page.image(b"Im", 20.0, 20.0, 60.0, 60.0));
/// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
/// let file: ImageFile = page.image_file(0)?;
/// assert_eq!(file.kind, ImageFileKind::Png);
/// assert!(file.not_carried.is_empty(), "it is all there is of it");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ImageFile {
    /// What kind of file [`Self::bytes`] is.
    pub kind: ImageFileKind,
    /// The file.
    pub bytes: Vec<u8>,
    /// What the image's dictionary says that the file does not, each once,
    /// in the order [`NotCarried`] lists them: what a caller re-applies to
    /// draw the file as the page draws the image (ruling 10). The file is the
    /// right bytes for what it carries whatever this holds.
    pub not_carried: Vec<NotCarried>,
}

/// What kind of file an [`ImageFile`] is.
///
/// Which files of a document's pictures the web shows as they are:
///
/// ```
/// use tinker_pdf::ImageFileKind;
///
/// let is_shown = |kind: ImageFileKind| matches!(kind, ImageFileKind::Jpeg | ImageFileKind::Png);
/// assert!(is_shown(ImageFileKind::Jpeg) && !is_shown(ImageFileKind::Jbig2));
/// assert_eq!(ImageFileKind::Tiff.extension(), "tif");
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ImageFileKind {
    /// A JPEG file (ITU-T T.81): a `/DCTDecode` image's codec input.
    Jpeg,
    /// A JP2 file (ITU-T T.800 Annex I): a `/JPXDecode` stream that opens
    /// with the JP2 signature box.
    Jp2,
    /// A JPX file (ITU-T T.801): a file of the JP2 family whose file-type
    /// box's brand is `jpx `.
    Jpf,
    /// A bare JPEG 2000 codestream (ITU-T T.800 Annex A): a `/JPXDecode`
    /// stream that opens with SOC.
    J2c,
    /// A TIFF 6.0 file holding a fax's coded data as its one strip.
    Tiff,
    /// A JBIG2 file in ITU-T T.88 Annex D's sequential organisation.
    Jbig2,
    /// A PNG file (ISO/IEC 15948) of the image's samples at their own depth.
    Png,
}

impl ImageFileKind {
    /// The file name extension a file of this kind takes: `jpg`, `jp2`,
    /// `jpf`, `j2c`, `tif`, `jb2` or `png`.
    #[must_use]
    pub fn extension(self) -> &'static str {
        match self {
            ImageFileKind::Jpeg => "jpg",
            ImageFileKind::Jp2 => "jp2",
            ImageFileKind::Jpf => "jpf",
            ImageFileKind::J2c => "j2c",
            ImageFileKind::Tiff => "tif",
            ImageFileKind::Jbig2 => "jb2",
            ImageFileKind::Png => "png",
        }
    }
}

/// One thing an image's dictionary says that its [`ImageFile`] does not
/// carry, in the order [`ImageFile::not_carried`] lists them.
///
/// Remedy: none is needed where the picture looks as it should. To have it as
/// the page shows it, render the part of the page that it is on.
///
/// Whether a picture looks in its file as it does on its page:
///
/// ```
/// use tinker_pdf::NotCarried;
///
/// let looks_alike = |missing: &[NotCarried]| {
///     let harmless = [NotCarried::Calibration, NotCarried::ColorTransform];
///     missing.iter().all(|one| harmless.contains(one))
/// };
/// assert!(looks_alike(&[NotCarried::Calibration]));
/// assert!(!looks_alike(&[NotCarried::SoftMask]), "it is clear in part on the page");
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum NotCarried {
    /// A `/Decode` other than its space's default (8.9.5.2, Table 90),
    /// [`PageImage::decode`]: on a JPEG, on a JBIG2 image, on a PNG, whose
    /// samples are the stream's, and on a fax where it is no `[1 0]`, which
    /// the TIFF's photometric carries. A JPEG file of four components under
    /// Adobe's marker says itself that each is the complement of its ink
    /// (ISO/IEC 10918-6, 6.5.3), so there a `/Decode` of `[1 0]` for each is
    /// carried and any other, or none, is what this names. A JPEG 2000
    /// image's is not named: the page ignores it (8.9.5.4).
    Decode,
    /// A colour space the file does not state: the space the samples are
    /// drawn in ([`PageImage::sample_space`]) where it is not the device
    /// space of the file's own grey, RGB or CMYK, any `/ColorSpace` over a
    /// JPEG 2000 file's own (7.4.9), an ICC-based space whose profile would
    /// not decode, which a PNG's `iCCP` cannot carry, and a grey profile under
    /// an `/Indexed` space, which an indexed PNG's cannot (11.3.3.3).
    ColorSpace,
    /// A calibration: a `/CalGray` or `/CalRGB` space (8.6.5.2, 8.6.5.3) over
    /// the grey or RGB the file states.
    Calibration,
    /// A `/Mask` (8.9.6.3, 8.9.6.4), [`PageImage::mask`], where the file
    /// does not carry it: a PNG carries a colour key that says one thing as
    /// its `tRNS`.
    Mask,
    /// An `/SMask` (11.6.5.3), [`PageImage::soft_mask`], where the file does
    /// not carry it: a PNG carries one of its image's size and depth, at 8 or
    /// 16 bits and with no `/Matte`, as its alpha.
    SoftMask,
    /// The `/SMask`'s `/Matte` (11.6.5.3): the colour the image's colour was
    /// premultiplied with.
    Matte,
    /// A `/ColorTransform` in a JPEG's `/DecodeParms` (Table 13).
    ColorTransform,
    /// `/SMaskInData` (Table 89) beside a JPEG 2000 file: where the
    /// dictionary writes it, and where the codestream carries an opacity
    /// channel its default, 0, has the page ignore.
    SMaskInData,
    /// An image mask's paint (8.9.6.2): the page's fill colour, which a file
    /// of the mask's bits does not hold.
    StencilPaint,
}

/// Why [`Page::image_file`] hands back no file.
///
/// A picture asked for by a number that somebody typed:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, ImageData};
/// use tinker_pdf::ImageFileRefusal;
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_image(b"Im", &ImageData::Gray8 { width: 1, height: 1, data: &[90] });
/// # builder.add_page(200.0, 100.0, |page| page.image(b"Im", 20.0, 20.0, 60.0, 30.0));
/// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
/// let told = match page.image_file(4) {
///     Err(ImageFileRefusal::NoSuchImage { count, .. }) => format!("There are {count} pictures."),
///     Err(other) => format!("This one cannot be taken out: {other}."),
///     Ok(file) => format!("{} bytes.", file.bytes.len()),
/// };
/// assert_eq!(told, "There are 1 pictures.");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ImageFileRefusal {
    /// There is no image at this position of [`Page::images`]'s list.
    ///
    /// Remedy: ask for an image that `Page::images` lists.
    NoSuchImage {
        /// The position asked for.
        position: usize,
        /// How many images the list holds.
        count: usize,
    },
    /// The listing could not decode the image: [`PageImage::refused`]'s
    /// reason.
    ///
    /// Remedy: get a whole copy of the file. What the reason names says what is
    /// wrong with the image.
    Undecoded(String),
    /// A fax whose `/DecodeParms` a TIFF's directory cannot state: why.
    ///
    /// Remedy: ask for its samples (`Document::image_samples`), and write them
    /// in a form of your own.
    Fax(String),
    /// A JBIG2 stream and its globals that no file in Annex D's organisation
    /// frames: why.
    ///
    /// Remedy: ask for its samples (`Document::image_samples`), and write them
    /// in a form of your own.
    Jbig2(String),
    /// An image no codec coded in a space a PNG cannot carry unconverted —
    /// `DeviceCMYK`, `Lab`, an `ICCBased` space of neither one nor three
    /// components, `Separation`, `DeviceN`, an `/Indexed` space over one of
    /// them, or one the listing could not read: the family's name.
    ///
    /// Remedy: ask for its samples (`Document::image_samples`), and convert
    /// them.
    Space(String),
    /// An image no codec coded whose samples no PNG describes: the encoder's
    /// reason, such as samples fewer than the geometry asks for, which the
    /// listing keeps as the stream gave them.
    ///
    /// Remedy: ask for its samples (`Document::image_samples`), and write them
    /// in a form of your own.
    Png(String),
}

impl fmt::Display for ImageFileRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ImageFileRefusal::NoSuchImage { position, count } => {
                write!(
                    f,
                    "there is no image {position} on the page, which has {count}"
                )
            }
            ImageFileRefusal::Undecoded(why) => write!(f, "the image cannot be decoded: {why}"),
            ImageFileRefusal::Fax(why) => write!(f, "no TIFF states how the fax is coded: {why}"),
            ImageFileRefusal::Jbig2(why) => write!(f, "no file frames the JBIG2 stream: {why}"),
            ImageFileRefusal::Space(space) => {
                write!(f, "no PNG has colours of the space {space} as they are")
            }
            ImageFileRefusal::Png(why) => write!(f, "no PNG describes the samples: {why}"),
        }
    }
}

impl std::error::Error for ImageFileRefusal {}

/// The walk behind [`Page::images`] and its files.
struct Listing<'p> {
    page: &'p Page,
    images: Vec<PageImage>,
    /// Each inline image's bytes, where the walk kept them.
    inline: Vec<InlineSource>,
    /// The page's scope, in the walk's operation.
    resources: Arc<PageResources>,
}

/// Which file a coded image passes through as.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Route {
    Jpeg,
    Jpx,
    Fax,
    Jbig2,
}

/// The colour a file states of its own.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Own {
    Gray,
    Rgb,
    Cmyk,
    /// A JPEG 2000 file's own colour specification, which any `/ColorSpace`
    /// overrides (7.4.9).
    Codestream,
}

/// The JP2 signature box (T.800 I.5.1), which a JP2-family file opens with.
const JP2_SIGNATURE: [u8; 12] = [
    0x00, 0x00, 0x00, 0x0C, 0x6A, 0x50, 0x20, 0x20, 0x0D, 0x0A, 0x87, 0x0A,
];

impl Listing<'_> {
    /// The image at `position`, as [`Page::image_file`] hands it back.
    fn file(&self, position: usize) -> Result<ImageFile, ImageFileRefusal> {
        let count = self.images.len();
        let image = self
            .images
            .get(position)
            .ok_or(ImageFileRefusal::NoSuchImage { position, count })?;
        if let Some(why) = &image.refused {
            return Err(ImageFileRefusal::Undecoded(why.clone()));
        }
        let route = match image.codec {
            SampleCodec::Dct => Route::Jpeg,
            SampleCodec::Jpx => Route::Jpx,
            SampleCodec::CcittFax => Route::Fax,
            SampleCodec::Jbig2 => Route::Jbig2,
            SampleCodec::Stream => return self.png(image),
        };
        let (dict, input) = self.coded(position, image, route)?;
        let not_carried = self.not_carried(image, &dict, &input, route);
        let (kind, bytes) = match route {
            Route::Jpeg => (ImageFileKind::Jpeg, input),
            Route::Jpx => (jpx_kind(&input), input),
            Route::Fax => {
                let mut params = self.resources.ccitt_params(&dict, image.height);
                // TIFF 6.0's photometric says which value is black; a
                // `/Decode [1 0]` turns the page's reading of the samples
                // over once more (8.9.5.2), and the photometric with it.
                if decode_reversed(image) {
                    params.black_is_1 = !params.black_is_1;
                }
                let file = tinker_pdf_filters::tiff_fax(&tinker_pdf_filters::TiffFax {
                    data: &input,
                    params,
                    width: image.width,
                    height: image.height,
                    resolution: self.resolution(image),
                })
                .map_err(|why| ImageFileRefusal::Fax(why.to_string()))?;
                (ImageFileKind::Tiff, file)
            }
            Route::Jbig2 => {
                let globals = self.resources.jbig2_globals(&dict);
                let file = tinker_pdf_filters::jbig2_file(&input, &globals)
                    .map_err(|why| ImageFileRefusal::Jbig2(why.to_string()))?;
                (ImageFileKind::Jbig2, file)
            }
        };
        Ok(ImageFile {
            kind,
            bytes,
            not_carried,
        })
    }

    /// The image's dictionary and the bytes its codec takes: an XObject's
    /// stream through the filters before the codec, decrypted
    /// ([`tinker_pdf_cos::CosDocument::stream_image_input`]), and an inline
    /// image's data through the chain its listing ran.
    fn coded(
        &self,
        position: usize,
        image: &PageImage,
        route: Route,
    ) -> Result<(Dict, Vec<u8>), ImageFileRefusal> {
        let doc = &self.page.doc;
        let unread = || ImageFileRefusal::Undecoded(codec_name(route).to_string());
        if let Some(reference) = image.reference {
            let object = doc.get(reference).map_err(|_| unread())?;
            let dict = object.as_dict().cloned().ok_or_else(unread)?;
            let input = doc.stream_image_input(reference).map_err(|_| unread())?;
            return Ok((dict, input));
        }
        let source = self
            .inline
            .iter()
            .find(|source| source.at == position)
            .ok_or_else(unread)?;
        let dict = self
            .resources
            .inline_dict(&source.dict)
            .ok_or_else(unread)?;
        let (codec, input) = self
            .resources
            .inline_input(&dict, &source.data)
            .map_err(ImageFileRefusal::Undecoded)?;
        // The listing named the codec from this chain; a chain that ends
        // otherwise now is no file of that codec.
        let same = matches!(
            (codec, route),
            (Some(tinker_pdf_filters::ImageCodec::Dct), Route::Jpeg)
                | (Some(tinker_pdf_filters::ImageCodec::Jpx), Route::Jpx)
                | (Some(tinker_pdf_filters::ImageCodec::Ccitt), Route::Fax)
        );
        if !same {
            return Err(unread());
        }
        Ok((dict, input))
    }

    /// What `image`'s dictionary, `dict`, says that its file on `route`, of
    /// its codec's `input`, does not carry, in [`NotCarried`]'s order.
    fn not_carried(
        &self,
        image: &PageImage,
        dict: &Dict,
        input: &[u8],
        route: Route,
    ) -> Vec<NotCarried> {
        let doc = &self.page.doc;
        let mut out = Vec::new();
        let decode = match route {
            // 8.9.5.4: the page ignores a JPEG 2000 image's `/Decode`.
            Route::Jpx => false,
            // The TIFF's photometric carries a reversal.
            Route::Fax => !decode_is_default(image) && !decode_reversed(image),
            // The file itself says its four components are complements, which
            // is a `/Decode` of `[1 0]` for each and no other.
            Route::Jpeg if tinker_pdf_cos::jpeg_complemented(input) => {
                image.decode.len() < 4 || image.decode.iter().any(|&pair| pair != (1.0, 0.0))
            }
            Route::Jpeg | Route::Jbig2 => !decode_is_default(image),
        };
        if decode {
            out.push(NotCarried::Decode);
        }
        let own = match route {
            Route::Jpx => Own::Codestream,
            Route::Fax | Route::Jbig2 => Own::Gray,
            Route::Jpeg => match image.components {
                1 => Own::Gray,
                4 => Own::Cmyk,
                _ => Own::Rgb,
            },
        };
        let stated = match route {
            // 7.4.9: a JPEG 2000 file's own colour stands unless the
            // dictionary states a space, which then overrides it.
            Route::Jpx => image.color_space.as_ref(),
            _ => image.sample_space(),
        };
        if let Some(space) = stated {
            match (space, own) {
                (ImageSpace::DeviceGray, Own::Gray)
                | (ImageSpace::DeviceRgb, Own::Rgb)
                | (ImageSpace::DeviceCmyk, Own::Cmyk) => {}
                (ImageSpace::CalGray { .. }, Own::Gray) | (ImageSpace::CalRgb { .. }, Own::Rgb) => {
                    out.push(NotCarried::Calibration);
                }
                _ => out.push(NotCarried::ColorSpace),
            }
        }
        if image.mask.is_some() {
            out.push(NotCarried::Mask);
        }
        if let Some(soft) = &image.soft_mask {
            out.push(NotCarried::SoftMask);
            let matte = soft
                .reference
                .and_then(|reference| doc.get(reference).ok())
                .is_some_and(|object| {
                    object
                        .as_dict()
                        .is_some_and(|mask| mask.get(doc.intern(b"Matte")).is_some())
                });
            if matte {
                out.push(NotCarried::Matte);
            }
        }
        if route == Route::Jpeg
            && self
                .resources
                .decode_parms(dict)
                .is_some_and(|parms| parms.get(doc.intern(b"ColorTransform")).is_some())
        {
            out.push(NotCarried::ColorTransform);
        }
        if route == Route::Jpx
            && (dict.get(doc.intern(b"SMaskInData")).is_some() || image.opacity.is_some())
        {
            out.push(NotCarried::SMaskInData);
        }
        if image.stencil {
            out.push(NotCarried::StencilPaint);
        }
        out
    }

    /// The image's first placement's resolution, samples an inch along each
    /// of its own axes ([`PageImage::resolutions`]), or `None` where no
    /// placement has one.
    fn resolution(&self, image: &PageImage) -> Option<[f64; 2]> {
        image
            .resolutions
            .iter()
            .flatten()
            .next()
            .map(|&(across, up)| [across, up])
    }
}

/// The base a PNG writes an image's samples in: greyscale or truecolour.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Base {
    Grey,
    Rgb,
}

/// What a PNG states of a space it can carry unconverted (the module's
/// table, `docs/design/image-files.md`): its base, the ICC profile to write
/// as `iCCP`, and what it cannot carry of it — a calibration, or a profile
/// that would not decode.
struct Carried<'a> {
    base: Base,
    profile: Option<&'a [u8]>,
    unstated: Option<NotCarried>,
}

/// What a PNG carries of `space`, a space an image's samples or an
/// `/Indexed` table's entries are in, or the name of the family it cannot
/// carry unconverted.
fn carried(space: &ImageSpace) -> Result<Carried<'_>, String> {
    let plain = |base| Carried {
        base,
        profile: None,
        unstated: None,
    };
    let calibrated = |base| Carried {
        base,
        profile: None,
        unstated: Some(NotCarried::Calibration),
    };
    match space {
        ImageSpace::DeviceGray => Ok(plain(Base::Grey)),
        ImageSpace::DeviceRgb => Ok(plain(Base::Rgb)),
        ImageSpace::CalGray { .. } => Ok(calibrated(Base::Grey)),
        ImageSpace::CalRgb { .. } => Ok(calibrated(Base::Rgb)),
        ImageSpace::Icc {
            components: count @ (1 | 3),
            profile,
            ..
        } => Ok(Carried {
            base: if *count == 1 { Base::Grey } else { Base::Rgb },
            profile: (!profile.is_empty()).then_some(profile.as_slice()),
            unstated: profile.is_empty().then_some(NotCarried::ColorSpace),
        }),
        other => Err(family(other)),
    }
}

/// A space's family, by the name a PDF writes it under.
fn family(space: &ImageSpace) -> String {
    match space {
        ImageSpace::DeviceGray => "DeviceGray".to_string(),
        ImageSpace::DeviceRgb => "DeviceRGB".to_string(),
        ImageSpace::DeviceCmyk => "DeviceCMYK".to_string(),
        ImageSpace::CalGray { .. } => "CalGray".to_string(),
        ImageSpace::CalRgb { .. } => "CalRGB".to_string(),
        ImageSpace::Lab { .. } => "Lab".to_string(),
        ImageSpace::Icc { .. } => "ICCBased".to_string(),
        ImageSpace::Indexed { .. } => "Indexed".to_string(),
        ImageSpace::Separation { .. } => "Separation".to_string(),
        ImageSpace::DeviceN { .. } => "DeviceN".to_string(),
        ImageSpace::Unreadable { family } => String::from_utf8_lossy(family).into_owned(),
    }
}

/// The name an image's `iCCP` chunk gives its profile (11.3.3.3: "any
/// convenient name for referring to the profile").
const PROFILE_NAME: &[u8] = b"ICC profile";

/// Sample `index` of a row of samples `bits` wide each, 1 to 16, packed most
/// significant first and big-endian across bytes (8.9.3, 7.2); a sample past
/// the row reads 0.
pub(crate) fn sample_at(row: &[u8], index: usize, bits: u8) -> u16 {
    match bits {
        8 => u16::from(row.get(index).copied().unwrap_or(0)),
        16 => u16::from_be_bytes([
            row.get(index * 2).copied().unwrap_or(0),
            row.get(index * 2 + 1).copied().unwrap_or(0),
        ]),
        _ => {
            let bits = usize::from(bits.clamp(1, 16));
            let start = index * bits;
            (start..start + bits).fold(0u16, |value, bit| {
                let byte = row.get(bit / 8).copied().unwrap_or(0);
                (value << 1) | u16::from((byte >> (7 - bit % 8)) & 1)
            })
        }
    }
}

/// Has the sample that [`sample_at`] reads be `value`, as many bits of it as one has.
pub(crate) fn set_sample(row: &mut [u8], index: usize, bits: u8, value: u16) {
    let mut put = |at: usize, value: u8, mask: u8| {
        if let Some(byte) = row.get_mut(at) {
            *byte = (*byte & !mask) | (value & mask);
        }
    };
    let [high, low] = value.to_be_bytes();
    match bits {
        8 => put(index, low, 0xff),
        16 => {
            put(index * 2, high, 0xff);
            put(index * 2 + 1, low, 0xff);
        }
        _ => {
            let bits = usize::from(bits.clamp(1, 16));
            for bit in 0..bits {
                let (at, shift) = (index * bits + bit, bits - 1 - bit);
                let is_set = (value >> shift) & 1 == 1;
                let mask = 0x80 >> (at % 8);
                put(at / 8, if is_set { mask } else { 0 }, mask);
            }
        }
    }
}

impl Listing<'_> {
    /// An image no codec coded, as a PNG of its samples at their own depth
    /// ([`Page::image_file`]).
    fn png(&self, image: &PageImage) -> Result<ImageFile, ImageFileRefusal> {
        let doc = &self.page.doc;
        let bits = image.bits_per_component;
        let (width, height) = (image.width, image.height);
        let mut not_carried = Vec::new();
        if !decode_is_default(image) {
            not_carried.push(NotCarried::Decode);
        }

        // The colour type and what goes beside the samples: a palette's
        // entries, three bytes each, and the profile.
        let mut palette = Vec::new();
        let mut profile = None;
        let (base, indexed) = match image.sample_space() {
            // An image mask's samples are its bits (8.9.6.2), and an image
            // that names no space is read as grey, as the renderer reads it.
            _ if image.stencil => (Base::Grey, None),
            None => (Base::Grey, None),
            Some(ImageSpace::Indexed { base, high, lookup }) => {
                let of = carried(base).map_err(ImageFileRefusal::Space)?;
                // 11.3.3.3: an indexed PNG's profile is an RGB one, since its
                // palette's entries are; a grey base's profile is not one.
                match (of.base, of.profile) {
                    (Base::Grey, Some(_)) => not_carried.push(NotCarried::ColorSpace),
                    (_, carried) => profile = carried,
                }
                not_carried.extend(of.unstated);
                (of.base, Some((*high, lookup.as_slice())))
            }
            Some(space) => {
                let of = carried(space).map_err(ImageFileRefusal::Space)?;
                profile = of.profile;
                not_carried.extend(of.unstated);
                (of.base, None)
            }
        };
        let channels: usize = match (indexed, base) {
            (Some(_), _) | (None, Base::Grey) => 1,
            (None, Base::Rgb) => 3,
        };
        let row_bits = (width as usize).saturating_mul(channels * usize::from(bits));
        let row_bytes = row_bits.div_ceil(8);
        // The listing keeps a short stream's samples as they came (8.9.3),
        // and a PNG's rows are whole: a file of fewer would invent the rest.
        let whole = |samples: &[u8], row_bytes: usize| {
            row_bytes
                .checked_mul(height as usize)
                .is_some_and(|need| samples.len() >= need)
        };
        if !whole(&image.samples, row_bytes) {
            return Err(ImageFileRefusal::Png(format!(
                "{} bytes of samples, {} needed",
                image.samples.len(),
                row_bytes.saturating_mul(height as usize)
            )));
        }

        if let Some((high, lookup)) = indexed {
            // 8.6.6.3: an index past `hival` is drawn as `hival`, so a sample
            // past the table is given that entry, which keeps the file one a
            // reader opens (11.2.3) and its picture the page's.
            let largest = (0..height as usize)
                .flat_map(|y| {
                    let row = image.samples.get(y * row_bytes..(y + 1) * row_bytes);
                    (0..width as usize).map(move |x| row.map_or(0, |row| sample_at(row, x, bits)))
                })
                .max()
                .unwrap_or(0);
            // No more entries than the depth indexes (11.2.3).
            let entries = (usize::from(high) + 1)
                .max(usize::from(largest) + 1)
                .min(1 << bits);
            let per = if base == Base::Grey { 1 } else { 3 };
            for entry in 0..entries {
                let at = entry.min(usize::from(high)) * per;
                let value = |k: usize| lookup.get(at + k).copied().unwrap_or(0);
                if per == 1 {
                    palette.extend_from_slice(&[value(0); 3]);
                } else {
                    palette.extend_from_slice(&[value(0), value(1), value(2)]);
                }
            }
        }

        // 1, 2 and 4 bits a sample have no truecolour type: each is widened
        // to 8, exactly, since 255 is a multiple of 1, 3 and 15.
        let widened = indexed.is_none() && base == Base::Rgb && matches!(bits, 1 | 2 | 4);
        let depth = if widened { 8 } else { bits };
        let widen = |v: u16| -> u16 { v * 255 / ((1u16 << bits) - 1) };

        // The soft mask as alpha, where it is the image's size and depth and
        // says nothing of a matte (11.6.5.3).
        let matte = image
            .soft_mask
            .as_deref()
            .and_then(|soft| soft.reference)
            .and_then(|reference| doc.get(reference).ok())
            .is_some_and(|object| {
                object
                    .as_dict()
                    .is_some_and(|mask| mask.get(doc.intern(b"Matte")).is_some())
            });
        let alpha = image.soft_mask.as_deref().filter(|soft| {
            indexed.is_none()
                && !widened
                && !image.stencil
                && matches!(bits, 8 | 16)
                && !matte
                && soft.refused.is_none()
                && soft.components == 1
                && (soft.width, soft.height, soft.bits_per_component) == (width, height, bits)
                && whole(
                    &soft.samples,
                    (width as usize)
                        .saturating_mul(usize::from(bits))
                        .div_ceil(8),
                )
        });

        // A colour key as `tRNS`, where it says one thing and the file has no
        // alpha of its own.
        let mut transparency = None;
        let mut key_carried = false;
        if let (Some(ImageMask::ColorKey(ranges)), None) = (&image.mask, alpha) {
            let top = u32::from(u16::MAX >> (16 - u32::from(bits)));
            if indexed.is_some() {
                if let Some(&(low, high)) = ranges.first() {
                    let entries = palette.len() / 3;
                    let alphas = (0..entries)
                        .map(|index| {
                            let index = index as u32;
                            if (low..=high).contains(&index) {
                                0
                            } else {
                                255
                            }
                        })
                        .collect();
                    transparency = Some(tinker_pdf_filters::PngTransparency::Palette(alphas));
                    key_carried = true;
                }
            } else if ranges.len() == channels && ranges.iter().all(|(low, high)| low == high) {
                let at = |c: usize| ranges[c].0;
                if (0..channels).any(|c| at(c) > top) {
                    // No sample reaches the key, so it masks nothing.
                    key_carried = true;
                } else {
                    let value = |c: usize| {
                        let v = at(c) as u16;
                        if widened {
                            widen(v)
                        } else {
                            v
                        }
                    };
                    transparency = Some(if base == Base::Grey {
                        tinker_pdf_filters::PngTransparency::Grey(value(0))
                    } else {
                        tinker_pdf_filters::PngTransparency::Rgb(value(0), value(1), value(2))
                    });
                    key_carried = true;
                }
            }
        }
        if image.mask.is_some() && !key_carried {
            not_carried.push(NotCarried::Mask);
        }
        if image.soft_mask.is_some() && alpha.is_none() {
            not_carried.push(NotCarried::SoftMask);
            if matte {
                not_carried.push(NotCarried::Matte);
            }
        }
        if image.stencil {
            not_carried.push(NotCarried::StencilPaint);
        }

        let colour_type = match (indexed, base, alpha) {
            (Some(_), ..) => 3,
            (None, Base::Grey, None) => 0,
            (None, Base::Grey, Some(_)) => 4,
            (None, Base::Rgb, None) => 2,
            (None, Base::Rgb, Some(_)) => 6,
        };
        let format = tinker_pdf_filters::PngFormat {
            width,
            height,
            colour_type,
            bit_depth: depth,
            palette: &palette,
            transparency: transparency.as_ref(),
            profile: profile.map(|profile| tinker_pdf_filters::PngProfile {
                name: PROFILE_NAME,
                profile,
            }),
        };
        let refused =
            |why: tinker_pdf_filters::PngEncodeError| ImageFileRefusal::Png(why.to_string());
        let mut bytes = Vec::new();
        let mut writer =
            tinker_pdf_filters::PngWriter::with_format(&format, &mut bytes).map_err(refused)?;
        if alpha.is_none() && !widened {
            // The samples are the rows, as they are.
            writer
                .rows(
                    &tinker_pdf_filters::PngRows {
                        rows: height,
                        stride: row_bytes,
                        data: &image.samples,
                    },
                    &mut bytes,
                )
                .map_err(refused)?;
        } else {
            // A row at a time, so a widened or an interleaved image holds one
            // row of its own beside the samples.
            let size = usize::from(bits / 8);
            let mask_row = width as usize * size;
            let mut row = Vec::new();
            for y in 0..height as usize {
                let samples = image
                    .samples
                    .get(y * row_bytes..(y + 1) * row_bytes)
                    .unwrap_or_default();
                row.clear();
                match alpha {
                    Some(soft) => {
                        let mask = soft
                            .samples
                            .get(y * mask_row..(y + 1) * mask_row)
                            .unwrap_or_default();
                        for x in 0..width as usize {
                            let pixel = x * channels * size;
                            row.extend_from_slice(
                                samples
                                    .get(pixel..pixel + channels * size)
                                    .unwrap_or_default(),
                            );
                            row.extend_from_slice(
                                mask.get(x * size..(x + 1) * size).unwrap_or_default(),
                            );
                        }
                    }
                    None => {
                        for index in 0..width as usize * 3 {
                            row.push(widen(sample_at(samples, index, bits)) as u8);
                        }
                    }
                }
                writer
                    .rows(
                        &tinker_pdf_filters::PngRows {
                            rows: 1,
                            stride: row.len(),
                            data: &row,
                        },
                        &mut bytes,
                    )
                    .map_err(refused)?;
            }
        }
        writer.finish(&mut bytes).map_err(refused)?;
        Ok(ImageFile {
            kind: ImageFileKind::Png,
            bytes,
            not_carried,
        })
    }
}

/// Which file of the JP2 family a `/JPXDecode` stream's bytes are: a bare
/// codestream where they do not open with the JP2 signature box (the
/// decoder took them, so they open with SOC), and otherwise a JPX file where
/// the file-type box that follows the signature (T.800 I.5.2) names the brand
/// `jpx ` and a JP2 file where it names another.
fn jpx_kind(input: &[u8]) -> ImageFileKind {
    if !input.starts_with(&JP2_SIGNATURE) {
        return ImageFileKind::J2c;
    }
    match (input.get(16..20), input.get(20..24)) {
        (Some(b"ftyp"), Some(b"jpx ")) => ImageFileKind::Jpf,
        _ => ImageFileKind::Jp2,
    }
}

/// The codec a route passes through, by its filter's name.
fn codec_name(route: Route) -> &'static str {
    match route {
        Route::Jpeg => "DCTDecode",
        Route::Jpx => "JPXDecode",
        Route::Fax => "CCITTFaxDecode",
        Route::Jbig2 => "JBIG2Decode",
    }
}

/// Table 90's default `/Decode` for `image`: `[0 1]` for a stencil mask and
/// for each component of a space but these, `[0 2^b − 1]` for an `/Indexed`
/// space at `b` bits a sample, and `L*` over `0..100` and `a*` and `b*` over
/// the space's `/Range` for `/Lab` — as the renderer reads a missing one.
fn default_decode(image: &PageImage) -> Vec<(f64, f64)> {
    if image.stencil {
        return vec![(0.0, 1.0)];
    }
    match &image.color_space {
        Some(ImageSpace::Indexed { .. }) => {
            let top = (1u32 << u32::from(image.bits_per_component.min(16))) - 1;
            vec![(0.0, f64::from(top))]
        }
        Some(ImageSpace::Lab { range, .. }) => {
            vec![(0.0, 100.0), (range[0], range[1]), (range[2], range[3])]
        }
        Some(space) => {
            vec![(0.0, 1.0); usize::from(space.components().unwrap_or(image.components))]
        }
        None => vec![(0.0, 1.0); usize::from(image.components)],
    }
}

/// Whether `image`'s `/Decode` is its space's default, or absent.
fn decode_is_default(image: &PageImage) -> bool {
    image
        .decode
        .iter()
        .zip(default_decode(image))
        .all(|(written, default)| *written == default)
}

/// Whether `image` is one value a pixel under `/Decode [1 0]`, which turns
/// its reading over (8.9.5.2).
fn decode_reversed(image: &PageImage) -> bool {
    image.components == 1 && image.decode.first() == Some(&(1.0, 0.0))
}

/// The lengths in default user space of a placement's two axes (8.9.5.2):
/// it draws the image's unit square through `[a b c d e f]`, so its `x` axis
/// is `√(a² + b²)` long and its `y` axis `√(c² + d²)` — a square root of a
/// sum of squares, which IEEE 754 rounds exactly, and not `hypot`, which it
/// does not (ruling 4).
///
/// The one measure of a placement: [`PageImage::resolutions`] and the save's
/// resolution cap (`recode.rs`'s `Shortest`) both take their lengths here,
/// each then in inches of the page's `/UserUnit` ([`Page::user_unit`]).
pub(crate) fn placement_axes(placement: &[f64; 6]) -> (f64, f64) {
    let [a, b, c, d, _, _] = *placement;
    ((a * a + b * b).sqrt(), (c * c + d * d).sqrt())
}

/// An image of `width` by `height` samples placed by `placement` on a page
/// whose unit of default user space is `unit` seventy-seconds of an inch
/// (7.7.3.3): its samples an inch along its own `x` and `y` axes, or `None`
/// where an axis is degenerate or a number is not finite.
fn placement_resolution(
    width: u32,
    height: u32,
    placement: &[f64; 6],
    unit: f64,
) -> Option<(f64, f64)> {
    let (x, y) = placement_axes(placement);
    let across = f64::from(width) * 72.0 / (x * unit);
    let up = f64::from(height) * 72.0 / (y * unit);
    (across.is_finite() && up.is_finite() && across > 0.0 && up > 0.0).then_some((across, up))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A document of `objects`, numbered from one, the first its catalog.
    fn pdf(objects: &[Vec<u8>]) -> Vec<u8> {
        let mut out = b"%PDF-1.7\n".to_vec();
        let mut offsets = Vec::with_capacity(objects.len());
        for (index, object) in objects.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
            out.extend_from_slice(object);
            out.extend_from_slice(b"\nendobj\n");
        }
        let xref = out.len();
        out.extend_from_slice(
            format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
        );
        for offset in offsets {
            out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
                objects.len() + 1
            )
            .as_bytes(),
        );
        out
    }

    /// A stream object of `entries` holding `data`.
    fn stream(entries: &str, data: &[u8]) -> Vec<u8> {
        let mut out = format!("<< {entries} /Length {} >>\nstream\n", data.len()).into_bytes();
        out.extend_from_slice(data);
        out.extend_from_slice(b"\nendstream");
        out
    }

    /// **The image blocks' walk decodes no sample** (FT-17.11): the walk
    /// `Page::image_blocks` reads lists the images `Page::images` lists, an
    /// XObject with a soft mask and an inline image, with the same sizes
    /// and placements, and decodes neither: no samples, no mask, no
    /// refusal; and the blocks are those placements' unit squares.
    #[test]
    fn the_image_blocks_walk_decodes_no_sample() {
        let bytes = pdf(&[
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] \
              /Resources << /XObject << /Im0 5 0 R >> >> /Contents 4 0 R >>"
                .to_vec(),
            stream(
                "",
                b"q 10 0 0 20 30 40 cm /Im0 Do Q\nBI /W 2 /H 1 /CS /G /BPC 8 ID ab EI",
            ),
            stream(
                "/Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace /DeviceGray \
                 /BitsPerComponent 8 /SMask 6 0 R",
                b"wxyz",
            ),
            stream(
                "/Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace /DeviceGray \
                 /BitsPerComponent 8",
                b"1234",
            ),
        ]);
        let doc = crate::Document::open(bytes).expect("it opens");
        let page = doc.page(0).expect("a page");
        let decoded = page.images();
        let described = page.images_undecoded();
        assert_eq!(decoded.len(), 2);
        assert_eq!(described.len(), 2);
        assert_eq!(decoded[0].samples, b"wxyz");
        assert!(decoded[0].soft_mask.is_some());
        assert_eq!(decoded[1].samples, b"ab");
        for (listed, unsampled) in decoded.iter().zip(&described) {
            assert_eq!(
                (listed.width, listed.height, &listed.placements),
                (unsampled.width, unsampled.height, &unsampled.placements)
            );
            assert!(unsampled.samples.is_empty());
            assert!(unsampled.soft_mask.is_none() && unsampled.mask.is_none());
            assert!(unsampled.refused.is_none() && unsampled.warnings.is_empty());
        }
        assert_eq!(
            page.image_blocks(),
            [
                tinker_pdf_content::ImageBlock {
                    bbox: (30.0, 40.0, 40.0, 60.0),
                    matrix: [10.0, 0.0, 0.0, 20.0, 30.0, 40.0],
                    width: 2,
                    height: 2,
                },
                tinker_pdf_content::ImageBlock {
                    bbox: (0.0, 0.0, 1.0, 1.0),
                    matrix: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
                    width: 2,
                    height: 1,
                },
            ]
        );
    }

    /// **A cell painted a thousand times is walked once** (FT-28.1): a page
    /// that fills a thousand rectangles with one tiling pattern, whose cell
    /// draws an image named in the pattern's own `/Resources`, walks the
    /// cell once and lists the image once, with one placement — the origin
    /// cell's, its `/Matrix` onto the page's default space — drawn by that
    /// pattern at its steps.
    #[test]
    fn a_cell_painted_a_thousand_times_is_walked_once() {
        let content: String = std::iter::once("/Pattern cs /P0 scn\n".to_owned())
            .chain((0..1000).map(|k| format!("{} {} 1 1 re f\n", k % 40, k / 40)))
            .collect();
        let bytes = pdf(&[
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] \
              /Resources << /Pattern << /P0 5 0 R >> >> /Contents 4 0 R >>"
                .to_vec(),
            stream("", content.as_bytes()),
            stream(
                "/Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 10 10] \
                 /XStep 10 /YStep 12 /Matrix [2 0 0 2 5 7] \
                 /Resources << /XObject << /Im0 6 0 R >> >>",
                b"q 10 0 0 10 0 0 cm /Im0 Do Q",
            ),
            stream(
                "/Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceGray \
                 /BitsPerComponent 8",
                &[0x80],
            ),
        ]);
        let doc = crate::Document::open(bytes).expect("it opens");
        let page = doc.page(0).expect("a page");
        CELL_WALKS.with(|walks| walks.set(0));
        let images = page.images();
        assert_eq!(CELL_WALKS.with(std::cell::Cell::get), 1, "walked once");
        assert_eq!(images.len(), 1);
        let image = &images[0];
        assert_eq!(image.placements, [[20.0, 0.0, 0.0, 20.0, 5.0, 7.0]]);
        assert_eq!(
            image.paths,
            [ImagePath::TilingCell {
                pattern: ObjRef { num: 5, gen: 0 },
                xstep: 10.0,
                ystep: 12.0,
            }]
        );
    }

    /// **A cell with no `/Resources` names its image in the painting scope**
    /// (FT-28.1, 8.7.3.2): a pattern that brings none, painted by the page,
    /// draws the image the page's `/XObject` names; selected and never
    /// painted, it draws nothing and lists nothing; and a cell that paints
    /// with its own pattern is walked once.
    #[test]
    fn a_cell_with_no_resources_names_its_image_in_the_painting_scope() {
        let document = |content: &[u8]| {
            pdf(&[
                b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
                b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
                b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] \
                  /Resources << /Pattern << /P0 5 0 R >> /XObject << /Im0 6 0 R >> >> \
                  /Contents 4 0 R >>"
                    .to_vec(),
                stream("", content),
                stream(
                    "/Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1 \
                     /BBox [0 0 10 10] /XStep 10 /YStep 10",
                    b"/Pattern cs /P0 scn 0 0 10 10 re f q 5 0 0 5 1 2 cm /Im0 Do Q",
                ),
                stream(
                    "/Type /XObject /Subtype /Image /Width 1 /Height 1 \
                     /ColorSpace /DeviceGray /BitsPerComponent 8",
                    &[0x40],
                ),
            ])
        };
        let painted = crate::Document::open(document(b"/Pattern cs /P0 scn 0 0 50 50 re f"))
            .expect("it opens");
        CELL_WALKS.with(|walks| walks.set(0));
        let images = painted.page(0).expect("a page").images();
        assert_eq!(
            CELL_WALKS.with(std::cell::Cell::get),
            1,
            "its own paint walks nothing"
        );
        assert_eq!(images.len(), 1);
        assert_eq!(images[0].name, b"Im0");
        assert_eq!(images[0].placements, [[5.0, 0.0, 0.0, 5.0, 1.0, 2.0]]);
        assert!(matches!(
            images[0].paths.as_slice(),
            [ImagePath::TilingCell { pattern, .. }] if *pattern == ObjRef { num: 5, gen: 0 }
        ));

        let selected = crate::Document::open(document(b"/Pattern cs /P0 scn")).expect("it opens");
        assert!(selected.page(0).expect("a page").images().is_empty());
    }

    /// **A mask's group places its image each time a `gs` runs it**
    /// (FT-28.2): a page that sets one soft mask at two transforms, and a
    /// tiling cell it paints with that sets it again, lists the group's image
    /// once with three placements — each the group's `cm` at the CTM of the
    /// `gs` that ran it, the cell's at the cell's origin — each drawn by the
    /// group, the innermost of what was running.
    #[test]
    fn a_mask_group_places_its_image_each_time_a_gs_runs_it() {
        let bytes = pdf(&[
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] \
              /Resources << /ExtGState << /GS0 5 0 R >> /Pattern << /P0 7 0 R >> >> \
              /Contents 4 0 R >>"
                .to_vec(),
            stream(
                "",
                b"q 1 0 0 1 10 0 cm /GS0 gs Q q 1 0 0 1 20 0 cm /GS0 gs Q \
                  /Pattern cs /P0 scn 0 0 50 50 re f",
            ),
            b"<< /Type /ExtGState /SMask << /Type /Mask /S /Luminosity /G 6 0 R >> >>".to_vec(),
            stream(
                "/Type /XObject /Subtype /Form /BBox [0 0 10 10] \
                 /Group << /S /Transparency /CS /DeviceGray >> \
                 /Resources << /XObject << /Im0 8 0 R >> >>",
                b"q 2 0 0 2 0 0 cm /Im0 Do Q",
            ),
            stream(
                "/Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 10 10] \
                 /XStep 10 /YStep 10 /Matrix [1 0 0 1 3 4] \
                 /Resources << /ExtGState << /GS0 5 0 R >> >>",
                b"/GS0 gs",
            ),
            stream(
                "/Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceGray \
                 /BitsPerComponent 8",
                &[0x60],
            ),
        ]);
        let doc = crate::Document::open(bytes).expect("it opens");
        let images = doc.page(0).expect("a page").images();
        assert_eq!(images.len(), 1, "{images:#?}");
        assert_eq!(
            images[0].placements,
            [
                [2.0, 0.0, 0.0, 2.0, 10.0, 0.0],
                [2.0, 0.0, 0.0, 2.0, 20.0, 0.0],
                [2.0, 0.0, 0.0, 2.0, 3.0, 4.0],
            ]
        );
        let group = ImagePath::SoftMask {
            group: ObjRef { num: 6, gen: 0 },
        };
        assert_eq!(images[0].paths, [group, group, group]);
    }

    /// **A `/JPXDecode` stream's first boxes say which file it is** (FT-29.5):
    /// SOC opens a bare codestream; the JP2 signature box a file of the JP2
    /// family, a JPX file where the file-type box after it names the brand
    /// `jpx ` and a JP2 file where it names `jp2 ` or comes cut short.
    #[test]
    fn a_jpx_streams_first_boxes_say_which_file_it_is() {
        let file = |brand: &[u8]| {
            let mut out = JP2_SIGNATURE.to_vec();
            out.extend_from_slice(&[0, 0, 0, 20]);
            out.extend_from_slice(b"ftyp");
            out.extend_from_slice(brand);
            out.extend_from_slice(&[0, 0, 0, 0]);
            out.extend_from_slice(b"jp2 ");
            out
        };
        assert_eq!(jpx_kind(&[0xFF, 0x4F, 0xFF, 0x51]), ImageFileKind::J2c);
        assert_eq!(jpx_kind(&file(b"jp2 ")), ImageFileKind::Jp2);
        assert_eq!(jpx_kind(&file(b"jpx ")), ImageFileKind::Jpf);
        assert_eq!(jpx_kind(&file(b"jpx ")[..18]), ImageFileKind::Jp2);
    }

    /// **A `/Decode` is its space's default where Table 90 says** (FT-29.5):
    /// `[0 1]` a component, an `/Indexed` space's index range at its depth,
    /// `/Lab`'s `L*` and `/Range`, and a stencil's `[0 1]`; an absent one is
    /// the default, and a reversal is one value a pixel turned over.
    #[test]
    fn a_decode_is_its_spaces_default_where_table_90_says() {
        let image = |space: Option<ImageSpace>, bits: u8, components: u8, decode: &[(f64, f64)]| {
            PageImage {
                reference: None,
                name: Vec::new(),
                width: 1,
                height: 1,
                bits_per_component: bits,
                components,
                stencil: space.is_none() && components == 1 && bits == 1,
                color_space: space,
                substituted_space: None,
                decode: decode.to_vec(),
                samples: Vec::new(),
                codec: SampleCodec::Stream,
                mask: None,
                soft_mask: None,
                opacity: None,
                placements: Vec::new(),
                paths: Vec::new(),
                sequences: Vec::new(),
                artifacts: Vec::new(),
                shown: Vec::new(),
                resolutions: Vec::new(),
                stated: PictureShown::default(),
                refused: None,
                warnings: Vec::new(),
            }
        };
        let indexed = || ImageSpace::Indexed {
            base: Box::new(ImageSpace::DeviceRgb),
            high: 3,
            lookup: Vec::new(),
        };
        let lab = ImageSpace::Lab {
            white: [0.9505, 1.0, 1.089],
            range: [-50.0, 50.0, -60.0, 60.0],
        };
        for (what, image, default) in [
            ("none", image(Some(ImageSpace::DeviceRgb), 8, 3, &[]), true),
            (
                "RGB",
                image(Some(ImageSpace::DeviceRgb), 8, 3, &[(0.0, 1.0); 3]),
                true,
            ),
            (
                "RGB reversed",
                image(Some(ImageSpace::DeviceRgb), 8, 3, &[(1.0, 0.0); 3]),
                false,
            ),
            ("indexed", image(Some(indexed()), 2, 1, &[(0.0, 3.0)]), true),
            (
                "indexed as a fraction",
                image(Some(indexed()), 2, 1, &[(0.0, 1.0)]),
                false,
            ),
            (
                "Lab",
                image(
                    Some(lab.clone()),
                    8,
                    3,
                    &[(0.0, 100.0), (-50.0, 50.0), (-60.0, 60.0)],
                ),
                true,
            ),
            (
                "Lab as fractions",
                image(Some(lab), 8, 3, &[(0.0, 1.0); 3]),
                false,
            ),
            ("a stencil", image(None, 1, 1, &[(0.0, 1.0)]), true),
            (
                "a stencil reversed",
                image(None, 1, 1, &[(1.0, 0.0)]),
                false,
            ),
        ] {
            assert_eq!(decode_is_default(&image), default, "{what}");
        }
        let grey = |decode: &[(f64, f64)]| image(Some(ImageSpace::DeviceGray), 1, 1, decode);
        assert!(decode_reversed(&grey(&[(1.0, 0.0)])));
        assert!(!decode_reversed(&grey(&[(0.0, 1.0)])));
        assert!(!decode_reversed(&grey(&[])));
    }

    /// **A placement's resolution is its samples over its axes in inches**
    /// (FT-29.5, the fax's TIFF): an image of 300 by 200 samples drawn 72 by
    /// 144 points is 300 by 100 samples an inch, turned a quarter or mirrored
    /// the same, on a page of `/UserUnit 2` half that; and a placement with a
    /// degenerate axis or a number that is not finite has none.
    #[test]
    fn a_placements_resolution_is_its_samples_over_its_axes_in_inches() {
        let at = |placement: [f64; 6], unit: f64| placement_resolution(300, 200, &placement, unit);
        assert_eq!(
            at([72.0, 0.0, 0.0, 144.0, 5.0, 7.0], 1.0),
            Some((300.0, 100.0))
        );
        assert_eq!(
            at([0.0, 72.0, -144.0, 0.0, 0.0, 0.0], 1.0),
            Some((300.0, 100.0))
        );
        assert_eq!(
            at([-72.0, 0.0, 0.0, -144.0, 0.0, 0.0], 1.0),
            Some((300.0, 100.0))
        );
        assert_eq!(
            at([72.0, 0.0, 0.0, 144.0, 0.0, 0.0], 2.0),
            Some((150.0, 50.0))
        );
        assert_eq!(at([72.0, 0.0, 0.0, 0.0, 0.0, 0.0], 1.0), None);
        assert_eq!(at([f64::NAN, 0.0, 0.0, 144.0, 0.0, 0.0], 1.0), None);
    }
}
