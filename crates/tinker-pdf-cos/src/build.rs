//! Building documents (phase 12).
//!
//! A thin authoring layer over the writer: pages, content, fonts, metadata and
//! an outline. It deliberately does no layout — placing what a caller already
//! positioned is this crate's business, and composing paragraphs is not.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};
use std::sync::Arc;

use tinker_pdf_crypto::sha2::sha256;
use tinker_pdf_filters::{CcittParams, ImageOrientation};
use tinker_pdf_font::cmap::CodespaceRange;
use tinker_pdf_font::variation::Instance;
use tinker_pdf_font::Standard14;

use crate::dest::DestKind;
use crate::edit::byte_file_name;
use crate::extensions::DeveloperExtension;
use crate::name::{Name, NameTable};
use crate::object::{Dict, ObjRef, Object, PdfString};
use crate::outline::OutlineStyle;
use crate::text_string::encode_text_string;
use crate::write::{rewrite, ObjectSet, StreamData, WriteOptions};

mod archival_image;
mod cjk;
mod content_text;
mod draw;
pub(crate) mod image;
mod image_pages;
mod inks;
mod layers;
mod placed;
mod scope;
mod shown;
mod stream;
mod structure;
mod text;

pub use cjk::{CjkFont, CjkFontError};
pub use draw::{Fill, LineCap, LineJoin, Path, PathStyle, Stroke, QUARTER_ARC};
#[doc(hidden)]
pub use image_pages::page_unit;
pub use image_pages::{ImagePages, ImagePagesError, ImagePagesProblem};
pub use inks::{DotGain, MixingHints, NewSpectralData, ProfileReference, Solidity};
use scope::{Numbers, Scoped};
#[doc(hidden)]
pub use scope::{Scope, WrittenImage};
pub use stream::StreamedBuilder;
use stream::{Keyed, PageFonts, Pages};
use text::{text_width, Code, SimpleFont, TextRun};

/// Image data to embed.
///
/// **`#[non_exhaustive]`**, from gap 29 milestone 4. A caller outside this
/// workspace matches with a wildcard arm, so the next image shape is an
/// addition rather than a break. It is marked here rather than when it is next
/// needed because marking it later costs the same break again for nothing, and
/// gaps 30 and 31 each expect to add one.
///
/// Samples of a caller's own, and as many as there are of a size that they are said to be of:
///
/// ```
/// use tinker_pdf_cos::{DocumentBuilder, ImageData};
///
/// let flag = ImageData::Gray8 { width: 4, height: 2, data: &[0, 255, 0, 255, 255, 0, 255, 0] };
/// let torn = ImageData::Rgb8 { width: 4, height: 2, data: &[0; 8] };
/// let mut builder = DocumentBuilder::new();
/// assert!(builder.add_image(b"Flag", &flag));
/// assert!(!builder.add_image(b"Torn", &torn), "it would take 24");
/// builder.add_page(200.0, 100.0, |page| page.image(b"Flag", 20.0, 20.0, 120.0, 60.0));
/// ```
#[derive(Clone, Copy)]
#[non_exhaustive]
pub enum ImageData<'a> {
    /// JPEG bytes, placed **as they are**.
    ///
    /// Never re-encoded: recompression is generational quality loss the
    /// caller cannot undo, and one who wants different quality can decode and
    /// re-add. A file of four components under Adobe's marker holds the
    /// complement of its ink (ISO/IEC 10918-6, 6.5.3), and is placed under
    /// the `/Decode` that says so.
    Jpeg(&'a [u8]),
    /// Eight-bit RGB, three bytes per pixel, row-major from the top.
    Rgb8 {
        /// Width in pixels.
        width: u32,
        /// Height in pixels.
        height: u32,
        /// The samples.
        data: &'a [u8],
    },
    /// Eight-bit greyscale, one byte per pixel.
    Gray8 {
        /// Width in pixels.
        width: u32,
        /// Height in pixels.
        height: u32,
        /// The samples.
        data: &'a [u8],
    },
    /// Bytes that are **already** in the encoding their dictionary declares.
    ///
    /// [`ImageData::Jpeg`] is this idea for one codec: place the bytes, name
    /// the filter, do no pixel work. This generalises it, and gap 29 is why —
    /// a CBZ synthesises every page at open, so whatever a page holds is held
    /// for the whole document. Decoding each PNG to [`ImageData::Rgb8`] would
    /// cost *w x h x 3* a page, about 3.6 GB for a 200-page archive at
    /// 2000 x 3000; passing the compressed bytes through keeps the peak a
    /// small multiple of the archive's own size, and that multiple is a
    /// constant rather than a function of the pixel count.
    ///
    /// It works at all because a non-interlaced PNG's IDAT **is** a
    /// `/FlateDecode` stream with `/Predictor 15`, byte for byte: PDF's
    /// `/Predictor` is PNG 9.2's row-filter specification adopted wholesale,
    /// down to the per-row tag and the `ceil(colors x bpc / 8)` left-neighbour
    /// offset floored at one.
    ///
    /// The writer never re-encodes these bytes, unless a save is asked to undo
    /// filters ([`WriteOptions::undo_filters`]), and that is a contract rather
    /// than an accident: `maybe_compress` declines any stream whose dictionary
    /// already declares a `/Filter`, and
    /// `a_stream_that_already_declares_a_filter_is_handed_through_untouched`
    /// holds it there.
    Compressed(CompressedImage<'a>),
    /// A page of a JBIG2 file, placed **as it is** too, with the segments it
    /// shares with others beside it: an image of one bit a sample in
    /// `/DeviceGray`, which the filter decodes to 0 for black (7.4.7).
    Jbig2(Jbig2Image<'a>),
}

/// A device colour space, which is all an `/Indexed` base may be here.
///
/// 8.6.6.3 forbids an `/Indexed` whose base is itself `/Indexed`, and this
/// writer writes an `/Indexed` over a device space only — its CIE-based,
/// `/Separation` and `/DeviceN` spaces are not offered as bases — so the three
/// device families are the whole of it, and the restriction is the
/// specification's rather than an invention.
///
/// How many colours a palette has, by the space that they are in:
///
/// ```
/// use tinker_pdf_cos::DeviceSpace;
///
/// let palette = [255, 255, 255, 200, 30, 30]; // White and a red, or six greys.
/// let count = |space: DeviceSpace| palette.len() / space.components() as usize;
/// assert_eq!((count(DeviceSpace::Rgb), count(DeviceSpace::Gray)), (2, 6));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DeviceSpace {
    /// `/DeviceGray`.
    Gray,
    /// `/DeviceRGB`.
    Rgb,
    /// `/DeviceCMYK`.
    Cmyk,
}

impl DeviceSpace {
    /// Colour components per sample: 8.6.4's own counts.
    #[must_use]
    pub const fn components(self) -> u32 {
        match self {
            DeviceSpace::Gray => 1,
            DeviceSpace::Rgb => 3,
            DeviceSpace::Cmyk => 4,
        }
    }

    pub(crate) const fn pdf_name(self) -> &'static [u8] {
        match self {
            DeviceSpace::Gray => b"DeviceGray",
            DeviceSpace::Rgb => b"DeviceRGB",
            DeviceSpace::Cmyk => b"DeviceCMYK",
        }
    }
}

/// The `/ColorSpace` of a [`CompressedImage`] — the set this writer can emit.
///
/// A rule of two colours, which takes a bit a sample whatever its colours are made of:
///
/// ```
/// use tinker_pdf_cos::{
///     CompressedImage, DeviceSpace, DocumentBuilder, ImageColorSpace, ImageData,
/// };
///
/// let color_space =
///     ImageColorSpace::Indexed { base: DeviceSpace::Rgb, lookup: &[255, 255, 255, 200, 30, 30] };
/// let row = |width: u32, bits: u32| (width * color_space.components() * bits).div_ceil(8);
/// assert_eq!(row(12, 1), 2);
///
/// let mut builder = DocumentBuilder::new();
/// let rule = CompressedImage {
///     width: 12,
///     height: 1,
///     bits_per_component: 1,
///     color_space,
///     filter: None,
///     data: &[0b1010_1010, 0b1010_0000],
///     color_key_mask: None,
///     soft_mask: None,
/// };
/// assert!(builder.add_image(b"Rule", &ImageData::Compressed(rule)));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageColorSpace<'a> {
    /// `/DeviceGray`.
    DeviceGray,
    /// `/DeviceRGB`.
    DeviceRgb,
    /// `/DeviceCMYK`.
    DeviceCmyk,
    /// A registered `/ICCBased` space, by the resource name
    /// [`DocumentBuilder::add_icc_color_space`] gave it (8.6.5.5).
    ///
    /// The image's `/ColorSpace` is written as a reference to the registered
    /// space's own `[/ICCBased stream]` array, which is what lets one embedded
    /// profile serve a page's operators and its images alike instead of being
    /// copied into each. **Not as the resource name**: Table 89 makes an
    /// image's `/ColorSpace` a colour space, and only a content stream's `cs`
    /// looks a name up in `/Resources` (8.6.3). Until September 2026 the name
    /// was written, and this repository's reader drew the samples as grey. An
    /// image naming a resource no `/ICCBased` space was registered under is
    /// refused, and so is one whose `components` is not the `/N` the space
    /// was registered with: the builder knows it, and an image written with
    /// a different count has rows of the wrong width. Whether the samples
    /// are values in that profile is what this writer cannot see, exactly as
    /// it cannot see inside the profile.
    Icc {
        /// The resource name the space was registered under.
        resource: &'a [u8],
        /// How many channels a sample has, which must be the space's `/N`.
        components: u8,
    },
    /// A registered `/Separation` or `/DeviceN` space, by the resource name
    /// [`DocumentBuilder::add_separation_color_space`] or
    /// [`DocumentBuilder::add_device_n_color_space`] gave it (8.6.6.4,
    /// 8.6.6.5): each sample is one tint per colorant.
    ///
    /// The count is checked as [`Self::Icc`]'s is: the builder knows how many
    /// colorants the space it registered names, so an image whose `components`
    /// disagree is refused rather than written with rows of the wrong width.
    Tint {
        /// The resource name the space was registered under.
        resource: &'a [u8],
        /// Tints per sample: one for a `/Separation`, the colorant count for
        /// a `/DeviceN`.
        components: u8,
    },
    /// A registered CIE-based space — `/CalGray`, `/CalRGB` or `/Lab` — by
    /// the resource name [`DocumentBuilder::add_cie_color_space`] gave it
    /// (8.6.5.2–8.6.5.4), written as a reference to the space's own array as
    /// [`Self::Icc`] is, and refused on the same terms: a name no CIE space
    /// was registered under, or a `components` that is not the space's own
    /// count, one for `/CalGray` and three for the others.
    ///
    /// The samples are Table 90's: with no `/Decode`, a `/CalGray` or
    /// `/CalRGB` sample spans 0 to 1 and a `/Lab` one spans `0..100` for
    /// `L*` and the space's `/Range` for `a*` and `b*`, linearly over the
    /// sample's bits.
    Cie {
        /// The resource name the space was registered under.
        resource: &'a [u8],
        /// Channels per sample, which must be the space's component count.
        components: u8,
    },
    /// CIE `L*a*b*` samples in **offset binary**, written inline as
    /// `[/Lab << /WhitePoint [0.9642 1 0.8249] /Range [-128 m -128 m] >>]`
    /// with `m = 128 - 256 / 2^bits` (8.6.5.4), and no `/Decode`.
    ///
    /// Table 90 then reads a sample `s` of `bits` bits as `L* = 100 s /
    /// (2^bits - 1)` and `a* = 256 s / 2^bits - 128`, so a signed `a*` with
    /// its top bit flipped — 128 for zero chroma at 8 bits, 32768 at 16 — is
    /// its own value: **exactly** at 8 bits, `[-128 127]`, and at 16 to the
    /// writer's six decimal places, `127.99609375` written as `127.996094`,
    /// which is 4 × 10⁻⁷ of a unit of `a*` from exact. That is the
    /// encoding TIFF's `PhotometricInterpretation` 8 decodes to
    /// (`tinker_pdf_filters::TiffColour::Lab`), and it needs no registered
    /// space: the array says everything. The white point is D50, the ICC
    /// connection space's — a TIFF's §23 samples are relative to a white the
    /// file does not otherwise name.
    Lab,
    /// `[/Indexed base hival lookup]` (8.6.6.3).
    Indexed {
        /// The space each table entry is expressed in.
        base: DeviceSpace,
        /// The table, `base.components()` bytes an entry, from index zero.
        ///
        /// `/hival` is **derived from this length** rather than carried
        /// separately. A `/hival` that disagrees with the table it describes is
        /// exactly how a reader ends up indexing past the end of one, and there
        /// is no legitimate document in which the two differ.
        lookup: &'a [u8],
    },
}

impl ImageColorSpace<'_> {
    /// Components in one *sample* of this space.
    ///
    /// An `/Indexed` sample is a single index whatever its base is (8.6.6.3),
    /// which is also what `/DecodeParms /Colors` must say for it.
    #[must_use]
    pub const fn components(&self) -> u32 {
        match self {
            ImageColorSpace::DeviceGray | ImageColorSpace::Indexed { .. } => 1,
            ImageColorSpace::DeviceRgb | ImageColorSpace::Lab => 3,
            ImageColorSpace::DeviceCmyk => 4,
            ImageColorSpace::Icc { components, .. }
            | ImageColorSpace::Tint { components, .. }
            | ImageColorSpace::Cie { components, .. } => *components as u32,
        }
    }
}

/// A CIE-based colour space, as [`DocumentBuilder::add_cie_color_space`]
/// writes it (ISO 32000-1 8.6.5.2–8.6.5.4).
///
/// Each is a two-element array, the family name and a dictionary of the
/// parameters below, and each is device-independent: its components are
/// colours relative to `white`, the diffuse white point, rather than amounts
/// of a device's light or ink. `white` is required by Tables 63–65 — `X` and
/// `Z` positive and `Y` exactly 1 — and `black`, the diffuse black point, is
/// optional with a default of `[0 0 0]`; every other parameter defaults as
/// its table says, and a parameter equal to its default is not written, as
/// [`DocumentBuilder::add_icc_color_space`] leaves `/Alternate` unwritten.
///
/// A paint that was measured off a wall, as the device that measured it says it:
///
/// ```
/// use tinker_pdf_cos::{CieSpace, DocumentBuilder};
///
/// let d50 = [0.9642, 1.0, 0.8249];
/// let range = [-128.0, 127.0, -128.0, 127.0];
/// let lab = CieSpace::Lab { white: d50, black: [0.0; 3], range };
/// assert!(lab.is_valid() && lab.components() == 3);
///
/// let mut builder = DocumentBuilder::new();
/// assert!(builder.add_cie_color_space(b"Lab", &lab));
/// builder.add_page(200.0, 100.0, |page| {
///     assert!(page.set_fill_cie(b"Lab", &[52.0, 48.0, 31.0]));
///     page.raw(b"20 20 160 60 re f");
/// });
///
/// let in_the_dark = CieSpace::CalGray { white: [0.0; 3], black: [0.0; 3], gamma: 2.2 };
/// assert!(!in_the_dark.is_valid());
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum CieSpace {
    /// `[/CalGray << ... >>]` (8.6.5.2, Table 63): one component `A`, and
    /// `X = XW·A^G`, `Y = YW·A^G`, `Z = ZW·A^G`.
    CalGray {
        /// `/WhitePoint`.
        white: [f64; 3],
        /// `/BlackPoint`.
        black: [f64; 3],
        /// `/Gamma`, positive; 1 by default.
        gamma: f64,
    },
    /// `[/CalRGB << ... >>]` (8.6.5.3, Table 64): three components, each
    /// through its own gamma and then into XYZ by `matrix`.
    CalRgb {
        /// `/WhitePoint`.
        white: [f64; 3],
        /// `/BlackPoint`.
        black: [f64; 3],
        /// `/Gamma`, one positive number per component; `[1 1 1]` by default.
        gamma: [f64; 3],
        /// `/Matrix`, `[XA YA ZA XB YB ZB XC YC ZC]` — **column by column**,
        /// as Table 64 writes it; the identity by default.
        matrix: [f64; 9],
    },
    /// `[/Lab << ... >>]` (8.6.5.4, Table 65): `L*` from 0 to 100, and `a*`
    /// and `b*` within `range`.
    Lab {
        /// `/WhitePoint`.
        white: [f64; 3],
        /// `/BlackPoint`.
        black: [f64; 3],
        /// `/Range`, `[amin amax bmin bmax]`; `[-100 100 -100 100]` by
        /// default.
        range: [f64; 4],
    },
}

impl CieSpace {
    /// Components a colour in this space has: one for `/CalGray`, three for
    /// the others.
    #[must_use]
    pub const fn components(&self) -> usize {
        match self {
            CieSpace::CalGray { .. } => 1,
            CieSpace::CalRgb { .. } | CieSpace::Lab { .. } => 3,
        }
    }

    /// Whether every parameter is one Tables 63–65 allow: a white point with
    /// `X` and `Z` positive and `Y` equal to 1, a black point of non-negative
    /// numbers, positive gammas, a finite matrix, and a range whose minimums
    /// are below its maximums.
    ///
    /// Held **as the file will say them**: the writer prints a real to six
    /// decimal places, so a white `X` or `Z` or a gamma under half a
    /// millionth would be written as `0`, and a `/Range` pair closer than
    /// that as one number twice — each a file the tables forbid, which is
    /// refused here rather than written.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        let (white, black) = match self {
            CieSpace::CalGray { white, black, .. }
            | CieSpace::CalRgb { white, black, .. }
            | CieSpace::Lab { white, black, .. } => (white, black),
        };
        let finite = |values: &[f64]| values.iter().all(|v| v.is_finite());
        let written = crate::write::written_real;
        let positive = |v: f64| v.is_finite() && written(v) > 0.0;
        let points = finite(white)
            && positive(white[0])
            && white[1] == 1.0
            && positive(white[2])
            && finite(black)
            && black.iter().all(|v| *v >= 0.0);
        points
            && match self {
                CieSpace::CalGray { gamma, .. } => positive(*gamma),
                CieSpace::CalRgb { gamma, matrix, .. } => {
                    gamma.iter().all(|g| positive(*g)) && finite(matrix)
                }
                CieSpace::Lab { range, .. } => {
                    finite(range)
                        && written(range[0]) < written(range[1])
                        && written(range[2]) < written(range[3])
                }
            }
    }

    /// A colour's components clamped to the space's own ranges: `[0, 1]` for
    /// `/CalGray` and `/CalRGB` (8.6.5.2, 8.6.5.3), `L*` to `[0, 100]` and
    /// `a*`, `b*` to `/Range` for `/Lab` (8.6.5.4), missing ones as zero —
    /// which is black in all three — and a NaN as zero too.
    fn clamp(&self, components: &[f64]) -> Vec<f64> {
        let bounds: Vec<(f64, f64)> = match self {
            CieSpace::CalGray { .. } => vec![(0.0, 1.0)],
            CieSpace::CalRgb { .. } => vec![(0.0, 1.0); 3],
            CieSpace::Lab { range, .. } => {
                vec![(0.0, 100.0), (range[0], range[1]), (range[2], range[3])]
            }
        };
        bounds
            .iter()
            .enumerate()
            .map(|(at, &(lo, hi))| {
                let value = components.get(at).copied().unwrap_or(0.0);
                if value.is_nan() {
                    0.0_f64.clamp(lo, hi)
                } else {
                    value.clamp(lo, hi)
                }
            })
            .collect()
    }
}

/// A filter **already applied** to the bytes handed over with it.
///
/// Not a request to encode: the `/Filter` and `/DecodeParms` this names are
/// written into the dictionary and the bytes are placed unchanged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageFilter {
    /// `/DCTDecode`, which carries no `/DecodeParms`: a JPEG file as it
    /// stands. One of four components under Adobe's marker holds the
    /// complement of its ink (ISO/IEC 10918-6, 6.5.3), and its image takes
    /// the `/Decode` that turns it.
    Dct,
    /// `/FlateDecode` over the samples directly, with no `/DecodeParms`.
    Flate,
    /// `/FlateDecode` with
    /// `/DecodeParms << /Predictor 15 /Colors c /BitsPerComponent b /Columns w >>`.
    ///
    /// 7.4.4.4's predictor 15 is "PNG optimum": every row carries its own
    /// filter tag, which is what PNG 9.2 writes and what makes a PNG's IDAT
    /// legible to a PDF reader without a byte being touched.
    ///
    /// The three parameters describe **the bytes**, not the image, which is why
    /// they are carried rather than derived — but a set that disagrees with the
    /// image's own geometry describes a different raster from the one the
    /// dictionary declares, so [`DocumentBuilder::add_image`] refuses it.
    FlatePngPredictor {
        /// `/Colors`: components per sample in the *encoded* data.
        colors: u32,
        /// `/BitsPerComponent`, as the predictor saw them.
        bits_per_component: u32,
        /// `/Columns`: samples per row.
        columns: u32,
    },
    /// `/FlateDecode` with
    /// `/DecodeParms << /Predictor 2 /Colors c /BitsPerComponent b /Columns w >>`.
    ///
    /// 7.4.4.4's predictor 2 is TIFF horizontal differencing, and Table 10
    /// says so in those words - PDF took it from TIFF 6.0 p.64 whole, which is
    /// why a `Compression` 8 strip with `Predictor` 2 is already a legal
    /// `/FlateDecode` stream and needs no pixel work to become one.
    FlateTiffPredictor {
        /// `/Colors`: components per sample in the *encoded* data.
        colors: u32,
        /// `/BitsPerComponent`, as the predictor saw them.
        bits_per_component: u32,
        /// `/Columns`: samples per row.
        columns: u32,
    },
    /// `/LZWDecode` over the samples directly, with no `/DecodeParms`.
    ///
    /// TIFF 6.0 section 13's LZW is 7.4.4's: nine to twelve bit codes, most
    /// significant bit first, and the width switched one code early - which is
    /// `/EarlyChange 1`, PDF's own default, so the parameter is not written.
    /// The **other** LZW, the pre-1993 bit order, is not this and never
    /// reaches here.
    Lzw,
    /// `/LZWDecode` with `/DecodeParms << /Predictor 2 ... >>`.
    LzwTiffPredictor {
        /// `/Colors`: components per sample in the *encoded* data.
        colors: u32,
        /// `/BitsPerComponent`, as the predictor saw them.
        bits_per_component: u32,
        /// `/Columns`: samples per row.
        columns: u32,
    },
    /// `/CCITTFaxDecode` with Table 11's parameters, which are carried as the
    /// filters crate's own struct rather than re-spelled here.
    ///
    /// Re-spelling them would mean two definitions of `/K`, and the one place
    /// they could disagree - a `/Rows` that is the strip's rather than the
    /// image's - is exactly the disagreement that produces a page with the
    /// right dictionary and the wrong picture.
    CcittFax(CcittParams),
    /// `/JPXDecode` (7.4.9): a JPEG 2000 file, as a bare codestream or in its
    /// JP2 wrapper, placed as it is.
    ///
    /// **The image dictionary carries no `/BitsPerComponent` and no
    /// `/ColorSpace`.** Table 89 makes both optional for this filter and for
    /// no other, and the codestream's own precision and colour specification
    /// then apply. Writing them would not be harmless: a `/ColorSpace` present
    /// overrides the file's `colr` box, so a JP2 carrying an ICC profile or an
    /// sYCC declaration would be re-labelled with whatever device space a
    /// caller guessed, and `/BitsPerComponent` cannot even state a 12-bit
    /// codestream. So [`CompressedImage::bits_per_component`] and
    /// [`CompressedImage::color_space`] are *descriptions* for this filter —
    /// what a decode produces, checked as for any image, and **not written** —
    /// and a colour-key [`CompressedImage::color_key_mask`] is refused, since
    /// 8.9.6.4's ranges are raw sample values at a `/BitsPerComponent` this
    /// dictionary does not state.
    Jpx,
}

/// One page of a JBIG2 file as a document holds one (7.4.7): a bilevel image
/// under `/JBIG2Decode`, its bytes the segments a JBIG2 file associates with
/// the page, without the file's header and the segments that end pages and the
/// file.
///
/// [`crate::jbig2_image`] takes a file apart into these.
///
/// A scanned page, its segments as they came out of a file:
///
/// ```
/// use tinker_pdf_cos::{DocumentBuilder, ImageData, Jbig2Image};
///
/// # let data = [0b1111_0000, 0b1111_0000, 0b0000_1111];
/// # let raster = tinker_pdf_filters::Jbig2Raster { width: 8, height: 3, stride: 1, data: &data };
/// # let coding = tinker_pdf_filters::Jbig2PageCoding::Generic;
/// # let segments = tinker_pdf_filters::jbig2_page(&raster, coding)?;
/// let scan =
///     Jbig2Image { width: 8, height: 3, data: &segments.stream, globals: &segments.globals };
/// let mut builder = DocumentBuilder::new();
/// assert!(builder.add_image(b"Scan", &ImageData::Jbig2(scan)));
/// let nothing = Jbig2Image { data: &[], ..scan };
/// assert!(!builder.add_image(b"Nothing", &ImageData::Jbig2(nothing)));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Jbig2Image<'a> {
    /// Width in pixels, as its page information segment has it.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// The page's own segments, each associated with page 1.
    pub data: &'a [u8],
    /// The segments associated with no page, which the page's may refer to,
    /// for the `/JBIG2Globals` of its `/DecodeParms`; empty where there are
    /// none. Images added to one document with the same bytes here share one
    /// object of them.
    pub globals: &'a [u8],
}

/// Per-sample opacity, as the `/DeviceGray` sub-image 11.6.5.3 asks for.
///
/// Its colour space is not a field: `/SMask` *is* `/DeviceGray`, and a mask in
/// any other space is not a mask.
#[derive(Clone, Copy)]
pub struct SoftMask<'a> {
    /// Width in samples. Need not match the image's; a reader scales it.
    pub width: u32,
    /// Height in samples.
    pub height: u32,
    /// 1, 2, 4, 8 or 16.
    pub bits_per_component: u8,
    /// The filter already applied to `data`, or `None` for raw samples.
    pub filter: Option<ImageFilter>,
    /// The bytes, encoded as `filter` says.
    pub data: &'a [u8],
}

/// An image whose bytes are already encoded — see [`ImageData::Compressed`].
#[derive(Clone, Copy)]
pub struct CompressedImage<'a> {
    /// Width in samples.
    pub width: u32,
    /// Height in samples.
    pub height: u32,
    /// 1, 2, 4, 8 or 16 (Table 89). An `/Indexed` image may not use 16,
    /// because 8.6.6.3 caps `/hival` at 255.
    pub bits_per_component: u8,
    /// The `/ColorSpace`.
    pub color_space: ImageColorSpace<'a>,
    /// The filter already applied to `data`, or `None` for raw samples — in
    /// which case the writer's ordinary compression applies.
    pub filter: Option<ImageFilter>,
    /// The bytes, encoded as `filter` says.
    pub data: &'a [u8],
    /// 8.9.6.4 colour-key masking: one inclusive `(min, max)` range per colour
    /// component, compared against **raw sample values**, before `/Decode`.
    ///
    /// A sample inside every one of its ranges is not painted. This is a range
    /// test rather than a lookup, which is precisely what a PNG `tRNS` naming
    /// one fully transparent colour or index needs and precisely what a `tRNS`
    /// giving partial alpha to a palette cannot use.
    pub color_key_mask: Option<&'a [(u32, u32)]>,
    /// 11.6.5.3 `/SMask`, written as its own image XObject.
    pub soft_mask: Option<SoftMask<'a>>,
}

// ---- the graphics state, groups, gradients and patterns -----------------
//
// Everything from here to `Embedded` is the writer catching up with what this
// engine has read since gaps 09, 10 and 11: tiling patterns, shadings and
// transparency groups each have a reader in this repository and had no writer
// at all. A caller wanting an opacity, a gradient, a tiling brush or a glyph
// addressed by index had exactly one door — `PageBuilder::raw`, which writes
// operators and cannot name a resource — so none of it was reachable.

/// 11.3.5's blend modes, as `/BM` spells them.
///
/// All sixteen: Table 136's twelve separable modes and Table 137's four
/// non-separable ones. The set is closed and PDF 2.0 adds none, so this is
/// exhaustive on purpose and a caller may match it without a wildcard arm.
/// `/Compatible` is deliberately absent: 11.3.5 makes it a synonym for
/// `/Normal` kept for 1.3 files, and offering two spellings of one mode would
/// be a choice with no consequence.
///
/// The mode that a user chose by its name:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{CosDocument, DocumentEditor, Object};
/// use tinker_pdf_cos::{BlendMode, DocumentBuilder, ExtGState};
///
/// let chosen = BlendMode::from_name(b"Multiply").ok_or("no such mode")?;
/// let shade = ExtGState { blend_mode: Some(chosen), ..ExtGState::default() };
/// let mut builder = DocumentBuilder::new();
/// assert!(builder.add_ext_gstate(b"Shade", &shade));
/// builder.add_page(200.0, 100.0, |page| assert!(page.set_ext_gstate(b"Shade")));
///
/// let editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// let written = editor.object_at("/Root/Pages/Kids/0/Resources/ExtGState/Shade/BM")?;
/// assert_eq!(written, Object::Name(editor.intern(chosen.pdf_name())));
/// assert_eq!(BlendMode::from_name(b"Compatible"), Some(BlendMode::Normal));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BlendMode {
    /// `/Normal`.
    Normal,
    /// `/Multiply`.
    Multiply,
    /// `/Screen`.
    Screen,
    /// `/Overlay`.
    Overlay,
    /// `/Darken`.
    Darken,
    /// `/Lighten`.
    Lighten,
    /// `/ColorDodge`.
    ColorDodge,
    /// `/ColorBurn`.
    ColorBurn,
    /// `/HardLight`.
    HardLight,
    /// `/SoftLight`.
    SoftLight,
    /// `/Difference`.
    Difference,
    /// `/Exclusion`.
    Exclusion,
    /// `/Hue`.
    Hue,
    /// `/Saturation`.
    Saturation,
    /// `/Color`.
    Color,
    /// `/Luminosity`.
    Luminosity,
}

impl BlendMode {
    /// The sixteen, in 11.3.5's order.
    const ALL: [BlendMode; 16] = [
        BlendMode::Normal,
        BlendMode::Multiply,
        BlendMode::Screen,
        BlendMode::Overlay,
        BlendMode::Darken,
        BlendMode::Lighten,
        BlendMode::ColorDodge,
        BlendMode::ColorBurn,
        BlendMode::HardLight,
        BlendMode::SoftLight,
        BlendMode::Difference,
        BlendMode::Exclusion,
        BlendMode::Hue,
        BlendMode::Saturation,
        BlendMode::Color,
        BlendMode::Luminosity,
    ];

    /// The mode a `/BM` of `name` is, `/Compatible` being `/Normal`, or `None` for a
    /// name 11.3.5 does not give one.
    #[must_use]
    pub fn from_name(name: &[u8]) -> Option<BlendMode> {
        if name == b"Compatible" {
            return Some(BlendMode::Normal);
        }
        BlendMode::ALL
            .into_iter()
            .find(|mode| mode.pdf_name() == name)
    }

    /// The name a graphics state's `/BM` gives the mode (11.3.5, Tables 136 and
    /// 137), without its slash.
    #[must_use]
    pub const fn pdf_name(self) -> &'static [u8] {
        match self {
            BlendMode::Normal => b"Normal",
            BlendMode::Multiply => b"Multiply",
            BlendMode::Screen => b"Screen",
            BlendMode::Overlay => b"Overlay",
            BlendMode::Darken => b"Darken",
            BlendMode::Lighten => b"Lighten",
            BlendMode::ColorDodge => b"ColorDodge",
            BlendMode::ColorBurn => b"ColorBurn",
            BlendMode::HardLight => b"HardLight",
            BlendMode::SoftLight => b"SoftLight",
            BlendMode::Difference => b"Difference",
            BlendMode::Exclusion => b"Exclusion",
            BlendMode::Hue => b"Hue",
            BlendMode::Saturation => b"Saturation",
            BlendMode::Color => b"Color",
            BlendMode::Luminosity => b"Luminosity",
        }
    }
}

/// What a graphics-state soft mask derives its alpha from (11.6.5.2).
///
/// A stencil: what is drawn through it is seen where the stencil itself painted something,
/// whatever colour that was.
///
/// ```
/// use tinker_pdf_cos::{
///     DeviceSpace, DocumentBuilder, ExtGState, FormXObject, MaskKind, StateMask,
///     TransparencyGroup,
/// };
///
/// let group =
///     TransparencyGroup { color_space: DeviceSpace::Gray, isolated: true, knockout: false };
/// let stencil = FormXObject {
///     bbox: [0.0, 0.0, 200.0, 100.0],
///     matrix: None,
///     group: Some(group),
///     content: b"20 20 30 60 re 70 20 30 60 re f",
/// };
/// let mut builder = DocumentBuilder::new();
/// builder.add_form(b"Stencil", &stencil);
/// let form = b"Stencil";
/// let mask = StateMask::Group { kind: MaskKind::Alpha, form, backdrop: None, transfer: None };
/// let through = ExtGState { soft_mask: Some(mask), ..ExtGState::default() };
/// assert!(builder.add_ext_gstate(b"Through", &through));
/// builder.add_page(200.0, 100.0, |page| {
///     page.set_ext_gstate(b"Through");
///     page.fill_rect(0.0, 0.0, 200.0, 100.0, 0.3);
/// });
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MaskKind {
    /// `/S /Alpha`: the alpha the group's own painting produced.
    Alpha,
    /// `/S /Luminosity`: the luminosity of the colour the group painted,
    /// composited first against the backdrop `/BC` names.
    Luminosity,
}

impl MaskKind {
    const fn pdf_name(self) -> &'static [u8] {
        match self {
            MaskKind::Alpha => b"Alpha",
            MaskKind::Luminosity => b"Luminosity",
        }
    }
}

/// An `/SMask` entry in a graphics state (11.6.5.2).
///
/// A picture that fades away to its right, and what comes after it whole again:
///
/// ```
/// use tinker_pdf_cos::{
///     DeviceSpace, DocumentBuilder, ExtGState, FormXObject, Function, MaskKind, Shading,
///     StateMask, TransparencyGroup,
/// };
///
/// let mut builder = DocumentBuilder::new();
/// let color_space = DeviceSpace::Gray;
/// let function =
///     Function::Exponential { domain: [0.0, 1.0], c0: vec![1.0], c1: vec![0.0], n: 1.0 };
/// let coords = [0.0, 0.0, 200.0, 0.0];
/// let fade = Shading::Axial { color_space, coords, function, extend: (true, true) };
/// builder.add_shading(b"Ramp", &fade);
/// let group = Some(TransparencyGroup { color_space, isolated: true, knockout: false });
/// let bbox = [0.0, 0.0, 200.0, 100.0];
/// builder.add_form(b"Fade", &FormXObject { bbox, matrix: None, group, content: b"/Ramp sh" });
///
/// let kind = MaskKind::Luminosity;
/// let mask = StateMask::Group { kind, form: b"Fade", backdrop: None, transfer: None };
/// let state = |mask| ExtGState { soft_mask: Some(mask), ..ExtGState::default() };
/// assert!(builder.add_ext_gstate(b"Fading", &state(mask)));
/// assert!(builder.add_ext_gstate(b"Whole", &state(StateMask::None)));
/// builder.add_page(200.0, 100.0, |page| {
///     page.set_ext_gstate(b"Fading");
///     page.fill_rect(0.0, 50.0, 200.0, 50.0, 0.3);
///     page.set_ext_gstate(b"Whole");
///     page.fill_rect(0.0, 0.0, 200.0, 40.0, 0.3);
/// });
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StateMask<'a> {
    /// `/SMask /None`.
    ///
    /// Not the same as leaving `/SMask` out. An absent entry inherits whatever
    /// mask is already in force; `/None` turns it off, which is the only way
    /// to stop one inside a `q`/`Q` pair that did not open it.
    None,
    /// A mask built from a transparency group.
    Group {
        /// `/S`.
        kind: MaskKind,
        /// `/G`: the resource name of a form XObject registered with
        /// [`DocumentBuilder::add_form`].
        ///
        /// 11.6.5.2 requires it to be a **transparency group** XObject, so a
        /// name registered without a [`TransparencyGroup`] is refused rather
        /// than written out — a mask over a plain form is a mask a reader
        /// cannot evaluate, and a page that silently failed to be masked looks
        /// exactly like a page nobody meant to mask.
        form: &'a [u8],
        /// `/BC`, the backdrop colour, in the **mask group's own** colour
        /// space — so its length is that group's component count and not the
        /// page's.
        ///
        /// Only meaningful for [`MaskKind::Luminosity`]; 11.6.5.2 says a
        /// luminosity mask composites its group against a backdrop and that
        /// this entry names it, defaulting to black.
        backdrop: Option<&'a [f64]>,
        /// `/TR`, the transfer function 11.6.5.2 maps each value the group
        /// gives through before it is the mask's — one input and one output
        /// — or `None` for `/Identity`, its default, which is then not
        /// written. `1 − x` is what turns a shape's alpha into the mask of
        /// everything outside it.
        transfer: Option<&'a Function>,
    },
}

/// Graphics state parameters, written as an `/ExtGState` (Table 58).
///
/// Every field is an `Option` because Table 58 is a *set of overrides*: an
/// absent entry leaves the parameter as it was, and writing a value equal to
/// the default is not the same document as writing nothing. Build one with
/// `..ExtGState::default()` so a field added later does not break the call.
///
/// A marker pen: yellow, faint, and with the text under it as black as it was.
///
/// ```
/// use tinker_pdf_cos::{BlendMode, DocumentBuilder, ExtGState};
///
/// let marker = ExtGState {
///     fill_alpha: Some(0.6),
///     blend_mode: Some(BlendMode::Multiply),
///     ..ExtGState::default()
/// };
/// let mut builder = DocumentBuilder::new();
/// builder.add_base_font(b"F", b"Helvetica");
/// assert!(builder.add_ext_gstate(b"Marker", &marker));
/// builder.add_page(200.0, 100.0, |page| {
///     page.text(b"F", 12.0, 20.0, 40.0, "Read this first");
///     page.raw(b"q");
///     assert!(page.set_ext_gstate(b"Marker"));
///     page.set_fill_rgb(1.0, 0.95, 0.2);
///     page.raw(b"18 36 90 14 re f Q");
/// });
/// let too_much = ExtGState { fill_alpha: Some(1.5), ..marker };
/// assert!(!builder.add_ext_gstate(b"TooMuch", &too_much));
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ExtGState<'a> {
    /// `/ca`, the **non-stroking** alpha constant (11.6.4.4).
    ///
    /// Fill alpha and stroke alpha are two parameters, not one spelled twice:
    /// a rule stroked at 0.5 around a shape filled at 1.0 is an ordinary thing
    /// to draw, and a writer that set both from one number could not say it.
    pub fill_alpha: Option<f64>,
    /// `/CA`, the **stroking** alpha constant (11.6.4.4).
    pub stroke_alpha: Option<f64>,
    /// `/BM`.
    pub blend_mode: Option<BlendMode>,
    /// `/SMask`.
    pub soft_mask: Option<StateMask<'a>>,
}

/// A form XObject's `/Group` entry (11.6.6): a transparency group.
///
/// `isolated` and `knockout` are **independent** flags over one group and
/// 11.6.6 gives them different jobs — one decides what the group composites
/// against (its own initial backdrop, or the page's), the other decides what
/// each element inside it composites against (the group's initial backdrop, or
/// the result accumulated so far). All four combinations are meaningful, so
/// neither can be derived from the other.
///
/// Two rings that hang together, faint as one: where they cross is no darker than the rest.
///
/// ```
/// use tinker_pdf_cos::{DeviceSpace, DocumentBuilder, ExtGState, FormXObject, TransparencyGroup};
///
/// let group =
///     TransparencyGroup { color_space: DeviceSpace::Rgb, isolated: false, knockout: false };
/// let rings = FormXObject {
///     bbox: [0.0, 0.0, 200.0, 100.0],
///     matrix: None,
///     group: Some(group),
///     content: b"8 w 30 20 80 60 re S 90 20 80 60 re S",
/// };
/// let mut builder = DocumentBuilder::new();
/// assert!(builder.add_form(b"Rings", &rings));
/// let faint = ExtGState { fill_alpha: Some(0.3), ..ExtGState::default() };
/// builder.add_ext_gstate(b"Faint", &faint);
/// builder.add_page(200.0, 100.0, |page| {
///     page.set_ext_gstate(b"Faint");
///     assert!(page.form(b"Rings"));
/// });
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TransparencyGroup {
    /// `/CS`, the group's blending colour space.
    pub color_space: DeviceSpace,
    /// `/I`: isolated.
    pub isolated: bool,
    /// `/K`: knockout.
    pub knockout: bool,
}

/// A form XObject (8.10).
///
/// The head of a letter, written once and drawn on each of its pages, half as large on the
/// second:
///
/// ```
/// use tinker_pdf_cos::{DocumentBuilder, FormXObject};
///
/// let mut builder = DocumentBuilder::new();
/// builder.add_base_font(b"F", b"Helvetica");
/// let head = FormXObject {
///     bbox: [0.0, 0.0, 200.0, 40.0],
///     matrix: Some([1.0, 0.0, 0.0, 1.0, 0.0, 260.0]), // At the top of the page.
///     group: None,
///     content: b"BT /F 14 Tf 20 14 Td (Harbour Office) Tj ET 20 8 160 1 re f",
/// };
/// assert!(builder.add_form(b"Head", &head));
/// builder.add_page(200.0, 300.0, |page| assert!(page.form(b"Head")));
/// builder.add_page(200.0, 300.0, |page| {
///     page.raw(b"q 0.5 0 0 0.5 0 150 cm");
///     page.form(b"Head");
///     page.raw(b"Q");
///     assert!(!page.form(b"Foot"), "there is none");
/// });
/// ```
pub struct FormXObject<'a> {
    /// `/BBox`, as `[x0 y0 x1 y1]` in the form's own space.
    ///
    /// Not normalised here. 8.10.2 makes a reader normalise it and this
    /// crate's own reader does — but a degenerate box clips the whole form
    /// away, producing a form that draws nothing while looking registered, so
    /// `x1 > x0` and `y1 > y0` are required rather than repaired.
    pub bbox: [f64; 4],
    /// `/Matrix`, mapping form space into the space of whatever invokes it, or
    /// `None` for the identity.
    pub matrix: Option<[f64; 6]>,
    /// `/Group`, or `None` for a form that is not a transparency group.
    pub group: Option<TransparencyGroup>,
    /// The content stream, in operator bytes.
    pub content: &'a [u8],
}

/// A PDF function (7.10): the two types a gradient is built from, the
/// calculator a hand-written `/DeviceN` tint transform needs, and the sampled
/// table one taken from a profile is.
///
/// **`#[non_exhaustive]`**, though 7.10 defines four types and this writer now
/// emits all four: a variant a later change adds — a sampled table of another
/// sample width, say — breaks no caller that matched with a wildcard. The
/// sampled type arrived last, once this repository's reader interpolated a
/// table across **every** input rather than its first alone (3 October 2026),
/// since a multi-input table is the kind a `/DeviceN` wants and would have
/// been written and then read back wrong.
///
/// The sky from the ground up, through three colours:
///
/// ```
/// use tinker_pdf_cos::{DeviceSpace, DocumentBuilder, Function, Shading};
///
/// let ramp = |from: [f64; 3], to: [f64; 3]| {
///     let (c0, c1) = (from.to_vec(), to.to_vec());
///     Function::Exponential { domain: [0.0, 1.0], c0, c1, n: 1.0 }
/// };
/// let (dusk, gold, blue) = ([0.8, 0.3, 0.2], [1.0, 0.8, 0.4], [0.3, 0.5, 0.9]);
/// let sky = Function::Stitching {
///     domain: [0.0, 1.0],
///     functions: vec![ramp(dusk, gold), ramp(gold, blue)],
///     bounds: vec![0.25],
///     encode: vec![[0.0, 1.0], [0.0, 1.0]],
/// };
/// let shading = Shading::Axial {
///     color_space: DeviceSpace::Rgb,
///     coords: [0.0, 0.0, 0.0, 100.0],
///     function: sky,
///     extend: (false, false),
/// };
/// let mut builder = DocumentBuilder::new();
/// assert!(builder.add_shading(b"Sky", &shading));
/// builder.add_page(200.0, 100.0, |page| assert!(page.shading(b"Sky")));
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Function {
    /// Type 2, exponential interpolation (7.10.3).
    Exponential {
        /// `/Domain`, as `[t0 t1]`.
        domain: [f64; 2],
        /// `/C0`, the value at the domain's start. One number per output.
        c0: Vec<f64>,
        /// `/C1`, the value at the domain's end.
        c1: Vec<f64>,
        /// `/N`, the interpolation exponent. One is a straight ramp.
        n: f64,
    },
    /// Type 3, stitching (7.10.4).
    ///
    /// Where a gradient with more than two stops lives. It can be wrong in two
    /// independent ways — in the **stitch** (`bounds` and `encode`, which
    /// decide where each sub-function starts and how its own domain is
    /// reached) and in a **sub-function** (which decides what colour comes out
    /// once it is reached) — and neither is visible in the other's tests.
    Stitching {
        /// `/Domain`, as `[t0 t1]`.
        domain: [f64; 2],
        /// `/Functions`, in order. One more than `bounds` has entries.
        functions: Vec<Function>,
        /// `/Bounds`: the interior division points, strictly increasing and
        /// strictly inside `domain`.
        bounds: Vec<f64>,
        /// `/Encode`: one `[lo hi]` per sub-function, mapping its subdomain
        /// onto the domain that sub-function itself wants.
        encode: Vec<[f64; 2]>,
    },
    /// Type 4, a PostScript calculator (7.10.5): any number of inputs, any
    /// number of outputs, and a program over Table 42's operators.
    ///
    /// This is what a hand-written `/DeviceN` tint transform is made of: one of
    /// the two types that take more than one input — [`Function::Sampled`] is
    /// the other, for a transform known only at grid points — and the one
    /// that states a formula exactly. The program is a **value**, not text: there
    /// is nothing to parse, and [`DocumentBuilder`] checks before writing it
    /// that every operator is one Table 42 names, that no operator is reached
    /// with too few operands, that both arms of an `ifelse` leave the stack
    /// the same depth and an `if` leaves it where it found it, and that the
    /// program ends with exactly one value per output on the stack.
    Calculator {
        /// `/Domain`: one `[lo hi]` per input.
        domain: Vec<[f64; 2]>,
        /// `/Range`: one `[lo hi]` per output. Required for this type
        /// (7.10.5), and what a reader clips each output to.
        range: Vec<[f64; 2]>,
        /// The program, which runs with the inputs on the stack, first input
        /// deepest.
        program: Vec<CalculatorOp>,
    },
    /// Type 0, a sampled table (7.10.2), sixteen bits a sample and 7.10.2's
    /// default multilinear interpolation (`/Order 1`) between them.
    ///
    /// What a function no closed form states is made of: a gradient
    /// interpolated in a space the shading's is not, or a `/DeviceN` tint
    /// transform taken from evaluating an ICC profile at a grid of points.
    /// `/Encode` and `/Decode` are 7.10.2's defaults — the inputs across the
    /// whole table, and the samples across `range` — so a sample of `0` is
    /// the bottom of its output's range and `65535` the top.
    ///
    /// Several inputs since this repository's reader learnt to interpolate
    /// across all of them (3 October 2026); before that it read a table along
    /// its first input alone, and this variant took one.
    Sampled {
        /// `/Domain`: one `[lo hi]` per input.
        domain: Vec<[f64; 2]>,
        /// `/Range`: one `[lo hi]` per output.
        range: Vec<[f64; 2]>,
        /// `/Size`: how many samples along each input, each at least two.
        size: Vec<u32>,
        /// The samples, the first input varying fastest (7.10.2), each
        /// output's value for one grid point together, written big-endian.
        samples: Vec<u16>,
    },
}

/// One instruction of a [`Function::Calculator`] program (7.10.5).
///
/// A varnish that is laid on where a drawing asks for half of it or more, and nowhere else:
/// `{ 0.5 ge { 1 } { 0 } ifelse }`.
///
/// ```
/// use tinker_pdf_cos::{CalculatorOp, DeviceSpace, DocumentBuilder, Function};
///
/// let calculated = |program: Vec<CalculatorOp>| Function::Calculator {
///     domain: vec![[0.0, 1.0]],
///     range: vec![[0.0, 1.0]],
///     program,
/// };
/// let or_nothing = calculated(vec![
///     CalculatorOp::Number(0.5),
///     CalculatorOp::Operator("ge"),
///     CalculatorOp::IfElse(vec![CalculatorOp::Number(1.0)], vec![CalculatorOp::Number(0.0)]),
/// ]);
/// let mut builder = DocumentBuilder::new();
/// let mut add = |name: &[u8], tint: &Function| {
///     builder.add_separation_color_space(name, name, DeviceSpace::Gray, tint)
/// };
/// assert!(add(b"Varnish", &or_nothing));
/// // There is one number on the stack, and it adds two.
/// assert!(!add(b"Other", &calculated(vec![CalculatorOp::Operator("add")])));
/// ```
#[derive(Clone, Debug, PartialEq)]
pub enum CalculatorOp {
    /// A number, pushed onto the stack.
    Number(f64),
    /// One of Table 42's operators by name — `add`, `mul`, `exch`, `index`,
    /// `roll`, `true`, … — other than `if` and `ifelse`, which are the two
    /// variants below.
    ///
    /// `copy`, `index` and `roll` take their counts from the stack, so a
    /// program using one has to have pushed the count as a [`Self::Number`]
    /// where the check can see it; a count computed at run time is refused,
    /// since the depth after it cannot be known before the program runs.
    Operator(&'static str),
    /// `{ … } if`: the block runs when the value on top of the stack is true.
    /// It must leave the stack as deep as it found it.
    If(Vec<CalculatorOp>),
    /// `{ … } { … } ifelse`: the first block runs when the value on top of
    /// the stack is true, the second otherwise. Both must leave the stack
    /// equally deep.
    IfElse(Vec<CalculatorOp>, Vec<CalculatorOp>),
}

/// Table 42's operators, with how many operands each takes and leaves,
/// **except** the three whose counts come from the stack and the two
/// conditionals, which [`check_calculator`] reads separately.
const CALCULATOR_OPERATORS: [(&str, usize, usize); 36] = [
    ("abs", 1, 1),
    ("add", 2, 1),
    ("atan", 2, 1),
    ("ceiling", 1, 1),
    ("cos", 1, 1),
    ("cvi", 1, 1),
    ("cvr", 1, 1),
    ("div", 2, 1),
    ("exp", 2, 1),
    ("floor", 1, 1),
    ("idiv", 2, 1),
    ("ln", 1, 1),
    ("log", 1, 1),
    ("mod", 2, 1),
    ("mul", 2, 1),
    ("neg", 1, 1),
    ("round", 1, 1),
    ("sin", 1, 1),
    ("sqrt", 1, 1),
    ("sub", 2, 1),
    ("truncate", 1, 1),
    ("and", 2, 1),
    ("bitshift", 2, 1),
    ("eq", 2, 1),
    ("false", 0, 1),
    ("ge", 2, 1),
    ("gt", 2, 1),
    ("le", 2, 1),
    ("lt", 2, 1),
    ("ne", 2, 1),
    ("not", 1, 1),
    ("or", 2, 1),
    ("true", 0, 1),
    ("xor", 2, 1),
    ("dup", 1, 2),
    ("exch", 2, 2),
];

/// How deeply a calculator's `if` and `ifelse` blocks may nest.
///
/// A compatibility limit rather than a resource bound, for
/// [`MAX_FUNCTION_DEPTH`]'s reason: this repository's reader stops parsing a
/// program's braces past depth 32, so a writer nesting deeper would write a
/// function its own reader truncates. Sixteen is half that, which no tint
/// transform approaches.
const MAX_CALCULATOR_NESTING: u32 = 16;

/// The deepest a calculator's operand stack may get: 7.10.5's own limit of
/// 100, which the reader enforces by truncating.
const MAX_CALCULATOR_STACK: usize = 100;

/// How many tokens a calculator program may run to, braces included: the
/// reader stops tokenising at 65 536.
const MAX_CALCULATOR_TOKENS: usize = 1 << 16;

/// Whether a calculator program is one this writer can promise a reader
/// evaluates: see [`Function::Calculator`] for the checks.
///
/// The stack is modelled as a list of values that are either a number the
/// program pushed as a literal or unknown, which is what lets `copy`, `index`
/// and `roll` be checked when their counts are literals and refused when they
/// are not. Recursion is over `if` blocks and bounded by
/// [`MAX_CALCULATOR_NESTING`].
fn check_calculator(
    program: &[CalculatorOp],
    stack: &mut Vec<Option<f64>>,
    nesting: u32,
    tokens: &mut usize,
) -> bool {
    if nesting > MAX_CALCULATOR_NESTING {
        return false;
    }
    // A count operand: a literal non-negative integer the stack can supply.
    fn count(value: Option<Option<f64>>) -> Option<usize> {
        let value = value.flatten()?;
        (value.fract() == 0.0 && (0.0..=MAX_CALCULATOR_STACK as f64).contains(&value))
            .then_some(value as usize)
    }
    for op in program {
        *tokens += 1;
        match op {
            CalculatorOp::Number(value) => {
                if !value.is_finite() {
                    return false;
                }
                stack.push(Some(*value));
            }
            CalculatorOp::Operator(name) => match *name {
                "copy" => {
                    let Some(n) = count(stack.pop()) else {
                        return false;
                    };
                    let Some(from) = stack.len().checked_sub(n) else {
                        return false;
                    };
                    let copied: Vec<Option<f64>> = stack[from..].to_vec();
                    stack.extend(copied);
                }
                "index" => {
                    let Some(n) = count(stack.pop()) else {
                        return false;
                    };
                    let Some(at) = stack.len().checked_sub(n + 1) else {
                        return false;
                    };
                    let value = stack[at];
                    stack.push(value);
                }
                "roll" => {
                    let shift = stack.pop().flatten();
                    let Some(n) = count(stack.pop()) else {
                        return false;
                    };
                    let Some(shift) = shift.filter(|j| j.fract() == 0.0 && j.abs() <= 1e6) else {
                        return false;
                    };
                    let Some(from) = stack.len().checked_sub(n) else {
                        return false;
                    };
                    if n > 0 {
                        let by = (shift as i64).rem_euclid(n as i64) as usize;
                        stack[from..].rotate_right(by);
                    }
                }
                "pop" => {
                    if stack.pop().is_none() {
                        return false;
                    }
                }
                other => {
                    let Some(&(_, takes, leaves)) = CALCULATOR_OPERATORS
                        .iter()
                        .find(|(name, ..)| *name == other)
                    else {
                        return false;
                    };
                    let Some(from) = stack.len().checked_sub(takes) else {
                        return false;
                    };
                    let taken: Vec<Option<f64>> = stack.drain(from..).collect();
                    match other {
                        "dup" => stack.extend([taken[0], taken[0]]),
                        "exch" => stack.extend([taken[1], taken[0]]),
                        _ => stack.extend(std::iter::repeat_n(None, leaves)),
                    }
                }
            },
            CalculatorOp::If(block) => {
                // `{`, `}` and `if`.
                *tokens += 3;
                if stack.pop().is_none() {
                    return false;
                }
                let mut taken = stack.clone();
                if !check_calculator(block, &mut taken, nesting + 1, tokens) {
                    return false;
                }
                if !merge_arms(stack, &taken) {
                    return false;
                }
            }
            CalculatorOp::IfElse(yes, no) => {
                // Two pairs of braces and `ifelse`.
                *tokens += 5;
                if stack.pop().is_none() {
                    return false;
                }
                let mut first = stack.clone();
                let mut second = stack.clone();
                if !check_calculator(yes, &mut first, nesting + 1, tokens)
                    || !check_calculator(no, &mut second, nesting + 1, tokens)
                {
                    return false;
                }
                if !merge_arms(&mut first, &second) {
                    return false;
                }
                *stack = first;
            }
        }
        if stack.len() > MAX_CALCULATOR_STACK || *tokens > MAX_CALCULATOR_TOKENS {
            return false;
        }
    }
    true
}

/// Joins the stacks two paths through a conditional leave, keeping a literal
/// only where both paths agree on it. False when the depths differ, which is
/// a program whose output count depends on its input.
fn merge_arms(into: &mut [Option<f64>], other: &[Option<f64>]) -> bool {
    if into.len() != other.len() {
        return false;
    }
    for (a, b) in into.iter_mut().zip(other) {
        if *a != *b {
            *a = None;
        }
    }
    true
}

/// A calculator program as the text 7.10.5 puts in the function's stream.
///
/// Numbers are written with Rust's shortest round-trip form, which never uses
/// an exponent: a constant in a tint transform is arithmetic, and the
/// four-place rounding content streams use would change the answer.
fn calculator_text(program: &[CalculatorOp], out: &mut Vec<u8>) {
    out.push(b'{');
    for op in program {
        out.push(b' ');
        match op {
            CalculatorOp::Number(value) => {
                let value = if *value == 0.0 { 0.0 } else { *value };
                out.extend_from_slice(format!("{value}").as_bytes());
            }
            CalculatorOp::Operator(name) => out.extend_from_slice(name.as_bytes()),
            CalculatorOp::If(block) => {
                calculator_text(block, out);
                out.extend_from_slice(b" if");
            }
            CalculatorOp::IfElse(yes, no) => {
                calculator_text(yes, out);
                out.push(b' ');
                calculator_text(no, out);
                out.extend_from_slice(b" ifelse");
            }
        }
    }
    out.extend_from_slice(b" }");
}

/// A shading (8.7.4.5), in the two gradient types and the function-based one.
///
/// **`#[non_exhaustive]`**: 8.7.4.5 defines seven and this writer emits three.
/// The four mesh types have readers in this repository already, so each is an
/// addition rather than a redesign.
///
/// A ball, lit from above and to the left:
///
/// ```
/// use tinker_pdf_cos::{DeviceSpace, DocumentBuilder, Function, Shading};
///
/// let light = |from: f64, to: f64| Function::Exponential {
///     domain: [0.0, 1.0],
///     c0: vec![from],
///     c1: vec![to],
///     n: 1.5,
/// };
/// let ball = Shading::Radial {
///     color_space: DeviceSpace::Gray,
///     coords: [40.0, 60.0, 0.0, 50.0, 50.0, 40.0],
///     function: light(1.0, 0.1),
///     extend: (false, false),
/// };
/// let mut builder = DocumentBuilder::new();
/// assert!(builder.add_shading(b"Ball", &ball));
/// builder.add_page(100.0, 100.0, |page| {
///     assert!(page.shading(b"Ball"));
///     assert!(!page.shading(b"Cube"), "there is none");
/// });
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Shading {
    /// Type 1, function-based (8.7.4.5.2): a colour at every point of a
    /// rectangle, the function's two inputs the point's own coordinates.
    ///
    /// What a colour that is no function of one parameter is made of — a
    /// sweep around a centre, whose colour is a function of the angle.
    /// **No `/Matrix`**: the domain is in the shading's own space, which is
    /// the space the shading is painted in, 8.7.4.5.2's default, so a caller
    /// that wants it elsewhere paints it under a `cm`. Outside the domain the
    /// shading paints nothing.
    FunctionBased {
        /// `/ColorSpace`.
        color_space: DeviceSpace,
        /// `/Domain`, as Table 79 orders it: `[x0 x1 y0 y1]`.
        domain: [f64; 4],
        /// `/Function`: two inputs, `x` then `y`, and one output per colour
        /// component — so a calculator or a sampled table, the two types that
        /// take more than one input.
        function: Function,
    },
    /// Type 2, axial (8.7.4.5.3).
    Axial {
        /// `/ColorSpace`.
        color_space: DeviceSpace,
        /// `/Coords`, as `[x0 y0 x1 y1]`: the axis, in shading space.
        coords: [f64; 4],
        /// `/Function`, whose output count is the colour space's.
        function: Function,
        /// `/Extend`, beyond the axis's start and end.
        extend: (bool, bool),
    },
    /// Type 3, radial (8.7.4.5.4).
    ///
    /// Not an axial shading with a radius bolted on: 8.7.4.5.4 blends between
    /// two **circles**, so the geometry is six numbers rather than four and a
    /// writer sharing one code path with type 2 would have nowhere to put the
    /// radii.
    Radial {
        /// `/ColorSpace`.
        color_space: DeviceSpace,
        /// `/Coords`, as `[x0 y0 r0 x1 y1 r1]`: the two circles.
        coords: [f64; 6],
        /// `/Function`.
        function: Function,
        /// `/Extend`, beyond the first and second circle.
        extend: (bool, bool),
    },
}

/// An optional content group (8.11.2.1) a [`DocumentBuilder`] registered —
/// a layer — for [`PageBuilder::optional`] to draw into, or content that
/// several layers decide about (8.11.2.2), which it draws into as well:
/// what [`DocumentBuilder::add_layer_membership`] returned. That is no layer,
/// and nothing that asks for one takes it.
///
/// A handle rather than a name the caller picks, because the name an `/OC`
/// sequence uses is a key in the page's `/Properties` that no caller has any
/// reason to spell, and a handle cannot be misspelled.
///
/// It is meaningful only to the builder that made it, and **carries which
/// builder that was**: every builder's first layer is its zeroth, so a
/// handle that was only the index would let another builder's layer draw
/// into whichever of this one's shares the position — a hidden one, say.
/// [`PageBuilder::optional`] refuses a handle from any other builder.
///
/// A layer that another document has, and that this one draws nothing into:
///
/// ```
/// use tinker_pdf_cos::{DocumentBuilder, LayerId};
///
/// let mut builder = DocumentBuilder::new();
/// let notes: LayerId = builder.add_layer("Notes", true).ok_or("no layers")?;
/// let theirs = DocumentBuilder::new().add_layer("Notes", true).ok_or("no layers")?;
/// assert_ne!(notes, theirs);
/// builder.add_page(200.0, 100.0, |page| {
///     assert!(page.optional(notes, |page| page.raw(b"0 0 100 50 re f")));
///     assert!(!page.optional(theirs, |page| page.raw(b"0 50 100 50 re f")));
/// });
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LayerId {
    /// The [`DocumentBuilder`] that registered it: see [`BuilderSerial`].
    builder: BuilderSerial,
    /// Its position among that builder's layers, or among its memberships.
    index: u32,
    /// Whether it is what several layers decide about, and no layer.
    is_membership: bool,
}

impl LayerId {
    /// The key it is registered under in `/Properties`.
    fn resource(self) -> Vec<u8> {
        let kind = if self.is_membership { "OM" } else { "OC" };
        format!("{kind}{}", self.index).into_bytes()
    }
}

/// Which [`DocumentBuilder`] a handle came from: a number no other builder
/// in this process was given.
///
/// **Never written to a file.** Two runs building the same document number
/// their builders differently, and the bytes they write are the same
/// (ruling 4), because what reaches the file is the layer's index alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct BuilderSerial(u64);

impl BuilderSerial {
    /// The next serial. 64 bits do not wrap at any rate builders can be made.
    fn next() -> BuilderSerial {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        BuilderSerial(NEXT.fetch_add(1, AtomicOrdering::Relaxed))
    }
}

/// What a `/DeviceN` space's attributes dictionary says (8.6.6.5, Table 71),
/// as far as this writer emits one.
///
/// `/Subtype` is left at its default, `/DeviceN`: an `/NChannel` space owes a
/// `/Process` dictionary and per-colorant rules this writer has no API for,
/// and claiming the subtype without them is a space a reader would reject.
///
/// A picture in black and a blue of its own, with what the blue looks like by itself:
///
/// ```
/// use tinker_pdf_cos::{CalculatorOp, DeviceNAttributes, DeviceSpace, DocumentBuilder, Function};
///
/// let mut builder = DocumentBuilder::new();
/// let blue = Function::Exponential {
///     domain: [0.0, 1.0],
///     c0: vec![0.0; 4],
///     c1: vec![1.0, 0.7, 0.0, 0.0],
///     n: 1.0,
/// };
/// builder.add_separation_color_space(b"Blue", b"Reflex Blue", DeviceSpace::Cmyk, &blue);
///
/// // Of a blue and a black, `{ exch dup 0.7 mul 0 4 -1 roll }`: cyan, magenta, yellow, black.
/// let (op, number) = (CalculatorOp::Operator, CalculatorOp::Number);
/// let of_the_blue = [op("exch"), op("dup"), number(0.7), op("mul"), number(0.0)];
/// let black_last = [number(4.0), number(-1.0), op("roll")];
/// let program = of_the_blue.into_iter().chain(black_last).collect();
/// let both =
///     Function::Calculator { domain: vec![[0.0, 1.0]; 2], range: vec![[0.0, 1.0]; 4], program };
/// let attributes = DeviceNAttributes { colorants: &[b"Blue"] };
/// assert!(builder.add_device_n_color_space(
///     b"Duotone",
///     &[b"Reflex Blue", b"Black"],
///     DeviceSpace::Cmyk,
///     &both,
///     Some(&attributes),
/// ));
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DeviceNAttributes<'a> {
    /// `/Colorants`: `/Separation` spaces registered with
    /// [`DocumentBuilder::add_separation_color_space`], by resource name. Each
    /// is written under its own colorant name, which is how Table 71 keys the
    /// dictionary.
    pub colorants: &'a [&'a [u8]],
}

/// `/TilingType` (Table 75): how a reader may adjust a cell's spacing.
///
/// Bricks for a drawing on paper, whose joints may not run into one another, and for a screen
/// that is to be quick:
///
/// ```
/// use tinker_pdf_cos::{DocumentBuilder, TilingPattern, TilingType};
///
/// let mut builder = DocumentBuilder::new();
/// for (name, tiling_type) in
///     [(&b"Paper"[..], TilingType::NoDistortion), (b"Screen", TilingType::FasterTiling)]
/// {
///     let bricks = TilingPattern {
///         bbox: [0.0, 0.0, 12.0, 6.0],
///         x_step: 12.0,
///         y_step: 6.0,
///         matrix: None,
///         tiling_type,
///         content: b"0.7 0.3 0.2 rg 0.5 0.5 11 5 re f",
///     };
///     assert!(builder.add_tiling_pattern(name, &bricks));
/// }
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TilingType {
    /// 1: constant spacing. Cells are distorted by up to a device pixel so the
    /// spacing is the same everywhere.
    ConstantSpacing,
    /// 2: no distortion. The cell is placed exactly and the spacing varies.
    NoDistortion,
    /// 3: constant spacing and faster tiling. As 1, with more distortion
    /// permitted.
    FasterTiling,
}

/// A shading pattern, `/PatternType 2` (8.7.4.5.5).
///
/// The other half of [`Shading`], and it is a **different capability** rather
/// than a spelling of the same one. `PageBuilder::shading` writes 8.7.4.1's
/// `sh`, which floods the current clip: a caller filling a *shape* has to make
/// that shape the clip first, and a caller **stroking** one, or setting text in
/// one, has no such move at all — a stroke is not a region and a glyph outline
/// is not a clip a content stream can state. A shading pattern is a colour, so
/// it reaches `scn`, `SCN` and every operator that takes one.
///
/// A title in a colour that runs from one end of it to the other:
///
/// ```
/// use tinker_pdf_cos::{DeviceSpace, DocumentBuilder, Function, Shading, ShadingPattern};
///
/// let function = Function::Exponential {
///     domain: [0.0, 1.0],
///     c0: vec![0.8, 0.2, 0.1],
///     c1: vec![0.2, 0.2, 0.8],
///     n: 1.0,
/// };
/// let shading = Shading::Axial {
///     color_space: DeviceSpace::Rgb,
///     coords: [20.0, 0.0, 180.0, 0.0],
///     function,
///     extend: (true, true),
/// };
/// let mut builder = DocumentBuilder::new();
/// builder.add_base_font(b"F", b"Helvetica-Bold");
/// assert!(builder.add_shading_pattern(b"Run", &ShadingPattern { shading, matrix: None }));
/// builder.add_page(200.0, 100.0, |page| {
///     assert!(page.set_fill_pattern(b"Run"));
///     page.text(b"F", 24.0, 20.0, 40.0, "Harbours");
///     assert!(!page.shading(b"Run"), "it is a colour, and no shading of the page's");
/// });
/// ```
pub struct ShadingPattern {
    /// `/Shading`, written as its own indirect object.
    pub shading: Shading,
    /// `/Matrix`, mapping pattern space into the **default** coordinate system
    /// of the page the pattern is used on — 8.7.3.1's rule, which 8.7.4.5.5
    /// inherits whole, so this ignores whatever transform is in force when the
    /// pattern is set. `None` for the identity.
    pub matrix: Option<[f64; 6]>,
}

/// A tiling pattern, `/PatternType 1` (8.7.3).
///
/// `/PaintType` is always 1, a **coloured** pattern, and the reason is written
/// here rather than left as a gap: an uncoloured pattern is named through a
/// `[/Pattern base]` colour space, which has to be a `/ColorSpace` resource,
/// and this writer has no API for one. Emitting a `/PaintType 2` pattern that
/// no page could then name would be a feature that does not work.
///
/// A hatched part of a plan, as a border and as a ground:
///
/// ```
/// use tinker_pdf_cos::{DocumentBuilder, TilingPattern, TilingType};
///
/// let hatch = TilingPattern {
///     bbox: [0.0, 0.0, 6.0, 6.0],
///     x_step: 6.0,
///     y_step: 6.0,
///     matrix: None,
///     tiling_type: TilingType::ConstantSpacing,
///     content: b"0.5 w 0 0 m 6 6 l S",
/// };
/// let mut builder = DocumentBuilder::new();
/// assert!(builder.add_tiling_pattern(b"Hatch", &hatch));
/// builder.add_page(200.0, 100.0, |page| {
///     assert!(page.set_fill_pattern(b"Hatch"));
///     page.raw(b"20 20 60 60 re f");
///     assert!(page.set_stroke_pattern(b"Hatch"));
///     page.raw(b"8 w 110 20 60 60 re S");
/// });
/// let endless = TilingPattern { x_step: 0.0, ..hatch };
/// assert!(!builder.add_tiling_pattern(b"Endless", &endless));
/// ```
pub struct TilingPattern<'a> {
    /// `/BBox`, the cell, as `[x0 y0 x1 y1]`. Degenerate boxes are refused for
    /// [`FormXObject::bbox`]'s reason.
    pub bbox: [f64; 4],
    /// `/XStep`: the horizontal spacing between cells, which 8.7.3.1 allows to
    /// differ from the cell's own width. Zero is invalid.
    pub x_step: f64,
    /// `/YStep`, likewise.
    pub y_step: f64,
    /// `/Matrix`, mapping pattern space into the **default** coordinate system
    /// of the page the pattern is used on — not into whatever transform is in
    /// force when it is set (8.7.3.1). `None` for the identity.
    pub matrix: Option<[f64; 6]>,
    /// `/TilingType`.
    pub tiling_type: TilingType,
    /// The cell's content stream, in operator bytes.
    pub content: &'a [u8],
}

/// One glyph to draw, addressed by **index**, with the text it stands for.
///
/// This is the pair a simple font cannot carry. A `/TrueType` font with
/// `/WinAnsiEncoding` addresses a glyph by putting a character code in the
/// string and letting the font's `cmap` decide — which is correct exactly
/// while that `cmap` and WinAnsi agree, and produces readable, plausible,
/// wrong text when they do not. Stating the glyph and the text separately is
/// the only shape in which both are said.
///
/// A glyph that is drawn for two letters at once, and that is found by whoever looks for
/// either:
///
/// ```
/// # use tinker_pdf_cos::{font, pages, CosDocument};
/// use tinker_pdf_cos::{DocumentBuilder, Glyph};
///
/// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
/// # let program = std::fs::read(path)?;
/// let mut builder = DocumentBuilder::new();
/// builder.add_cid_font(b"F", b"TwoColours", &program);
/// let joined = Glyph { id: 1, text: "Æ" };
/// let word = [Glyph { text: "AE", ..joined }, Glyph { id: 4, text: " " }];
/// builder.add_page(200.0, 100.0, |page| assert!(page.glyphs(b"F", 12.0, 20.0, 40.0, &word)));
///
/// let doc = CosDocument::open(builder.finish())?;
/// let page = pages::at(&doc, 0).ok_or("no page")?;
/// let resources = page.resources.as_deref().ok_or("no resources")?;
/// let fonts = font::from_resources(&doc, resources);
/// let font = fonts.get(&doc.intern(b"F")).ok_or("no font")?;
/// assert_eq!(font.text_of(1), "AE");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Glyph<'a> {
    /// The glyph index in the font program.
    ///
    /// Under `/Encoding /Identity-H` with `/CIDToGIDMap /Identity` this one
    /// number is the code in the string, the CID and the glyph index at once,
    /// which is what makes an index addressable at all.
    pub id: u16,
    /// The characters this glyph stands for, for `/ToUnicode`.
    ///
    /// Three shapes are all normal and all supported. Empty: the glyph stands
    /// for nothing extractable. One character: the ordinary case. Several: a
    /// ligature, where one glyph stands for `"ffi"`. And several glyphs may
    /// each name the **same** character, which is what an alternate or a
    /// positional form is.
    pub text: &'a str,
}

/// What one piece of a [`PageBuilder::text_pieces`] text object shows.
///
/// A letter of one font in the middle of a line of another, on one baseline:
///
/// ```
/// use tinker_pdf_cos::{DocumentBuilder, Glyph, PieceText, TextPiece};
///
/// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
/// # let program = std::fs::read(path)?;
/// let mut builder = DocumentBuilder::new();
/// builder.add_base_font(b"Text", b"Helvetica");
/// builder.add_cid_font(b"Signs", b"TwoColours", &program);
/// let words = |codes: &'static [u8], characters| PieceText::Codes { codes, characters };
/// let sign = [Glyph { id: 1, text: "A" }];
/// let line = [
///     TextPiece { font: b"Text", x: 20.0, text: words(b"Berth ", "Berth ") },
///     TextPiece { font: b"Signs", x: 53.0, text: PieceText::Glyphs(&sign) },
///     TextPiece { font: b"Text", x: 63.0, text: words(b" is free", " is free") },
/// ];
/// builder.add_page(200.0, 100.0, |page| {
///     assert!(page.text_pieces(12.0, 40.0, (0.0, 0.0), &line));
/// });
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PieceText<'a> {
    /// Codes in a simple font and the characters they stand for, as
    /// [`PageBuilder::encoded_text`] takes them.
    Codes {
        /// The codes, written and not interpreted.
        codes: &'a [u8],
        /// What they stand for, recorded and not written.
        characters: &'a str,
    },
    /// Glyphs of a composite font, as [`PageBuilder::glyphs`] takes them.
    Glyphs(&'a [Glyph<'a>]),
    /// Codes in a simple font whose code 32 is **not a word space** — one
    /// whose encoding puts a character of the document's there, as a
    /// `/Differences` array from 32 does ([`DocumentBuilder::add_named_font`])
    /// — and the characters they stand for, as [`PieceText::Codes`] takes
    /// them.
    ///
    /// Written at a word spacing of zero, as a composite font's piece is:
    /// 9.3.3 applies `Tw` to every single-byte code 32, whatever glyph the
    /// font draws there, so at the caller's word spacing every glyph after
    /// such a code in its string would be drawn a word spacing right of where
    /// the caller placed it.
    UnspacedCodes {
        /// The codes, written and not interpreted.
        codes: &'a [u8],
        /// What they stand for, recorded and not written.
        characters: &'a str,
    },
}

/// One piece of a [`PageBuilder::text_pieces`] text object: a font, where
/// along the baseline the piece starts, in points from the page's left, and
/// what it shows from there.
///
/// A price at the right of a line, in the same line as what it is of:
///
/// ```
/// # use tinker_pdf_cos::{pages, CosDocument};
/// use tinker_pdf_cos::{DocumentBuilder, PieceText, TextPiece};
///
/// let mut builder = DocumentBuilder::new();
/// builder.add_base_font(b"F", b"Helvetica");
/// let text = |codes: &'static [u8], characters| PieceText::Codes { codes, characters };
/// let what = TextPiece { font: b"F", x: 20.0, text: text(b"Mooring", "Mooring") };
/// let price = TextPiece { x: 150.0, text: text(b"12.50", "12.50"), ..what };
/// builder.add_page(200.0, 100.0, |page| {
///     assert!(page.text_pieces(12.0, 40.0, (0.0, 0.0), &[what, price]));
/// });
///
/// let doc = CosDocument::open(builder.finish())?;
/// let page = pages::at(&doc, 0).ok_or("no page")?;
/// let content = String::from_utf8(pages::content_bytes(&doc, &page))?;
/// assert_eq!(content.matches("BT").count(), 1);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextPiece<'a> {
    /// The font resource, registered with the document as
    /// [`PageBuilder::encoded_text`] or [`PageBuilder::glyphs`] needs it.
    pub font: &'a [u8],
    /// Where the piece's first glyph is drawn.
    pub x: f64,
    /// What it draws.
    pub text: PieceText<'a>,
}

/// One glyph of a run the **caller** laid out, for
/// [`DocumentBuilder::glyph_run`] (gap 30, milestone 7).
///
/// [`PageBuilder::glyphs`] draws a run at one position and lets the font's own
/// advances decide where every glyph after the first lands, which is what a
/// caller writing text wants. A caller reading a document that states each
/// glyph's position — an XPS `Glyphs` run does, and 9.4.3 is how PDF says the
/// same thing — has the positions already and needs the advances *not* to
/// decide them.
///
/// Both coordinates are in **unscaled text space**: one unit of whatever space
/// the run's matrix maps from, which is the space 9.4.4's `Tm` translation is
/// stated in. They are not multiplied by the font size, because 9.4.2's
/// displacement is not either.
///
/// A letter with another above it to the right, as a power stands, each where the caller's own
/// layout put it:
///
/// ```
/// use tinker_pdf_cos::{DocumentBuilder, Glyph, PlacedGlyph};
///
/// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
/// # let program = std::fs::read(path)?;
/// let mut builder = DocumentBuilder::new();
/// builder.add_cid_font(b"F", b"TwoColours", &program);
/// let glyph = Glyph { id: 1, text: "A" };
/// let power =
///     [PlacedGlyph { glyph, x: 0.0, rise: 0.0 }, PlacedGlyph { glyph, x: 10.0, rise: 4.5 }];
/// let mut content = Vec::new();
/// let at = [1.0, 0.0, 0.0, 1.0, 20.0, 40.0];
/// assert!(builder.glyph_run(&mut content, b"F", 12.0, at, &power));
/// assert!(String::from_utf8(content.clone())?.contains("4.5 Ts"));
/// builder.add_page(200.0, 100.0, |page| page.raw(&content));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlacedGlyph<'a> {
    /// The glyph, and the text it stands for.
    pub glyph: Glyph<'a>,
    /// Its origin along the baseline, from the run's own origin.
    pub x: f64,
    /// Its origin off the baseline, positive away from the descenders —
    /// 9.4.3's `Ts`, which displaces the glyph and leaves the pen where it
    /// was.
    pub rise: f64,
}

/// Glyphs of a run [`DocumentBuilder::glyph_run_stated`] or
/// [`DocumentBuilder::colour_glyph_run_stated`] draws inside
/// `/Span <</ActualText …>> BDC … EMC`, in the run's own text object
/// (14.9.4): a reader reads `text` for them, in place of what their
/// `/ToUnicode` entries say, and nothing for them where `text` is empty.
///
/// A word broken at the end of a line, whose hyphen is none of it:
///
/// ```
/// use tinker_pdf_cos::{DocumentBuilder, Glyph, PlacedGlyph, StatedGlyphs};
///
/// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
/// # let program = std::fs::read(path)?;
/// let mut builder = DocumentBuilder::new();
/// builder.add_cid_font(b"F", b"TwoColours", &program);
/// let place = |id, text, x| PlacedGlyph { glyph: Glyph { id, text }, x, rise: 0.0 };
/// let line = [place(1, "A", 0.0), place(1, "A", 9.6), place(4, "-", 19.2)];
/// let hyphen = StatedGlyphs { glyphs: 2..3, text: "" };
///
/// let mut content = Vec::new();
/// let at = [1.0, 0.0, 0.0, 1.0, 20.0, 40.0];
/// assert!(builder.glyph_run_stated(&mut content, b"F", 12.0, at, &line, &[hyphen]));
/// assert!(String::from_utf8(content)?.contains("/ActualText"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatedGlyphs<'a> {
    /// The glyphs it holds, by their places in the run.
    pub glyphs: core::ops::Range<usize>,
    /// What a reader reads for them.
    pub text: &'a str,
}

/// One glyph of a font text is drawn in as a reader of the finished document
/// reads it ([`DocumentBuilder::glyph_readings`]).
///
/// Whether what a reader copies off a line is what was typed:
///
/// ```
/// use tinker_pdf_cos::{DocumentBuilder, Glyph, GlyphReading, PlacedGlyph};
///
/// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
/// # let program = std::fs::read(path)?;
/// let mut builder = DocumentBuilder::new();
/// builder.add_cid_font(b"F", b"TwoColours", &program);
/// let line = [Glyph { id: 1, text: "A" }, Glyph { id: 4, text: " " }];
/// let placed = line.map(|glyph| PlacedGlyph { glyph, x: 0.0, rise: 0.0 });
/// builder.glyph_run(&mut Vec::new(), b"F", 12.0, [1.0, 0.0, 0.0, 1.0, 20.0, 40.0], &placed);
///
/// let readings: Vec<GlyphReading> = builder.glyph_readings(b"F", &line).ok_or("no such font")?;
/// let copied: String = readings.iter().map(|reading| reading.text.as_str()).collect();
/// assert_eq!(copied, "A ");
/// assert_eq!((readings[0].code.as_slice(), readings[0].width), (&[0, 1][..], 800.0));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct GlyphReading {
    /// The bytes of a string that show it: two in a composite font (9.7.6.2),
    /// one in a simple one.
    pub code: Vec<u8>,
    /// The text the document gives the code; empty where it gives none.
    pub text: String,
    /// How far its `/W` or `/Widths` entry moves the pen, in thousandths of
    /// an em.
    pub width: f64,
}

/// One colour glyph's procedure, for [`DocumentBuilder::add_colour_glyph`]
/// (`docs/design/colour-fonts.md`, *The PDF object*).
///
/// Everything is in the face's own font units, `unitsPerEm` to the em: the
/// advance `hmtx` gives the glyph, the box it draws inside and the operators
/// that draw it. The operators name only resources already registered with
/// the builder: the glyph's form takes the document's resources at the moment
/// it is added, as [`DocumentBuilder::add_form`] does.
///
/// A traffic light as a letter of a font, whose colours are drawn by operators:
///
/// ```
/// use tinker_pdf_cos::{ColourGlyph, DocumentBuilder, Glyph, PlacedGlyph};
///
/// let light = ColourGlyph {
///     id: 7,
///     advance: 600.0,
///     bbox: [0.0, 0.0, 600.0, 900.0],
///     content: b"0.9 0.2 0.1 rg 150 500 300 300 re f 0.1 0.7 0.2 rg 150 100 300 300 re f",
/// };
/// let mut builder = DocumentBuilder::new();
/// assert!(builder.add_colour_font(b"Signs", b"Signs", 1000));
/// assert!(builder.add_colour_glyph(b"Signs", &light));
/// assert!(!builder.add_colour_glyph(b"Signs", &light), "it has one");
///
/// let line = [PlacedGlyph { glyph: Glyph { id: 7, text: "🚦" }, x: 0.0, rise: 0.0 }];
/// let mut content = Vec::new();
/// let at = [1.0, 0.0, 0.0, 1.0, 20.0, 40.0];
/// assert!(builder.colour_glyph_run(&mut content, b"Signs", 24.0, at, &line));
/// builder.add_page(200.0, 100.0, |page| page.raw(&content));
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColourGlyph<'a> {
    /// The glyph index in the face.
    pub id: u16,
    /// Its advance, in font units: what `/Widths` and `d0` state, and what a
    /// run's pen moves by.
    pub advance: f64,
    /// `[x0 y0 x1 y1]`, in font units: the glyph's clip box, or the bounds of
    /// what [`ColourGlyph::content`] draws — its form's `/BBox`, which clips
    /// it. Read only where the content is not empty.
    pub bbox: [f64; 4],
    /// The operators that draw it, as a form's content, starting from the
    /// graphics state the text is shown in. Empty for a glyph that draws
    /// nothing — a space — whose procedure is its width alone.
    pub content: &'a [u8],
}

/// How many codes one of a colour face's Type 3 fonts gives its glyphs: every
/// single-byte code but 32, which 9.3.3 applies the word spacing to whatever
/// glyph a simple font draws there.
const COLOUR_CODES: usize = 255;

/// The code the `k`th glyph a colour face's Type 3 font is given takes: 0 to
/// 31, then 33 to 255.
fn colour_code(k: usize) -> Option<u8> {
    if k >= COLOUR_CODES {
        return None;
    }
    let k = u8::try_from(k).ok()?;
    Some(if k < 32 { k } else { k + 1 })
}

/// A colour face registered with [`DocumentBuilder::add_colour_font`]: its
/// glyphs' procedures, and the Type 3 fonts its runs' codes fill.
struct ColourFont {
    resource: Vec<u8>,
    /// The `/FontName` its font descriptors state.
    name: Vec<u8>,
    units_per_em: u16,
    glyphs: BTreeMap<u16, ColourProcedure>,
    /// Each Type 3 font the face's codes fill, in order: the first under the
    /// face's own resource name, each later one under a name of its own.
    parts: Vec<ColourPart>,
    /// The font and the code each glyph a run drew was given.
    codes: BTreeMap<u16, (usize, u8)>,
    /// The text each glyph a run drew stands for: the first non-empty text
    /// it was drawn with, as `/ToUnicode` is one function of the code.
    texts: BTreeMap<u16, String>,
}

impl ColourFont {
    /// The face by the number of its first font, which its resource name
    /// stands for.
    fn number(&self) -> FontNumber {
        self.parts.first().map_or(0, |part| part.font_ref.num)
    }
}

/// One glyph's procedure, as the face holds it until `finish` writes the
/// glyphs its runs drew.
struct ColourProcedure {
    /// Its advance in the 1000-unit glyph space `/FontMatrix` scales, as the
    /// file will state it.
    width: f64,
    /// Its form's `/BBox`, in font units; `None` for a glyph that draws
    /// nothing.
    bbox: Option<[f64; 4]>,
    content: Vec<u8>,
    /// The document's resources when the glyph was added, less the other
    /// glyphs' forms.
    resources: Dict,
    /// Its form's document-wide name and object, given the first time a run
    /// draws it; `None` until then, and for a glyph that draws nothing.
    form: Option<(Vec<u8>, ObjRef)>,
}

/// One Type 3 font of a colour face.
struct ColourPart {
    resource: Vec<u8>,
    font_ref: ObjRef,
    /// The glyphs given codes in it, in code order.
    glyphs: Vec<u16>,
}

/// The resources one page, form or pattern may name.
///
/// Held as one value rather than as six fields because a form XObject and a
/// pattern each need the same `/Resources` a page does, and three copies of
/// the assembly would be three places for a resource kind to be forgotten.
#[derive(Clone, Default)]
struct ResourceSet {
    fonts: Vec<(Vec<u8>, ObjRef)>,
    images: Vec<(Vec<u8>, ObjRef)>,
    forms: Vec<(Vec<u8>, ObjRef)>,
    ext_gstates: Vec<(Vec<u8>, ObjRef)>,
    shadings: Vec<(Vec<u8>, ObjRef)>,
    patterns: Vec<(Vec<u8>, ObjRef)>,
    color_spaces: Vec<(Vec<u8>, ObjRef)>,
    /// `/Properties` (14.6.2): the optional content groups
    /// [`DocumentBuilder::add_layer`] registered, under the names an `/OC`
    /// marked-content sequence uses for them (8.11.3.2).
    properties: Vec<(Vec<u8>, ObjRef)>,
    /// `/N` for each registered `/ICCBased` space, by resource name.
    ///
    /// Carried beside `color_spaces` rather than inside it because the
    /// `/Resources` assembly above is one loop over six identically shaped
    /// lists, and widening the tuple would widen all six. What it buys is that
    /// [`PageBuilder::set_fill_icc`] can write **exactly** the operand count
    /// 8.6.5.5 declares, instead of trusting a caller to count to `/N`.
    icc_channels: BTreeMap<Vec<u8>, u8>,
    /// How many tint components each registered `/Separation` (one) or
    /// `/DeviceN` (one per colorant) space takes, by resource name — the
    /// operand count of `scn` in that space (8.6.6.4, 8.6.6.5), kept for
    /// [`PageBuilder::set_fill_tint`]'s reason `icc_channels` is kept for
    /// [`PageBuilder::set_fill_icc`]'s.
    tints: BTreeMap<Vec<u8>, usize>,
    /// Each registered CIE-based space, by resource name, for
    /// [`PageBuilder::set_fill_cie`]: its component count, and the ranges it
    /// clamps to, which for `/Lab` are the space's own `/Range`.
    cie: BTreeMap<Vec<u8>, CieSpace>,
    /// How large each form that is a placed page is, by resource name, for
    /// [`PageBuilder::image`].
    placed: BTreeMap<Vec<u8>, (f64, f64)>,
    /// Where the first row and column go of each image whose samples are not
    /// stored as they are shown, by resource name
    /// ([`DocumentBuilder::orient_image`]).
    turned: BTreeMap<Vec<u8>, ImageOrientation>,
}

impl ResourceSet {
    /// The `/Resources` dictionary, carrying the sub-dictionaries that have
    /// anything in them and no others.
    ///
    /// Images and forms share `/XObject`, because 8.8 gives them one
    /// dictionary and tells them apart by `/Subtype`. Forms are written
    /// second, so a form registered under a name an image already holds
    /// replaces it — the same last-registration-wins rule two images under one
    /// name already follow.
    fn dict(&self, names: &NameTable) -> Dict {
        let mut xobjects = Dict::new();
        for (resource, reference) in self.images.iter().chain(self.forms.iter()) {
            xobjects.insert(names.intern(resource), Object::Ref(*reference));
        }

        let mut out = Dict::new();
        for (key, entries) in [
            (&b"Font"[..], &self.fonts),
            (b"ExtGState", &self.ext_gstates),
            (b"Shading", &self.shadings),
            (b"Pattern", &self.patterns),
            (b"ColorSpace", &self.color_spaces),
            (b"Properties", &self.properties),
        ] {
            if entries.is_empty() {
                continue;
            }
            let mut sub = Dict::new();
            for (resource, reference) in entries {
                sub.insert(names.intern(resource), Object::Ref(*reference));
            }
            out.insert(names.intern(key), Object::Dict(sub));
        }
        if !xobjects.is_empty() {
            out.insert(names.intern(b"XObject"), Object::Dict(xobjects));
        }
        out
    }
}

impl ResourceSet {
    /// Adds what `from` holds under names this set does not: a page's own
    /// set given what its document registered since the page was begun. A
    /// name the set has keeps what it names here.
    fn lend(&mut self, from: &ResourceSet) {
        // A registration only ever adds to the end of its list, so two lists
        // of one length ending in one entry are one list.
        if self.color_spaces.len() != from.color_spaces.len() {
            for (name, _) in &from.color_spaces {
                if holds(&self.color_spaces, name) {
                    continue;
                }
                if let Some(channels) = from.icc_channels.get(name) {
                    self.icc_channels.insert(name.clone(), *channels);
                }
                if let Some(components) = from.tints.get(name) {
                    self.tints.insert(name.clone(), *components);
                }
                if let Some(space) = from.cie.get(name) {
                    self.cie.insert(name.clone(), *space);
                }
            }
        }
        if self.forms.len() != from.forms.len() || self.forms.last() != from.forms.last() {
            for (name, size) in &from.placed {
                if !holds(&self.forms, name) {
                    self.placed.insert(name.clone(), *size);
                }
            }
        }
        if self.images.len() != from.images.len() || self.images.last() != from.images.last() {
            for (name, orientation) in &from.turned {
                if !holds(&self.images, name) {
                    self.turned.insert(name.clone(), *orientation);
                }
            }
        }
        for (into, from) in [
            (&mut self.fonts, &from.fonts),
            (&mut self.images, &from.images),
            (&mut self.forms, &from.forms),
            (&mut self.ext_gstates, &from.ext_gstates),
            (&mut self.shadings, &from.shadings),
            (&mut self.patterns, &from.patterns),
            (&mut self.color_spaces, &from.color_spaces),
            (&mut self.properties, &from.properties),
        ] {
            if into.len() == from.len() && into.last() == from.last() {
                continue;
            }
            let held = crate::sort::set(into.iter().map(|(name, _)| name.clone()));
            into.extend(
                from.iter()
                    .filter(|(name, _)| !held.contains(name))
                    .cloned(),
            );
        }
    }
}

impl ResourceSet {
    /// The font `resource` stands for: the last it was given, which is the
    /// one [`ResourceSet::dict`] writes.
    fn font(&self, resource: &[u8]) -> Option<FontNumber> {
        let mut named = self.fonts.iter().rev();
        let (_, font) = named.find(|(name, _)| name == resource)?;
        Some(font.num)
    }

    /// Has these name one image and no form: `image`, as `resource`, whose first
    /// row and column go where `orientation` has them.
    fn draws_only(&mut self, resource: &[u8], image: ObjRef, orientation: ImageOrientation) {
        self.images = vec![(resource.to_vec(), image)];
        self.forms.clear();
        self.placed.clear();
        self.turned.clear();
        if orientation != ImageOrientation::TopLeft {
            self.turned.insert(resource.to_vec(), orientation);
        }
    }

    /// The transform that draws the image or the placed page `resource` names in
    /// the rectangle `w` wide and `h` high whose lower-left corner is `(x, y)`,
    /// an image as it is shown and a placed page from the size its own document
    /// shows it at.
    fn placing(&self, resource: &[u8], [x, y, w, h]: [f64; 4]) -> [f64; 6] {
        if let Some((wide, high)) = self.placed.get(resource) {
            return [w / wide, 0.0, 0.0, h / high, x, y];
        }
        let Some(orientation) = self.turned.get(resource) else {
            return [w, 0.0, 0.0, h, x, y];
        };
        // Its entries are ones, less than nothing or more, and nothings, of which
        // one that is less than nothing is written as any other.
        let [a, b, c, d, e, f] = orientation.matrix();
        let scaled = [a * w, b * h, c * w, d * h].map(|side| side + 0.0);
        [
            scaled[0],
            scaled[1],
            scaled[2],
            scaled[3],
            e * w + x,
            f * h + y,
        ]
    }
}

/// A font of the document, by the number of its object. What is drawn in a
/// font is kept by this and not by the resource name it was drawn under,
/// which a caller may give to another font for the pages after.
type FontNumber = u32;

/// Whether a resource name is already registered in a list.
fn holds(entries: &[(Vec<u8>, ObjRef)], resource: &[u8]) -> bool {
    entries.iter().any(|(name, _)| name == resource)
}

/// Whether every number in a slice is finite.
///
/// A `NaN` or an infinity would reach the file as `NaN` or `inf`, which is not
/// a PDF number at all — so it is refused at the door rather than serialised
/// into a token no reader can lex.
pub(crate) fn all_finite(values: &[f64]) -> bool {
    values.iter().all(|v| v.is_finite())
}

/// The box between two opposite corners (7.9.5), its lower-left one first, in
/// the numbers the file will state it in; or `None` for a corner that is no
/// finite number and for a box those numbers give no area.
pub(crate) fn box_between(corners: [f64; 4]) -> Option<[f64; 4]> {
    if !all_finite(&corners) {
        return None;
    }
    let [x0, y0, x1, y1] = corners.map(crate::write::written_real);
    let [left, bottom, right, top] = [x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)];
    let has_area = right > left && top > bottom && all_finite(&[right - left, top - bottom]);
    has_area.then_some([left, bottom, right, top])
}

/// 11.6.4.4's range for an alpha constant.
///
/// Refused rather than clamped. A caller that asks for 1.5 has made an
/// arithmetic mistake somewhere upstream, and silently writing 1.0 turns it
/// into a picture that is merely wrong instead of a call that failed.
fn is_alpha(value: f64) -> bool {
    value.is_finite() && (0.0..=1.0).contains(&value)
}

/// Whether a rectangle encloses an area, in the order `[x0 y0 x1 y1]`.
pub(crate) fn is_box(rect: &[f64; 4]) -> bool {
    all_finite(rect) && rect[2] > rect[0] && rect[3] > rect[1]
}

/// A rectangle with its corners in 7.9.5's order.
///
/// 7.9.5 says a rectangle "should" be written with its corners in lower-left,
/// upper-right order, and calls one written the other way round *normalised*
/// by the consumer. Doing it here means the file says what the specification
/// recommends; leaving it to the consumer means relying on every one of them
/// doing the same optional thing.
fn normalised(rect: [f64; 4]) -> [f64; 4] {
    [
        rect[0].min(rect[2]),
        rect[1].min(rect[3]),
        rect[0].max(rect[2]),
        rect[1].max(rect[3]),
    ]
}

/// How deeply a type 3 function may stitch functions that stitch functions.
///
/// **Not a resource bound, and it stays out of `bounds_ledger.rs` for that
/// reason.** Nothing here is read from a file: a [`Function`] is a value the
/// caller already built in memory, so a constant over it could never be the
/// thing that stopped an attacker — which is gap 18a milestone 8's failure
/// reached from the other side. What it is instead is a **compatibility limit
/// taken from this repository's own reader**, whose `parse_function` stops at
/// depth eight. A writer that emitted a deeper nest would produce a file this
/// engine cannot read back, and a writer whose output its own reader refuses
/// is not a writer. It is checked iteratively, so a caller handing over a nest
/// a thousand deep is refused rather than overflowing a stack finding out.
const MAX_FUNCTION_DEPTH: u32 = 8;

/// The most colorants a `/DeviceN` space may name.
///
/// Not a resource bound either, for [`MAX_FUNCTION_DEPTH`]'s reason: it
/// limits a value the caller built. It is ISO 32000-1 Annex C's implementation
/// limit, which is the number a conforming reader is entitled to stop at, and
/// a writer emitting more would be writing a space some readers cannot open.
const MAX_DEVICE_N_COLORANTS: usize = 32;

/// DeviceCMYK's four process colorants (8.6.6.4), which a `/DeviceN` may
/// name without being a spot colour — the colorants ISO 19005-2 6.2.4.4 asks
/// a `/Colorants` entry of are the others, `/None` aside.
const PROCESS_COLORANTS: [&[u8]; 4] = [b"Cyan", b"Magenta", b"Yellow", b"Black"];

/// The most entries one section of a CMap may hold: the ranges of a
/// `begincodespacerange`, the `<code> <text>` pairs of a `beginbfchar`.
///
/// The CMap specification's own limit, and not a resource bound either: a
/// longer section is a syntax error rather than an expense, so `/ToUnicode` is
/// written in blocks of this size however many glyphs a document draws.
const ENTRIES_PER_SECTION: usize = 100;

impl Function {
    /// Whether this is a function a reader can evaluate, given how many inputs
    /// it is handed and how many output components it has to produce.
    ///
    /// A gradient hands its function one input; a `/Separation` tint transform
    /// one; a `/DeviceN` one per colorant. Types 2 and 3 take exactly one
    /// (7.10.3, 7.10.4), so they are refused for anything else rather than
    /// written where a reader would evaluate them on the first input and
    /// ignore the rest.
    ///
    /// Checked without recursion. The tree is the caller's own value and its
    /// depth is the caller's choice, so a recursive validator would be a stack
    /// overflow reachable from a `Vec` push.
    fn is_valid(&self, inputs: usize, outputs: usize) -> bool {
        let mut stack = vec![(self, 0u32, inputs)];
        while let Some((function, depth, inputs)) = stack.pop() {
            if depth > MAX_FUNCTION_DEPTH {
                return false;
            }
            match function {
                Function::Exponential { domain, c0, c1, n } => {
                    if inputs != 1 {
                        return false;
                    }
                    if !all_finite(domain) || domain[1] <= domain[0] {
                        return false;
                    }
                    // 7.10.3: x is raised to /N, so a zero or negative
                    // exponent is undefined at the domain's own start rather
                    // than merely unusual.
                    if !n.is_finite() || *n <= 0.0 {
                        return false;
                    }
                    // 7.10.1: the function's range is what the shading's
                    // colour space asks for. A two-component function under
                    // `/DeviceRGB` hands a reader two numbers where it needs
                    // three, and what it invents for the third is its own
                    // business rather than this document's statement.
                    if c0.len() != outputs || c1.len() != outputs {
                        return false;
                    }
                    if !all_finite(c0) || !all_finite(c1) {
                        return false;
                    }
                }
                Function::Stitching {
                    domain,
                    functions,
                    bounds,
                    encode,
                } => {
                    if inputs != 1 {
                        return false;
                    }
                    if !all_finite(domain) || domain[1] <= domain[0] {
                        return false;
                    }
                    // 7.10.4's arithmetic, and the half of a gradient that
                    // gets it wrong: k sub-functions want k-1 bounds and k
                    // encode pairs.
                    if functions.is_empty()
                        || bounds.len() + 1 != functions.len()
                        || encode.len() != functions.len()
                    {
                        return false;
                    }
                    if !all_finite(bounds) || encode.iter().any(|e| !all_finite(e)) {
                        return false;
                    }
                    // 7.10.4: Domain0 < Bounds0 < ... < Bounds(k-2) < Domain1,
                    // strictly. An equal pair names an empty subdomain, which
                    // is a sub-function that can never be reached.
                    let mut previous = domain[0];
                    for bound in bounds {
                        if *bound <= previous {
                            return false;
                        }
                        previous = *bound;
                    }
                    if domain[1] <= previous {
                        return false;
                    }
                    for sub in functions {
                        stack.push((sub, depth + 1, 1));
                    }
                }
                Function::Sampled {
                    domain,
                    range,
                    size,
                    samples,
                } => {
                    // 7.10.2 makes `/Domain`, `/Range` and `/Size` required,
                    // one entry per input or output.
                    if domain.len() != inputs
                        || size.len() != inputs
                        || range.len() != outputs
                        || inputs == 0
                        || outputs == 0
                    {
                        return false;
                    }
                    let ordered = |pair: &[f64; 2]| all_finite(pair) && pair[0] <= pair[1];
                    if !domain.iter().all(|pair| ordered(pair) && pair[0] < pair[1])
                        || !range.iter().all(ordered)
                    {
                        return false;
                    }
                    // Two samples an axis at least: one is a table with nothing
                    // to interpolate between, which 7.10.2's `/Encode` default
                    // would map the whole domain onto.
                    if size.iter().any(|count| *count < 2) {
                        return false;
                    }
                    let points = size.iter().try_fold(1usize, |total, count| {
                        usize::try_from(*count)
                            .ok()
                            .and_then(|c| total.checked_mul(c))
                    });
                    if points.and_then(|p| p.checked_mul(outputs)) != Some(samples.len()) {
                        return false;
                    }
                }
                Function::Calculator {
                    domain,
                    range,
                    program,
                } => {
                    // 7.10.1: `/Domain` is 2 x m and `/Range` 2 x n, and 7.10.5
                    // makes `/Range` required for this type.
                    if domain.len() != inputs || range.len() != outputs || inputs == 0 {
                        return false;
                    }
                    let ordered = |pair: &[f64; 2]| all_finite(pair) && pair[0] <= pair[1];
                    if !domain.iter().all(ordered) || !range.iter().all(ordered) {
                        return false;
                    }
                    let mut model = vec![None; inputs];
                    // The two outer braces are tokens too.
                    let mut tokens = 2;
                    if !check_calculator(program, &mut model, 0, &mut tokens) {
                        return false;
                    }
                    // Exactly one value per output. A reader takes the last
                    // `n` values, so a program leaving more writes outputs
                    // nobody meant, and one leaving fewer invents the rest.
                    if model.len() != outputs {
                        return false;
                    }
                }
            }
        }
        true
    }
}

/// A font whose program is embedded, held until `finish`.
///
/// The subset depends on what the document draws, which is not known when the
/// font is registered — so registration reserves object numbers and nothing
/// else.
struct Embedded {
    resource: Vec<u8>,
    base_font: Vec<u8>,
    program: Vec<u8>,
    file_ref: ObjRef,
    descriptor_ref: ObjRef,
    font_ref: ObjRef,
}

/// A composite font whose program is embedded, held until `finish`.
///
/// Five object numbers rather than [`Embedded`]'s three: 9.7.6 makes a Type0
/// font a pair — the font a page names and the **descendant** CIDFont that
/// carries the metrics and the descriptor — and the `/ToUnicode` CMap is a
/// stream of its own.
struct CidFont {
    resource: Vec<u8>,
    base_font: Vec<u8>,
    program: Arc<[u8]>,
    /// The code each of its glyphs is drawn by.
    codes: Codes,
    file_ref: ObjRef,
    descriptor_ref: ObjRef,
    descendant_ref: ObjRef,
    font_ref: ObjRef,
    to_unicode_ref: ObjRef,
    /// Whether [`DocumentBuilder::text_font`] registered it: a font text
    /// calls share, whose descriptor states the program's own figures.
    text: bool,
}

/// The six-letter tag and plus sign a subset font name carries (9.6.4).
///
/// Derived from the subset's own bytes rather than from a counter or a clock,
/// so the same document written twice produces the same name (ruling 4). Two
/// different subsets of the same face collide only if their bytes hash the
/// same, and a collision would merely give two fonts the same name, which is
/// legal.
///
/// Public because the *rewrite* side subsets fonts too, and a second
/// implementation of this would be two ways of naming the same bytes: a
/// document built here and the same document rewritten here would disagree
/// about what a subset of one face is called, for no reason a reader of either
/// file could see. One door, as with [`tinker_pdf_font::subset`] itself.
#[must_use]
pub fn subset_tag(program: &[u8]) -> Vec<u8> {
    // FNV-1a, for no reason beyond being short and well spread.
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for &byte in program {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }

    let mut tag = Vec::with_capacity(7);
    for _ in 0..6 {
        tag.push(b'A' + (hash % 26) as u8);
        hash /= 26;
    }
    tag.push(b'+');
    tag
}

/// `/W` for the codes a document drew, from the font's own `hmtx` (9.7.4.3).
///
/// Table 116's `c [w1 w2 ...]` form, one run per stretch of consecutive CIDs,
/// so a document drawing CIDs 5, 6, 7 and 40 writes two runs rather than
/// four singletons.
///
/// Keyed by the **code** — the CID, under `/Identity-H` — and measured at the
/// glyph that code selects, which [`FontProgram::glyph_for_code`] says. For
/// every program but a CID-keyed CFF the two are one number; for that one the
/// charset stands between them, and a `/W` keyed by glyph index would hand
/// each CID the width of whichever glyph shares its number.
///
/// `None` when the font states no advances at all — no `hmtx`, or an `hhea`
/// claiming no metrics. That is the one case where a width array would have to
/// be **invented**, and 9.7.4.3's `/DW` already says what to do about a CID
/// with no entry. Writing 500 for every glyph, which the simple-font path does
/// because 9.6.6.4 leaves it no choice, would be a number this document made
/// up presented as the font's.
///
/// `text` where the font is one text is set in, whose widths are stated
/// finer ([`text_width`]).
fn width_array(
    program: &FontProgram<'_>,
    ids: impl Iterator<Item = u16>,
    text: bool,
) -> Option<Vec<Object>> {
    let mut runs: Vec<(u16, Vec<Object>)> = Vec::new();
    for id in ids {
        let width = written_width(program.width(program.glyph_for_code(id))?, text);
        match runs.last_mut() {
            // `ids` arrives from a `BTreeMap`'s keys, so it is sorted and
            // duplicate-free; a run therefore continues exactly when the next
            // id is one more than the last written.
            Some((first, widths)) if usize::from(*first) + widths.len() == usize::from(id) => {
                widths.push(Object::Real(width));
            }
            _ => runs.push((id, vec![Object::Real(width)])),
        }
    }
    if runs.is_empty() {
        return None;
    }

    let mut out = Vec::with_capacity(runs.len() * 2);
    for (first, widths) in runs {
        out.push(Object::Int(i64::from(first)));
        out.push(Object::Array(widths));
    }
    Some(out)
}

/// The program a font is embedded as when its caller names no instance.
///
/// The program itself, a variable `glyf` face included, which every reader
/// draws at its default instance — except an sfnt whose outlines are only in
/// `CFF2`: 9.9 Table 126 gives `/FontFile2` `glyf` outlines and `/FontFile3`
/// `CFF ` ones, and no stream a `CFF2` table, so that face is embedded as its
/// default instance, which [`tinker_pdf_font::instantiate`] writes with a
/// `CFF ` table. `None` for a `CFF2` face the instancer refuses.
fn without_instance(program: &[u8]) -> Option<Vec<u8>> {
    // 0x43464632 `CFF2`; 0x676C7966 `glyf` and 0x43464620 `CFF `, either of
    // which `FontProgram::parse` reads first.
    let cff2_only = tinker_pdf_font::Sfnt::parse(program).is_some_and(|sfnt| {
        sfnt.table(0x4346_4632).is_some()
            && sfnt.table(0x676C_7966).is_none()
            && sfnt.table(0x4346_4620).is_none()
    });
    if cff2_only {
        return tinker_pdf_font::instantiate(program, &Instance::default()).ok();
    }
    Some(program.to_vec())
}

/// The program a font is embedded as at `instance`: the face's static
/// instance, which [`tinker_pdf_font::instantiate`] writes with no variation
/// table and with `CFF2` outlines as `CFF `.
///
/// A bare CFF program does not vary, so it is its own instance at any user
/// coordinates — a tag it has no axis for is ignored, as the face's own are
/// — and has no named instance. `None` for a named instance the program does
/// not have and for an instance the instancer refuses.
fn at_instance(program: &[u8], instance: &Instance) -> Option<Vec<u8>> {
    if tinker_pdf_font::Sfnt::parse(program).is_none() {
        return match instance {
            Instance::User(_) => Some(program.to_vec()),
            Instance::Named(_) => None,
        };
    }
    tinker_pdf_font::instantiate(program, instance).ok()
}

/// A font program, and the metrics and dictionary entries it decides.
///
/// Three shapes reach an embedding call and they are not interchangeable:
/// 9.9 Table 126 gives each one a different descriptor entry, and a
/// `/FontFile2` holding CFF outlines is a stream a conforming reader looks
/// for `glyf` in and does not find. The metrics differ too — a TrueType
/// measures in `unitsPerEm`, a CFF in whatever its `FontMatrix` says, and the
/// two are only the same number when that matrix is the usual 1/1000.
pub(crate) enum FontProgram<'a> {
    /// An sfnt carrying `glyf`: `/FontFile2`.
    TrueType(tinker_pdf_font::Sfnt<'a>),
    /// An sfnt whose outlines are in `CFF `: `/FontFile3`, `/Subtype
    /// /OpenType`. Widths still come from `hmtx`, which such a face carries.
    OpenType(tinker_pdf_font::Sfnt<'a>, tinker_pdf_font::Cff<'a>),
    /// A bare CFF program, which is what `/FontFile3` carries on its own.
    Bare(tinker_pdf_font::Cff<'a>),
}

impl<'a> FontProgram<'a> {
    /// Reads whichever of the three it is, or `None` for bytes that are none.
    pub(crate) fn parse(program: &'a [u8]) -> Option<FontProgram<'a>> {
        if let Some(sfnt) = tinker_pdf_font::Sfnt::parse(program) {
            // 0x676C7966 `glyf`, 0x43464620 `CFF `.
            if sfnt.table(0x676C_7966).is_some() {
                return Some(FontProgram::TrueType(sfnt));
            }
            let cff = sfnt
                .table(0x4346_4620)
                .and_then(tinker_pdf_font::Cff::parse)?;
            return Some(FontProgram::OpenType(sfnt, cff));
        }
        tinker_pdf_font::Cff::parse(program).map(FontProgram::Bare)
    }

    /// The CID-keyed CFF whose charset stands between a composite font's CID
    /// and its glyph, when there is one (9.7.4.2).
    ///
    /// A CID-keyed program, bare or the `CFF ` table of an OpenType face,
    /// under the CIDFontType0 both are written as. Every other shape makes
    /// the CID the glyph index — `/CIDToGIDMap /Identity` over a TrueType,
    /// and a CFF that is not CID-keyed under 9.7.4.2's own rule — so there
    /// is nothing to translate.
    fn cid_keyed(&self) -> Option<&tinker_pdf_font::Cff<'a>> {
        match self {
            FontProgram::OpenType(_, cff) | FontProgram::Bare(cff) if cff.is_cid() => Some(cff),
            _ => None,
        }
    }

    /// The code a composite font over this program writes for each glyph.
    ///
    /// `None` when a CID-keyed charset is not **one-to-one**: two glyphs
    /// claiming one CID, a glyph after `.notdef` claiming CID 0, or a charset
    /// that stops short of the glyph count. 9.7.4.2 reads a CID through the
    /// charset, so a glyph whose CID another glyph also claims is one no code
    /// can reach — writing its CID would draw the other glyph — and the font
    /// is refused whole rather than drawing some of its glyphs as their
    /// neighbours.
    pub(crate) fn codes(&self) -> Option<Codes> {
        let Some(cff) = self.cid_keyed() else {
            return Some(Codes::default());
        };
        let mut cids = Vec::with_capacity(cff.glyph_count());
        for glyph in 0..cff.glyph_count() {
            let glyph = u16::try_from(glyph).ok()?;
            let cid = cff.cid_for_gid(glyph)?;
            if cff.gid_for_cid(u32::from(cid)) != Some(glyph) {
                return None;
            }
            cids.push(cid);
        }
        Some(Codes {
            cids: Some(cids.into()),
        })
    }

    /// The glyph a code selects: [`FontProgram::codes`] read backwards, and
    /// `.notdef` for a CID the charset does not carry.
    pub(crate) fn glyph_for_code(&self, code: u16) -> u16 {
        match self.cid_keyed() {
            Some(cff) => cff.gid_for_cid(u32::from(code)).unwrap_or(0),
            None => code,
        }
    }

    /// How many glyphs the program carries: `maxp`'s count for TrueType
    /// outlines, the CharStrings INDEX's for CFF ones.
    fn glyph_count(&self) -> usize {
        match self {
            FontProgram::TrueType(sfnt) => sfnt.glyph_count().map_or(0, usize::from),
            FontProgram::OpenType(_, cff) | FontProgram::Bare(cff) => cff.glyph_count(),
        }
    }

    /// One glyph's advance, in the thousandths of a text space unit `/Widths`
    /// and `/W` are stated in.
    pub(crate) fn width(&self, glyph: u16) -> Option<f64> {
        match self {
            FontProgram::TrueType(sfnt) | FontProgram::OpenType(sfnt, _) => {
                let units = f64::from(sfnt.units_per_em.max(1));
                sfnt.advance(glyph)
                    .map(|advance| f64::from(advance) * 1000.0 / units)
            }
            FontProgram::Bare(cff) => {
                // A CFF states its own scale, and it need not be 1/1000: a
                // face drawn at 2048 units to the em carries a matrix that
                // says so, and reading the advance without it makes every
                // width twice what it should be.
                let scale = cff.font_matrix_for(glyph)[0];
                cff.advance(glyph)
                    .map(|advance| advance * scale * 1000.0)
                    .filter(|width| width.is_finite())
            }
        }
    }

    /// The glyph a character selects, through whatever the program offers.
    pub(crate) fn glyph_for_char(&self, c: char) -> Option<u16> {
        match self {
            FontProgram::TrueType(sfnt) | FontProgram::OpenType(sfnt, _) => sfnt.glyph_for_char(c),
            // A bare CFF has no `cmap`; the charset names its glyphs, and its
            // own encoding is the fallback (9.6.6).
            FontProgram::Bare(cff) => tinker_pdf_font::glyph_name_for_char(c)
                .and_then(|name| cff.gid_for_name(&name))
                .or_else(|| {
                    u8::try_from(u32::from(c))
                        .ok()
                        .and_then(|code| cff.gid_for_code(code))
                }),
        }
    }

    /// The descriptor key that carries the program, and the `/Subtype` its
    /// stream needs (9.9 Table 126). `/FontFile2` takes `/Length1` instead.
    pub(crate) fn file_entry(&self, cid: bool) -> (&'static [u8], Option<&'static [u8]>) {
        match self {
            FontProgram::TrueType(_) => (b"FontFile2", None),
            FontProgram::OpenType(_, _) => (b"FontFile3", Some(b"OpenType")),
            FontProgram::Bare(_) if cid => (b"FontFile3", Some(b"CIDFontType0C")),
            FontProgram::Bare(_) => (b"FontFile3", Some(b"Type1C")),
        }
    }

    /// The `/Subtype` of a **simple** font dictionary built on this program,
    /// by its outlines (9.9 Table 126): an OpenType program goes under a
    /// TrueType font only where it has a `glyf` table, and one whose `CFF `
    /// table has no CIDs in it goes under a Type 1 font, as a bare CFF does.
    /// The table gives a CID-keyed one no simple font; it is found through the
    /// wrapper's `cmap` or not at all, as a TrueType font's glyphs are.
    fn simple_subtype(&self) -> &'static [u8] {
        match self {
            FontProgram::TrueType(_) => b"TrueType",
            FontProgram::OpenType(_, cff) if cff.is_cid() => b"TrueType",
            FontProgram::OpenType(..) | FontProgram::Bare(_) => b"Type1",
        }
    }

    /// The name a Type 1 font's reader finds `glyph` by (9.6.5.2): the one
    /// the charset gives it. `None` over TrueType outlines, for `.notdef`,
    /// and for a glyph whose name another glyph has before it.
    fn charset_name(&self, glyph: u16) -> Option<&'a str> {
        let (FontProgram::OpenType(_, cff) | FontProgram::Bare(cff)) = self else {
            return None;
        };
        cff.glyph_name(glyph)
            .filter(|name| *name != ".notdef" && cff.gid_for_name(name) == Some(glyph))
    }

    /// The name `/Differences` has to give `code` for a Type 1 font's reader
    /// to draw `glyph` by it: `None` where `WinAnsiEncoding`'s own name for
    /// the code finds the glyph, and where no name does.
    fn name_beside(&self, code: u8, glyph: u16) -> Option<&'a str> {
        let encoded =
            tinker_pdf_font::base_glyph_name(tinker_pdf_font::BaseEncoding::WinAnsi, code);
        self.charset_name(glyph)
            .filter(|name| Some(*name) != encoded)
    }

    /// The `/Subtype` of a **descendant** CIDFont built on this program
    /// (9.7.4.1). `/CIDToGIDMap` belongs only to the first of the two.
    ///
    /// Decided by the **outlines**, not the wrapper. 9.7.4.1 makes a
    /// CIDFontType2 the one "based on TrueType font technology" and a
    /// CIDFontType0 the one "based on the Compact Font Format", and 9.9
    /// Table 126's note on `/FontFile3 /Subtype /OpenType` says the same thing
    /// from the other side: such a program may sit under a CIDFontType2 only
    /// "if the embedded font program contains a `glyf` table", and under a
    /// CIDFontType0 when it contains a `CFF ` table. Until October 2026 an
    /// `OpenType/CFF` face went out as a CIDFontType2 with `/CIDToGIDMap
    /// /Identity` — the pairing Table 126 rules out, and one whose `glyf`
    /// a reader goes looking for and does not find.
    pub(crate) fn descendant_subtype(&self) -> &'static [u8] {
        match self {
            FontProgram::TrueType(_) => b"CIDFontType2",
            FontProgram::OpenType(_, _) | FontProgram::Bare(_) => b"CIDFontType0",
        }
    }
}

/// 9.8.2 Table 121's flags.
const FIXED_PITCH: i64 = 1;
const SERIF: i64 = 1 << 1;
const SYMBOLIC: i64 = 1 << 2;
const SCRIPT: i64 = 1 << 3;
const NONSYMBOLIC: i64 = 1 << 5;
const ITALIC: i64 = 1 << 6;

/// The figures a font descriptor states beside its program (9.8.1 Table 120),
/// each length in thousandths of an em.
struct Figures {
    flags: i64,
    bbox: [i64; 4],
    italic_angle: Object,
    ascent: i64,
    descent: i64,
    cap_height: i64,
    stem_v: i64,
}

impl Figures {
    /// The figures stated for a font a caller registered under a name of its
    /// own, whichever program it is: a text face's ordinary proportions.
    /// `flags` is how the font dictionary reads a code.
    fn assumed(flags: i64) -> Figures {
        Figures {
            flags,
            bbox: [-500, -300, 1500, 1000],
            italic_angle: Object::Int(0),
            ascent: 750,
            descent: -250,
            cap_height: 700,
            stem_v: 80,
        }
    }

    /// `program`'s own, as [`tinker_pdf_font::face_facts`] reads them, with
    /// `flags` for how the font dictionary reads a code. A figure the program
    /// does not state is its box's, and an unknown stem 0, which is how
    /// Table 120 says one.
    fn of(program: &[u8], mut flags: i64) -> Figures {
        let facts = tinker_pdf_font::face_facts(program).unwrap_or_default();
        let whole = |value: f64| {
            if value.is_finite() {
                value.round() as i64
            } else {
                0
            }
        };
        if facts.fixed_pitch == Some(true) {
            flags |= FIXED_PITCH;
        }
        // `OS/2`'s `sFamilyClass`: 1 to 5 and 7 are the serif classes, 10 the
        // scripts.
        match facts.family_class.map(|class| class >> 8) {
            Some(1..=5 | 7) => flags |= SERIF,
            Some(10) => flags |= SCRIPT,
            _ => {}
        }
        let angle = facts
            .italic_angle
            .filter(|angle| angle.is_finite())
            .unwrap_or(0.0);
        if facts.italic == Some(true) || angle != 0.0 {
            flags |= ITALIC;
        }
        let bbox = facts.bbox.unwrap_or([0.0; 4]);
        let ascent = facts.ascent.unwrap_or(bbox[3]);
        let descent = facts.descent.unwrap_or(bbox[1]);
        let hundredths = (angle * 100.0).round() / 100.0;
        Figures {
            flags,
            bbox: bbox.map(whole),
            italic_angle: if hundredths.fract() == 0.0 {
                Object::Int(whole(hundredths))
            } else {
                Object::Real(hundredths)
            },
            ascent: whole(ascent),
            descent: whole(descent),
            cap_height: whole(facts.cap_height.unwrap_or(ascent)),
            stem_v: whole(facts.stem_v.unwrap_or(0.0)),
        }
    }
}

/// The width a composite font's `/W` states for `code`, in thousandths of an
/// em: the glyph's the code selects in its program, rounded as the array is —
/// `.notdef`'s for a glyph a CID-keyed program does not carry — and `/DW`,
/// which this writer states as one em, where the program gives none (9.7.4.3).
/// `text` as [`width_array`] takes it.
fn stated_width(program: Option<&FontProgram<'_>>, code: u16, text: bool) -> f64 {
    program
        .and_then(|program| program.width(program.glyph_for_code(code)))
        .map_or(1000.0, |width| written_width(width, text))
}

/// A glyph's advance as a composite font's `/W` states it: to a whole
/// thousandth of an em, or as [`text_width`] rounds it in a font text is set
/// in.
fn written_width(width: f64, text: bool) -> f64 {
    if text {
        text_width(width)
    } else {
        width.round()
    }
}

/// How a composite font's two-byte code is reached from the glyph a caller
/// names (9.7.4.2).
///
/// Under `/Identity-H` the code **is** the CID, and what the CID then selects
/// is the descendant's business. A CIDFontType2's `/CIDToGIDMap /Identity`,
/// and a CIDFontType0 over a CFF that is not CID-keyed, both make it the
/// glyph index, so the code is the glyph and this is the identity. A
/// CID-keyed CFF selects through its charset instead, and there the code a
/// glyph needs is the CID the charset gives it — a different number, which is
/// what `cids` holds.
///
/// Computed once, when the font is registered, and copied into every page
/// ([`Composite`]): [`PageBuilder::glyphs`] has no handle on the program and
/// needs none.
#[derive(Clone, Debug, Default)]
pub(crate) struct Codes {
    /// Glyph index to CID, for a CID-keyed CFF; `None` for the identity.
    cids: Option<Arc<[u16]>>,
}

impl Codes {
    /// The code that draws `glyph`.
    ///
    /// A glyph past the end of a CID-keyed font is one the font does not
    /// have, and its code is CID 0 — `.notdef`, which is what an index past a
    /// TrueType font's last glyph draws too — rather than its own number,
    /// which the charset may give to a glyph that exists.
    pub(crate) fn code(&self, glyph: u16) -> u16 {
        match &self.cids {
            Some(cids) => cids.get(usize::from(glyph)).copied().unwrap_or(0),
            None => glyph,
        }
    }

    /// The glyphs of one run, as the hex digits of the string that draws them.
    fn hex(&self, glyphs: impl Iterator<Item = u16>) -> String {
        glyphs
            .map(|glyph| format!("{:04X}", self.code(glyph)))
            .collect()
    }
}

/// A composite font as a page draws in it: which one its name stands for, and
/// the code each of its glyphs is drawn by.
#[derive(Clone, Debug)]
struct Composite {
    font: FontNumber,
    codes: Codes,
}

/// The names a document or a page has for its fonts: every one of them among
/// its resources, and those of composite fonts.
type FontNames<'a> = (&'a mut ResourceSet, &'a mut BTreeMap<Vec<u8>, Composite>);

/// Has `resource` stand for `font` in `names`, whatever font it stood for: for
/// a composite font, with the code each of its glyphs is drawn by.
fn name_font(names: FontNames<'_>, resource: &[u8], font: ObjRef, composite: Option<Codes>) {
    let (resources, composites) = names;
    let resource = resource.to_vec();
    match composite {
        Some(codes) => {
            let font = font.num;
            composites.insert(resource.clone(), Composite { font, codes });
        }
        None => {
            composites.remove(&resource);
        }
    }
    resources.fonts.push((resource, font));
}

/// Why a font program was embedded whole rather than cut down.
///
/// Not an error: the whole face is larger and correct, which is the right way
/// round (ruling 2). It is a *leniency*, and ruling 10 says a leniency names
/// what it touched — without this the only trace of it is the missing
/// `ABCDEF+` tag on `/BaseFont`, which nothing checks and nobody notices.
///
/// What to make of a font that went into a file whole:
///
/// ```
/// use tinker_pdf_cos::{DocumentBuilder, SubsetRefusal};
///
/// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
/// # let program = std::fs::read(path)?;
/// let mut builder = DocumentBuilder::new();
/// builder.add_embedded_font(b"F", b"TwoColours", &program);
/// builder.add_page(200.0, 100.0, |page| page.text(b"F", 12.0, 20.0, 40.0, "?"));
/// let (_, whole) = builder.finish_reporting();
/// let is_a_mistake = |reason: SubsetRefusal| match reason {
///     SubsetRefusal::NoGlyphResolved => true, // The text is in none of its characters.
///     SubsetRefusal::ProgramNotRebuildable | SubsetRefusal::SubsetNotSmaller => false,
/// };
/// assert!(is_a_mistake(whole[0].reason));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SubsetRefusal {
    /// The pages drew text with this font and the program claims none of the
    /// characters: a missing or unreadable `cmap`, most likely, or a symbolic
    /// font addressed some other way. Subsetting on that evidence would keep
    /// `.notdef` alone and every letter would come out blank.
    ///
    /// Remedy: use a font whose `cmap` has the characters that are drawn, or
    /// say the glyphs by their numbers with `PageBuilder::glyphs`.
    NoGlyphResolved,
    /// The program is not one this engine can rebuild. A TrueType missing
    /// `glyf` or `loca`; a CFF whose charstrings this cannot renumber without
    /// guessing (see `tinker_pdf_font::cff_subset` for that list); or bytes
    /// that are neither.
    ///
    /// Remedy: none is needed: the document is right, and larger. A whole copy
    /// of the font may be cut down.
    ProgramNotRebuildable,
    /// The subset came out no smaller than the face. A program a producer had
    /// already cut down to thirty glyphs has almost nothing left to remove,
    /// and what a rebuild costs — a `.notdef`-shaped charstring in every
    /// dropped slot, an offset for it, and DICT operands written at a fixed
    /// width so the offsets in them cannot move — can exceed what it saves.
    /// The whole face is then both smaller *and* the one the producer tested,
    /// so it is the one that goes in.
    ///
    /// Remedy: none is needed: the font was cut down already.
    SubsetNotSmaller,
}

impl core::fmt::Display for SubsetRefusal {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            SubsetRefusal::NoGlyphResolved => "the font claims none of the text drawn with it",
            SubsetRefusal::ProgramNotRebuildable => "the font program cannot be rebuilt",
            SubsetRefusal::SubsetNotSmaller => "the subset is no smaller than the face",
        })
    }
}

/// A font whose whole program was embedded, and which resource it is
/// (ruling 10).
///
/// Reported by [`DocumentBuilder::finish_reporting`]. Nothing is reported when
/// [`DocumentBuilder::set_subset_fonts`] turned subsetting off: that is the
/// caller's stated intent rather than a capability this engine lacked.
///
/// A note for whoever wonders why the file is so large:
///
/// ```
/// use tinker_pdf_cos::{DocumentBuilder, EmbeddedWhole};
///
/// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
/// # let program = std::fs::read(path)?;
/// let mut builder = DocumentBuilder::new();
/// builder.add_embedded_font(b"F", b"TwoColours", &program);
/// builder.add_page(200.0, 100.0, |page| page.text(b"F", 12.0, 20.0, 40.0, "?"));
/// let (_file, whole) = builder.finish_reporting();
/// let note = |font: &EmbeddedWhole| {
///     let name = String::from_utf8_lossy(&font.base_font);
///     format!("{name}: all {} bytes ({:?})", font.bytes, font.reason)
/// };
/// let notes: Vec<String> = whole.iter().map(note).collect();
/// assert_eq!(notes, ["TwoColours: all 760 bytes (NoGlyphResolved)"]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct EmbeddedWhole {
    /// The resource name the font was registered under.
    pub resource: Vec<u8>,
    /// The `/BaseFont` name it was written with — without the 9.6.4 subset
    /// tag, because there is no subset.
    pub base_font: Vec<u8>,
    /// How many bytes the stream carries, which is the size the subset would
    /// have been measured against.
    pub bytes: usize,
    /// Why.
    pub reason: SubsetRefusal,
}

impl core::fmt::Display for EmbeddedWhole {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(
            f,
            "/{} embedded whole ({} bytes): {}",
            String::from_utf8_lossy(&self.resource),
            self.bytes,
            self.reason
        )
    }
}

/// Cuts a program down to `glyphs`, and keeps the result only if it is
/// smaller than the face it came from.
///
/// The size comparison is the writer's decision and not the subsetter's:
/// `tinker_pdf_font::subset` answers "what does this face look like with those
/// glyphs kept", which is a question about fonts, and whether the answer is
/// worth writing into a file is a question about documents. Two hundred and
/// twelve of the fetched corpora's four hundred and forty-one CFF faces are
/// already subsets a producer cut, and rebuilding one of those costs more
/// bytes than it saves.
pub(crate) fn subset_smaller_than(
    program: &[u8],
    glyphs: &BTreeSet<u16>,
) -> Result<Vec<u8>, SubsetRefusal> {
    let reduced =
        tinker_pdf_font::subset(program, glyphs).ok_or(SubsetRefusal::ProgramNotRebuildable)?;
    if reduced.len() >= program.len() {
        return Err(SubsetRefusal::SubsetNotSmaller);
    }
    Ok(reduced)
}

/// A `/ToUnicode` CMap for the glyphs a document drew (9.10.3).
///
/// `bfchar` throughout rather than `bfrange`, and deliberately: a range says
/// that consecutive codes map to consecutive characters, which is true of a
/// Latin subset and false of everything else — and a writer that emitted one
/// on the evidence of two adjacent glyphs would be asserting a relationship
/// the font never claimed.
///
/// The mapping this produces is many-to-one and one-to-many at once, which is
/// what makes it worth writing at all. Several glyphs may name the same
/// character — an alternate, a positional form, a small capital — and one
/// glyph may name several, which is what a ligature is. Neither is expressible
/// through a simple font's `/Encoding`.
///
/// `None` when nothing has any text, because 9.10.3's grammar has no
/// zero-entry section and a CMap that maps nothing is worse than no CMap: a
/// reader that finds one stops looking for another answer.
pub(crate) fn to_unicode_cmap(mapping: &BTreeMap<u16, String>) -> Option<Vec<u8>> {
    to_unicode_cmap_in(mapping, 2)
}

/// [`to_unicode_cmap`] over codes of `bytes` bytes: two for a composite font
/// under `/Identity-H`, one for a simple font's string, whose codespace
/// `<00> <FF>` says so to a reader that only has this stream.
fn to_unicode_cmap_in(mapping: &BTreeMap<u16, String>, bytes: u8) -> Option<Vec<u8>> {
    let every = if bytes == 1 {
        ONE_BYTE_CODES
    } else {
        TWO_BYTE_CODES
    };
    let entries = mapping
        .iter()
        .map(|(id, text)| (u32::from(*id), bytes, text.as_str()));
    to_unicode_cmap_over(&[every], entries)
}

/// [`to_unicode_cmap`] over the codes of any encoding, whose codespace ranges
/// `codespaces` are: `entries` a code, the bytes it has and its text each.
pub(crate) fn to_unicode_cmap_over<'t>(
    codespaces: &[CodespaceRange],
    entries: impl Iterator<Item = (u32, u8, &'t str)>,
) -> Option<Vec<u8>> {
    let entries: Vec<(u32, u8, &str)> = entries.filter(|(_, _, text)| !text.is_empty()).collect();
    if entries.is_empty() {
        return None;
    }
    let mut sections = Vec::new();
    for chunk in entries.chunks(ENTRIES_PER_SECTION) {
        sections.extend_from_slice(format!("{} beginbfchar\n", chunk.len()).as_bytes());
        for &(code, bytes, text) in chunk {
            let digits = 2 * usize::from(bytes);
            sections.extend_from_slice(format!("<{code:0digits$X}> <").as_bytes());
            for unit in text.encode_utf16() {
                sections.extend_from_slice(format!("{unit:04X}").as_bytes());
            }
            sections.extend_from_slice(b">\n");
        }
        sections.extend_from_slice(b"endbfchar\n");
    }
    Some(to_unicode_stream(codespaces, &sections))
}

/// The codespace of a simple font's codes, and of `/Identity-H`'s.
const ONE_BYTE_CODES: CodespaceRange = CodespaceRange {
    bytes: 1,
    low: 0,
    high: 0xFF,
};
const TWO_BYTE_CODES: CodespaceRange = CodespaceRange {
    bytes: 2,
    low: 0,
    high: 0xFFFF,
};

/// A `/ToUnicode` stream over the codes of `codespaces`, whose mappings are
/// `sections`.
fn to_unicode_stream(codespaces: &[CodespaceRange], sections: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n");
    out.extend_from_slice(
        b"/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n",
    );
    out.extend_from_slice(b"/CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n");
    // The codespaces are the codes' own — the whole of `/Identity-H`'s two
    // bytes for a composite font this writer makes — which is what says how
    // wide a code is to a reader that only has this stream.
    for chunk in codespaces.chunks(ENTRIES_PER_SECTION) {
        out.extend_from_slice(format!("{} begincodespacerange\n", chunk.len()).as_bytes());
        for &CodespaceRange { bytes, low, high } in chunk {
            let digits = 2 * usize::from(bytes);
            out.extend_from_slice(format!("<{low:0digits$X}> <{high:0digits$X}>\n").as_bytes());
        }
        out.extend_from_slice(b"endcodespacerange\n");
    }
    out.extend_from_slice(sections);
    out.extend_from_slice(b"endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
    out
}

/// Writes `codes` as the inside of a literal string (7.3.4.2): the three
/// bytes that must be escaped, and the two a viewer would read as an
/// end-of-line inside a literal and fold away.
fn literal_codes(out: &mut Vec<u8>, codes: &[u8]) {
    for byte in codes {
        match byte {
            b'(' | b')' | b'\\' => {
                out.push(b'\\');
                out.push(*byte);
            }
            b'\r' => out.extend_from_slice(b"\\r"),
            b'\n' => out.extend_from_slice(b"\\n"),
            _ => out.push(*byte),
        }
    }
}

/// One number, as 7.3.3 spells it, rounded to a ten-thousandth.
///
/// A PDF real has no exponent form, which `f64`'s own `Display` already
/// respects; what it does not do is stop, so `0.1 + 0.2` arrives as
/// `0.30000000000000004` and the length of a content stream comes to depend on
/// a floating-point accident. One ten-thousandth of a text space unit is two
/// orders below what any rasteriser resolves.
pub(crate) fn number(value: f64) -> String {
    format!("{}", written_number(value))
}

/// The number a reader reads back where this crate writes `value` as an
/// operand of a run's text object — [`DocumentBuilder::glyph_run`]'s `Tm`,
/// `TJ` adjustments and `Ts` among them: `value` rounded to a ten-thousandth,
/// which `f64`'s `Display` writes so that it parses back exactly, and `0`
/// for `-0`. What a caller that reads a run back as a reader of the page
/// will places each glyph from.
#[must_use]
pub fn written_number(value: f64) -> f64 {
    let rounded = (value * 1.0e4).round() / 1.0e4;
    // `-0` is a PDF number and a pointless one, and it is a second spelling of
    // a stream that is otherwise the same bytes.
    if rounded == 0.0 {
        0.0
    } else {
        rounded
    }
}

/// Each of `glyphs`' code and how far it moves the pen, as `shown` answers for
/// it: `None` where it answers for one of them nothing.
fn shown_by(
    glyphs: &[PlacedGlyph<'_>],
    shown: impl Fn(&Glyph<'_>) -> Option<(Code, f64)>,
) -> Option<Vec<(Code, f64)>> {
    glyphs.iter().map(|placed| shown(&placed.glyph)).collect()
}

/// Begins a text object that shows a font at a size under a text matrix:
/// `BT`, `Tf` and `Tm` (9.4.2).
fn begin_text(out: &mut Vec<u8>, font: &[u8], size: f64, matrix: [f64; 6]) {
    out.extend_from_slice(b"BT ");
    crate::write::write_name(out, font);
    out.extend_from_slice(format!(" {} Tf ", number(size)).as_bytes());
    for value in matrix {
        out.extend_from_slice(number(value).as_bytes());
        out.push(b' ');
    }
    out.extend_from_slice(b"Tm\n");
}

/// Closes an open `TJ` array, if one is open.
pub(crate) fn close_array(out: &mut Vec<u8>, open: &mut bool) {
    if *open {
        out.extend_from_slice(b"] TJ\n");
        *open = false;
    }
}

/// Whether `stated` are spans [`DocumentBuilder::glyph_run_stated`] can draw
/// in a run of `count` glyphs: each holding a glyph, none reaching past the
/// run, each beginning where the one before it ended or after.
fn stated_in_order(stated: &[StatedGlyphs<'_>], count: usize) -> bool {
    let mut ended = 0usize;
    stated.iter().all(|span| {
        let fits = span.glyphs.start >= ended
            && span.glyphs.start < span.glyphs.end
            && span.glyphs.end <= count;
        ended = span.glyphs.end;
        fits
    })
}

/// Writes `/Span <</ActualText …>> BDC` before glyph `place` of a run, where
/// the next of `spans` begins there: the `TJ` array open is closed first, as
/// marked content cannot go inside one, and the pen goes on from where it
/// left off.
fn begin_stated_glyphs(
    out: &mut Vec<u8>,
    open: &mut bool,
    spans: &mut core::iter::Peekable<core::slice::Iter<'_, StatedGlyphs<'_>>>,
    place: usize,
    version: (u8, u8),
) {
    if let Some(span) = spans.peek().filter(|span| span.glyphs.start == place) {
        close_array(out, open);
        open_stated(out, span.text, version);
    }
}

/// Opens the marked-content sequence that states `text` as what is drawn in
/// it, `/Span <</ActualText …>> BDC` (14.9.4), as a text string of `version`.
fn open_stated(out: &mut Vec<u8>, text: &str, version: (u8, u8)) {
    out.extend_from_slice(b"/Span <</ActualText ");
    crate::write::write_string(out, &encode_text_string(text, version));
    out.extend_from_slice(b">> BDC\n");
}

/// Writes the `EMC` that ends the next of `spans` after glyph `place` of a
/// run, where it ends there, the `TJ` array open closed first.
fn end_stated_glyphs(
    out: &mut Vec<u8>,
    open: &mut bool,
    spans: &mut core::iter::Peekable<core::slice::Iter<'_, StatedGlyphs<'_>>>,
    place: usize,
) {
    if spans
        .peek()
        .is_some_and(|span| span.glyphs.end == place + 1)
    {
        close_array(out, open);
        out.extend_from_slice(b"EMC\n");
        spans.next();
    }
}

/// A sequence of marked content that a page is drawn in, from its `BDC` to its
/// `EMC`: a layer's, or one of associated files.
struct MarkedScope {
    kind: ScopeKind,
    /// What [`PageBuilder::open_tag`] and [`PageBuilder::close_tag`] reached
    /// before it, and reach again after it.
    floor: (usize, usize),
    /// What it wrote, or `None` for one that was refused.
    written: Option<WrittenScope>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ScopeKind {
    /// [`PageBuilder::begin_optional`]'s.
    Layer,
    /// [`PageBuilder::begin_associated_files`]'s.
    Files,
}

struct WrittenScope {
    /// Whether it split an open element's sequence, which goes on after it.
    tagged: bool,
    /// Where its `BDC` is in the content.
    start: usize,
    /// Where what is drawn in it is.
    opened: usize,
    /// How many spans [`PageBuilder::begin_stated`] had begun before it.
    stated: usize,
    /// How many lists of associated files there were before its own.
    files: usize,
}

/// The version of PDF that a page's `/UserUnit` came with (ISO 32000-1 Table 30).
const USER_UNIT_SINCE: (u8, u8) = (1, 6);

/// A page being assembled.
///
/// A ticket: a band of colour with its title in white, a line of small print and all of it a
/// link.
///
/// ```
/// # use tinker_pdf_cos::{links, pages, CosDocument};
/// use tinker_pdf_cos::{DocumentBuilder, Target};
///
/// let mut builder = DocumentBuilder::new();
/// builder.add_base_font(b"Bold", b"Helvetica-Bold");
/// builder.add_page(200.0, 100.0, |page| {
///     page.set_fill_rgb(0.1, 0.3, 0.6);
///     page.raw(b"0 55 200 45 re f");
///     page.set_fill_rgb(1.0, 1.0, 1.0);
///     page.text(b"Bold", 18.0, 20.0, 72.0, "Harbour ferry");
///     page.fill_rect(20.0, 40.0, 160.0, 0.5, 0.4);
///     page.set_fill_rgb(0.0, 0.0, 0.0);
///     page.text(b"Bold", 7.0, 20.0, 25.0, "Valid on the day of issue");
///     let ferry = Target::Uri("https://example.org/ferry".to_string());
///     assert!(page.link(0.0, 0.0, 200.0, 100.0, &ferry));
/// });
/// let ticket = CosDocument::open(builder.finish())?;
/// assert_eq!(links(&ticket, pages::references(&ticket)[0]).len(), 1);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub struct PageBuilder {
    width: f64,
    height: f64,
    content: Vec<u8>,
    /// Everything this page may name, copied from the document when the page
    /// was added.
    resources: ResourceSet,
    /// Which font resources are composite, so [`PageBuilder::glyphs`] can tell
    /// a font whose codes are two bytes from one whose codes are one — and
    /// which code each glyph of one is drawn by.
    composite: BTreeMap<Vec<u8>, Composite>,
    /// Characters drawn with each font resource, for subsetting: a name of the
    /// page's, which stands for one font on it.
    used: BTreeMap<Vec<u8>, BTreeSet<char>>,
    /// Glyphs drawn with each composite font, and the text each stands for.
    /// `/W` comes from the first and `/ToUnicode` from the second, and they
    /// are two independent statements about one glyph.
    drawn: BTreeMap<FontNumber, BTreeMap<u16, String>>,
    /// Where in `content` the operators [`PageBuilder::raw`] appended lie, in
    /// order: what they show is read from there as the page is pushed, since
    /// nothing else records it.
    raw_spans: Vec<std::ops::Range<usize>>,
    /// `/MediaBox`, where it is not `[0 0 width height]`. See
    /// [`PageBuilder::set_media_box`].
    media_box: Option<[f64; 4]>,
    /// `/Rotate`, from 0 to 270. See [`PageBuilder::set_rotation`].
    rotation: i64,
    /// `/UserUnit`, 1 where the page states none. See
    /// [`PageBuilder::set_user_unit`].
    user_unit: f64,
    /// `/CropBox`, when the caller stated one. See [`PageBuilder::set_crop_box`].
    crop_box: Option<[f64; 4]>,
    /// `/BleedBox`, likewise.
    bleed_box: Option<[f64; 4]>,
    /// `/TrimBox`, likewise.
    trim_box: Option<[f64; 4]>,
    /// The page's link annotations, in the order they were added — which is
    /// the order they reach `/Annots`, and the order the reader reports them
    /// in. Written at `finish`, because a destination naming a page index
    /// cannot be resolved until every page exists.
    links: Vec<LinkAnnotation>,
    /// The next marked-content id this page will hand out (14.7.4.2).
    ///
    /// Per page, because that is the scope the specification gives them: an
    /// `/MCID` identifies a sequence *within one content stream*, and a
    /// document-wide counter would make `/ParentTree` lookups depend on how
    /// many pages came before.
    next_mcid: u32,
    /// Structure elements closed on this page, in the order they closed.
    tag_roots: Vec<TaggedNode>,
    /// Structure elements still open, outermost first.
    tag_stack: Vec<TaggedNode>,
    /// Where the most recent `BDC` starts in [`Self::content`], and the
    /// length immediately after it. Together they say whether the open
    /// sequence has had anything drawn into it. See [`Self::close_marked`].
    opened: Option<usize>,
    opened_end: usize,
    /// How many [`PageBuilder::open_tag`] calls past [`MAX_TAG_DEPTH`] are
    /// still unclosed. They opened nothing, so their [`PageBuilder::close_tag`]
    /// must close nothing either.
    refused_opens: usize,
    /// How many elements on [`Self::tag_stack`], and how many refused opens,
    /// were open when the innermost `tagged_with` or `optional` closure still
    /// running began. [`PageBuilder::close_tag`] does not reach below either:
    /// an element opened outside a closure is not the closure's to close.
    floor: (usize, usize),
    /// The device colour space an [`ArchivalProfile`]'s destination profile
    /// admits, when the document is being written under one.
    ///
    /// Copied from the builder at [`DocumentBuilder::begin_page`] rather than
    /// looked up, because a page is drawn without a handle on the document it
    /// will join — which is also why the refusals it makes are merged back at
    /// [`DocumentBuilder::push_page`] rather than pushed straight onto the
    /// builder's list.
    archival_space: Option<DeviceSpace>,
    /// Refusals made while drawing, merged into the document's at push.
    refusals: Vec<ArchivalRefusal>,
    /// How many [`PageBuilder::optional`] and
    /// [`PageBuilder::with_associated_files`] scopes are open.
    optional_depth: usize,
    /// Each layer and each sequence of associated files that is begun and not
    /// yet ended, outermost first, a refused one among them.
    scopes: Vec<MarkedScope>,
    /// How many of them a running closure did not begin, which it cannot end.
    scope_floor: usize,
    /// The builder this page was begun on, whose [`LayerId`]s alone it
    /// takes.
    builder: BuilderSerial,
    /// The scope of the keys and orders that are given to this page.
    numbers: Numbers,
    /// Whether [`PageBuilder::output_intent`] may write: the document
    /// declares 2.0 or later and no archival profile writes its own intent.
    /// Copied at [`DocumentBuilder::begin_page`], as `archival_space` is.
    page_intents: bool,
    /// The page's own `/OutputIntents`, in the order given.
    output_intents: Vec<NewOutputIntent>,
    /// Whether the document may carry associated files; see
    /// [`DocumentBuilder::associate_file`]. Copied at
    /// [`DocumentBuilder::begin_page`].
    associated_allowed: bool,
    /// The page's `/AF`, in the order given.
    associated: Vec<NewAssociatedFile>,
    /// Each [`PageBuilder::with_associated_files`] sequence that drew
    /// something: its property list's resource name and the files its
    /// `/MCAF` names, written into the page's `/Properties` at `finish`.
    marked_files: Vec<(Vec<u8>, Vec<NewAssociatedFile>)>,
    /// The number the next such sequence's resource name takes: `AF0`,
    /// `AF1`, ... Taken when the sequence opens, so a sequence its closure
    /// opens inside it is named after it and never with it.
    next_marked_file: usize,
    /// Each [`PageBuilder::begin_stated`] span not yet ended, outermost
    /// first: whether it was written, or refused and ends writing nothing.
    stated: Vec<bool>,
    /// The version the document declares, which a text string this page
    /// writes into its content is encoded for (7.9.2.2). Copied at
    /// [`DocumentBuilder::begin_page`], as `page_intents` is.
    version: (u8, u8),
}

/// One structure element under construction, and what it claims.
///
/// Built by [`PageBuilder::tagged`] rather than described by the caller, which
/// is what makes the tree correct by construction: there is no way to name a
/// marked-content id that was never written, and no way to write one no
/// element claims.
#[derive(Clone)]
struct TaggedNode {
    /// The structure type, which is also the content stream's tag.
    tag: Vec<u8>,
    /// What the caller calls this element, if it named it.
    ///
    /// **The whole of what makes an element able to cross a page.** Two
    /// `tagged_keyed` calls on two pages with the same key are two halves of
    /// **one** element -- a paragraph broken across a page break, or a float
    /// whose box was drawn a page away from where it reads -- and are merged
    /// at `finish`. `None` is an anonymous element, which never merges with
    /// anything and is what [`PageBuilder::tagged`] produces.
    key: Option<NodeKey>,
    /// Where this element reads, which is **not** its key.
    ///
    /// The two are separate because they answer different questions and cannot
    /// be the same number: the key has to be equal on every page the element
    /// appears on, or its halves do not merge, and the position has to ascend
    /// with the document, or the halves merge into the wrong place. An element
    /// met again on a later page keeps the **earliest** position it was given,
    /// because that is where it reads.
    order: Scoped,
    /// What the element says about itself beyond its type (14.9, and the
    /// attributes of 14.8.5). Boxed and optional because almost no element
    /// carries any of it, and a book is tagged run by run.
    props: Option<Box<ElementProps>>,
    /// Kept even when it claims nothing. See [`Tag::keep_empty`].
    keep: bool,
    /// Changed only through [`TaggedNode::push_kid`] and
    /// [`TaggedNode::remove_kid`], which keep `reach` in step.
    kids: Vec<TaggedKid>,
    /// `reach[i]` is the greatest order among `kids[..=i]`, so where the
    /// kids reach is the last entry rather than a walk over every kid. An
    /// element is appended to once per resumption and per link, and the walk
    /// made an element of n kids cost n squared: lane 8C's fixer measured an
    /// EPUB paragraph of 10 000 / 20 000 / 40 000 `<span>`s at 3.8 / 13.1 /
    /// 48.7 s to open, all of it there. A prefix rather than one running
    /// maximum because a kid can be taken back ([`PageBuilder::close_marked`]),
    /// and the greatest of the rest is then the entry before it.
    ///
    /// An element that goes on from the page before has one entry more ahead of
    /// those: where the kids reach that it has there.
    reach: Vec<Scoped>,
}

impl TaggedNode {
    /// Whether this element is written at all.
    ///
    /// An element that claims nothing **and says nothing** is dropped: it can
    /// only arise from a `tagged` whose closure drew nothing, and a structure
    /// element with no content, no children and no properties is a node the
    /// reader would report and nobody asked for. One that carries an `/Alt`, a
    /// `/Lang`, an identifier or table attributes is a statement in its own
    /// right — an empty `/Figure` described by its `/Alt`, an empty table cell
    /// that keeps a row's columns in step — and is kept, as is one the caller
    /// asked to keep.
    fn is_kept(&self) -> bool {
        !self.kids.is_empty()
            || self
                .props
                .as_ref()
                .is_some_and(|props| props.says_something())
            || self.keep
    }

    /// An element with no kids yet.
    fn new(
        tag: Vec<u8>,
        key: Option<NodeKey>,
        order: Scoped,
        props: Option<Box<ElementProps>>,
        keep: bool,
    ) -> TaggedNode {
        TaggedNode {
            tag,
            key,
            order,
            props,
            keep,
            kids: Vec::new(),
            reach: Vec::new(),
        }
    }

    /// The order a kid appended now takes: past every kid already here, so a
    /// stable sort leaves it after them, and the element's own where it has
    /// none — a sequence resumed in an element whose only one was taken back
    /// unwritten, as a span opening at its first glyph on a page takes it,
    /// reads where the element does, and not before everything.
    fn next_order(&self) -> Scoped {
        self.reach.last().copied().unwrap_or(self.order)
    }

    /// Where what is drawn in it now reads, which is where the sequence open
    /// in it does: past every kid it has, but where
    /// [`PageBuilder::continue_at`] said otherwise.
    fn here(&self) -> Scoped {
        let open = self.kids.iter().rev().find_map(|kid| match kid {
            TaggedKid::Content { order, .. } => Some(*order),
            TaggedKid::Element(_) | TaggedKid::Object { .. } => None,
        });
        open.unwrap_or_else(|| self.next_order())
    }

    /// Appends `kid`, and where the kids now reach.
    fn push_kid(&mut self, kid: TaggedKid) {
        let order = kid.order();
        let reach = self.reach.last().map_or(order, |&before| before.max(order));
        self.kids.push(kid);
        self.reach.push(reach);
    }

    /// Takes back the kid at `at`, working out again where the kids after it
    /// reach — which the removal from the vector already walks, so it costs
    /// no more than that did.
    fn remove_kid(&mut self, at: usize) {
        if at >= self.kids.len() {
            return;
        }
        let carried = self.reach.len().saturating_sub(self.kids.len());
        self.kids.remove(at);
        self.reach.truncate(carried + at);
        let mut reach = self.reach.last().copied();
        for kid in self.kids.get(at..).unwrap_or_default() {
            let order = kid.order();
            let here = reach.map_or(order, |before| before.max(order));
            self.reach.push(here);
            reach = Some(here);
        }
    }
}

#[cfg(test)]
thread_local! {
    /// [`look_at_kid`]'s count, on this thread.
    static KIDS_LOOKED: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
}

/// One kid or element of the structure tree looked at: a kid's order read
/// ([`TaggedKid::order`], and that of [`structure`]'s merged ones) or an element's
/// key compared (`NodeKey`'s equality).
///
/// **Counted in the accessors, not in the loops**, because a count only the
/// new code calls cannot see the old code come back: it first sat in the
/// loops that replaced the walks, and the walks put back as they were
/// written passed every guard. Finding where an element's kids reach reads
/// their orders, and finding the element that carries a key compares keys,
/// however either is written, so here a walk is counted whoever writes it.
/// Counted only under `cfg(test)`, where a test holds the total to a small
/// multiple of the kids, so that a walk over every kid or sibling at every
/// append **fails** rather than runs slowly. Everywhere else it is nothing.
#[inline]
fn look_at_kid() {
    #[cfg(test)]
    KIDS_LOOKED.with(|looked| looked.set(looked.get().saturating_add(1)));
}

/// A key that merges the halves of one element across pages.
///
/// Two spaces rather than one number, so that an element
/// [`PageBuilder::open_tag`] left open over a page break — which takes a key
/// of the builder's choosing — can never collide with one a caller of
/// [`PageBuilder::tagged_keyed`] chose for its own reasons.
#[derive(Clone, Copy, Debug, Eq, PartialOrd, Ord)]
enum NodeKey {
    /// The caller's.
    Caller(Scoped),
    /// The builder's, for an element carried over a page break.
    Carried(u64),
}

/// The derived order's equality, **counted** ([`look_at_kid`]): a search for
/// the element carrying a key, among its siblings or through the whole tree,
/// compares one key per element it looks at, and this is where a guard sees
/// it. The indexes `finish` keeps descend by [`Ord`] instead, which is not
/// counted: a lookup there is a logarithm, not a walk.
impl PartialEq for NodeKey {
    fn eq(&self, other: &NodeKey) -> bool {
        look_at_kid();
        self.cmp(other) == core::cmp::Ordering::Equal
    }
}

/// An element left open when its page was pushed, reopened on the next page
/// begun. See [`PageBuilder::open_tag`].
#[derive(Clone)]
struct CarriedTag {
    tag: Vec<u8>,
    key: NodeKey,
    order: Scoped,
    /// Where what it has on that page reaches: what it has on the next reads
    /// after it.
    reach: Scoped,
    props: Option<Box<ElementProps>>,
    keep: bool,
}

/// What a structure element holds: marked content on its own page, a nested
/// element, or a whole annotation.
///
/// Three variants and never one, for the reason the reader's `StructKid` keeps
/// them apart: a marked-content id is a span of this page's content stream, a
/// child element is a subtree, and an object reference is an annotation with
/// no glyphs in any content stream — a writer that flattened them would have
/// to guess which it meant on the way back.
#[derive(Clone)]
enum TaggedKid {
    /// A marked-content sequence on the page that opened it, and where it
    /// sits in the **document's** order.
    ///
    /// The order is the caller's, not the page's: once elements can merge
    /// across pages their kids arrive in page order, and page order is not
    /// reading order for the one case this exists to fix. A stable sort by it
    /// leaves everything the caller did not distinguish in the order it was
    /// drawn.
    Content {
        mcid: u32,
        order: Scoped,
    },
    Element(TaggedNode),
    /// A link annotation of this page, by its index in the page's links —
    /// written as an `/OBJR` (14.7.4.3), with the annotation's
    /// `/StructParent` naming this element back (14.7.4.4).
    Object {
        link: usize,
        order: Scoped,
    },
}

impl TaggedKid {
    /// Where this kid reads. Counted ([`look_at_kid`]): it is what a walk for
    /// where an element's kids reach reads at every kid.
    fn order(&self) -> Scoped {
        look_at_kid();
        match self {
            TaggedKid::Content { order, .. } | TaggedKid::Object { order, .. } => *order,
            TaggedKid::Element(child) => child.order,
        }
    }
}

/// How deep [`PageBuilder::tagged`] will nest before it stops opening
/// elements and simply draws.
///
/// The reader caps its own walk at [`crate::limits::MAX_NEST_DEPTH`], so a
/// writer that nested past it would produce a file this engine could not read
/// back — which is the one thing a writer must not do.
///
/// **One less than the reader's cap, because `finish` adds a level**: every
/// page's elements are written under one `/Document`, so a page nesting
/// `MAX_NEST_DEPTH` elements put its innermost at the depth whose kids the
/// reader refuses, and its text was orphaned with a `DepthCapped` warning. This
/// constant used to be the reader's cap itself; the depth-cap test written
/// with `open_tag` found it.
const MAX_TAG_DEPTH: usize = crate::limits::MAX_NEST_DEPTH as usize - 1;

/// The standard structure types of ISO 32000-1 (14.8.4).
///
/// **One list for the writer's role map and the PDF/A validator's level A
/// rule**, which is why it lives here rather than in either: a type the writer
/// refuses to remap and a type the validator accepts as standard are one
/// question, and two lists would be two answers the day one was edited. It
/// used to be the validator's alone.
///
/// `H1` to `H6` and no further. The open-ended `Hn`, and the types PDF 2.0
/// added (`Strong` among them, ISO 32000-2 Table 368), belong to 2.0's own
/// namespace (14.8.6), and in a document that names no namespace they are
/// custom types like any other.
pub const STANDARD_STRUCTURE_TYPES: &[&str] = &[
    // 14.8.4.2, grouping elements.
    "Document",
    "Part",
    "Art",
    "Sect",
    "Div",
    "BlockQuote",
    "Caption",
    "TOC",
    "TOCI",
    "Index",
    "NonStruct",
    "Private",
    // 14.8.4.3, block-level: paragraphlike.
    "P",
    "H",
    "H1",
    "H2",
    "H3",
    "H4",
    "H5",
    "H6",
    // 14.8.4.3, block-level: lists.
    "L",
    "LI",
    "Lbl",
    "LBody",
    // 14.8.4.3, block-level: tables.
    "Table",
    "TR",
    "TH",
    "TD",
    "THead",
    "TBody",
    "TFoot",
    // 14.8.4.4, inline-level.
    "Span",
    "Quote",
    "Note",
    "Reference",
    "BibEntry",
    "Code",
    "Link",
    "Annot",
    "Ruby",
    "RB",
    "RT",
    "RP",
    "Warichu",
    "WT",
    "WP",
    // 14.8.4.5, illustrations.
    "Figure",
    "Formula",
    "Form",
];

/// Whether `kind` is one of [`STANDARD_STRUCTURE_TYPES`].
#[must_use]
pub fn is_standard_structure_type(kind: &[u8]) -> bool {
    STANDARD_STRUCTURE_TYPES
        .iter()
        .any(|standard| standard.as_bytes() == kind)
}

/// ISO 32000-2's default standard structure namespace, the one ISO 32000-1's
/// standard types are in (14.8.6.1, as the PDF Association's approved errata
/// quote it): an element naming no `/NS` is read in it, after role mapping.
///
/// A type of the caller's own that a reader takes for a section, for one that knows what PDF
/// 1.7 has and no more:
///
/// ```
/// use tinker_pdf_cos::{DocumentBuilder, Tag, PDF_1_7_NAMESPACE};
///
/// let mut builder = DocumentBuilder::with_version(2, 0);
/// let own = builder.add_namespace("https://example.org/reports").ok_or("no namespaces")?;
/// let standard = builder.add_namespace(PDF_1_7_NAMESPACE).ok_or("no namespaces")?;
/// assert!(builder.map_role_in(own, b"chapter", b"Sect", standard));
/// assert!(!builder.map_role_in(own, b"aside", b"Aside", standard), "it came with PDF 2.0");
/// builder.add_page(200.0, 100.0, |page| {
///     page.tagged_with(&Tag::new(b"chapter").namespace(own), |page| {
///         page.raw(b"0 0 9 9 re f")
///     });
/// });
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub const PDF_1_7_NAMESPACE: &str = "http://iso.org/pdf/ssn";

/// ISO 32000-2's own standard structure namespace (14.8.6.1). Not quoted in
/// the errata; the URI is the one veraPDF's published PDF/UA-2 rule 8.2.5.2
/// tests a document's root element against.
///
/// A type that only PDF 2.0 has:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{CosDocument, DocumentEditor, Object, PdfString};
/// use tinker_pdf_cos::{DocumentBuilder, Tag, PDF_2_0_NAMESPACE};
///
/// let mut builder = DocumentBuilder::with_version(2, 0);
/// let standard = builder.add_namespace(PDF_2_0_NAMESPACE).ok_or("no namespaces")?;
/// builder.add_page(200.0, 100.0, |page| {
///     page.tagged_with(&Tag::new(b"Aside").namespace(standard), |page| {
///         page.raw(b"0 0 9 9 re f");
///     });
/// });
/// let editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// let named = editor.object_at("/Root/StructTreeRoot/K/0/K/0/NS/NS")?;
/// let uri = PdfString::literal(PDF_2_0_NAMESPACE.as_bytes().to_vec());
/// assert_eq!(named, Object::String(uri));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub const PDF_2_0_NAMESPACE: &str = "http://iso.org/pdf2/ssn";

/// MathML's namespace, the one domain-specific namespace ISO 32000-2 defines
/// (14.8.6.3; 14.7.4.2's NOTE 1 as the errata quote it).
///
/// A formula that is read as what it says, and not as the glyphs that it is drawn with:
///
/// ```
/// use tinker_pdf_cos::{DocumentBuilder, Tag, MATHML_NAMESPACE};
///
/// let mut builder = DocumentBuilder::with_version(2, 0);
/// builder.add_base_font(b"F", b"Times-Italic");
/// let mathml = builder.add_namespace(MATHML_NAMESPACE).ok_or("no namespaces")?;
/// let math = |kind: &[u8]| Tag::new(kind).namespace(mathml);
/// builder.add_page(200.0, 100.0, |page| {
///     page.tagged_with(&Tag::new(b"Formula").alt("x squared"), |page| {
///         page.tagged_with(&math(b"math"), |page| {
///             page.tagged_with(&math(b"msup"), |page| {
///                 page.tagged_with(&math(b"mi"), |page| {
///                     page.text(b"F", 12.0, 20.0, 40.0, "x")
///                 });
///                 page.tagged_with(&math(b"mn"), |page| {
///                     page.text(b"F", 8.0, 26.0, 45.0, "2")
///                 });
///             });
///         });
///     });
/// });
/// # let doc = tinker_pdf_cos::CosDocument::open(builder.finish())?;
/// # let declared = tinker_pdf_cos::extensions(&doc);
/// # assert_eq!(declared, [tinker_pdf_cos::DeveloperExtension::namespace_inclusion()]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub const MATHML_NAMESPACE: &str = "http://www.w3.org/1998/Math/MathML";

/// Whether `uri` names one of ISO 32000-2's two *standard structure
/// namespaces* (14.8.6.1: "either of the two namespaces defined above").
///
/// The structure types of PDF 2.0, and the elements of a formula:
///
/// ```
/// use tinker_pdf_cos::{is_standard_namespace, MATHML_NAMESPACE, PDF_2_0_NAMESPACE};
///
/// assert!(is_standard_namespace(PDF_2_0_NAMESPACE));
/// assert!(!is_standard_namespace(MATHML_NAMESPACE), "it has no headings and no lists");
/// ```
#[must_use]
pub fn is_standard_namespace(uri: &str) -> bool {
    uri == PDF_1_7_NAMESPACE || uri == PDF_2_0_NAMESPACE
}

/// A structure namespace (ISO 32000-2 14.7.4) a [`DocumentBuilder`]
/// registered with [`DocumentBuilder::add_namespace`], for [`Tag::namespace`]
/// to put an element in and [`DocumentBuilder::map_role_in`] to map between.
///
/// A handle rather than the URI, for the reason [`LayerId`] is one: it is
/// written as a reference to the namespace's dictionary, which exists only
/// once `finish` writes it. It carries which builder made it, and a handle
/// from another builder is not written.
///
/// The words of two makers of documents, one of whom says `note` for what goes at the foot of
/// a page and the other for what goes beside it:
///
/// ```
/// use tinker_pdf_cos::{DocumentBuilder, NamespaceId, Tag, PDF_2_0_NAMESPACE};
///
/// let mut builder = DocumentBuilder::with_version(2, 0);
/// let standard = builder.add_namespace(PDF_2_0_NAMESPACE).ok_or("no namespaces")?;
/// let mut vocabulary = |uri: &str, note: &[u8]| -> Option<NamespaceId> {
///     let own = builder.add_namespace(uri)?;
///     builder.map_role_in(own, b"note", note, standard).then_some(own)
/// };
/// let books = vocabulary("https://example.org/books", b"FENote").ok_or("refused")?;
/// let leaflets = vocabulary("https://example.org/leaflets", b"Aside").ok_or("refused")?;
/// assert_ne!(books, leaflets);
/// assert_eq!(builder.add_namespace("https://example.org/books"), Some(books));
/// let foot = Tag::new(b"note").namespace(books);
/// assert_eq!(foot.kind(), b"note");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NamespaceId {
    /// The [`DocumentBuilder`] that registered it: see [`BuilderSerial`].
    builder: BuilderSerial,
    /// Its position among that builder's namespaces.
    index: u32,
}

/// A namespace as [`DocumentBuilder::add_namespace`] registered it.
#[derive(Clone, Debug)]
struct StructNamespace {
    /// `/NS` (Table 356), the namespace's name.
    uri: String,
    /// `/RoleMapNS`: each type of this namespace, and the type and namespace
    /// (by index) it maps to.
    role_map: BTreeMap<Vec<u8>, (Vec<u8>, u32)>,
}

/// A structure element to open: its type, and what it says about itself
/// (14.7.2 Table 323, 14.9, 14.8.5).
///
/// Built by chaining — `Tag::new(b"Figure").alt("A cat asleep on a mat")` —
/// and handed to [`PageBuilder::tagged_with`] or [`PageBuilder::open_tag`].
/// Every property is optional and each is written only when stated, so a
/// `Tag` naming nothing but its type writes exactly what
/// [`PageBuilder::tagged`] always has.
///
/// The text properties are **text strings** (7.9.2.2), encoded for the
/// version the document declares, as `/Info` and outline titles are.
///
/// A figure of a page, with what it shows for whoever does not see it:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{CosDocument, DocumentEditor, Object, PdfString};
/// use tinker_pdf_cos::{DocumentBuilder, Tag};
///
/// let mill = Tag::new(b"Figure").title("Figure 3").alt("A tide mill, its wheel in the water");
/// assert_eq!(mill.kind(), b"Figure");
/// let mut builder = DocumentBuilder::new();
/// builder.add_page(200.0, 100.0, |page| {
///     page.tagged_with(&mill, |page| page.raw(b"20 20 60 60 re f"));
/// });
/// let editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// let title = editor.object_at("/Root/StructTreeRoot/K/0/K/0/T")?;
/// assert_eq!(title, Object::String(PdfString::literal(b"Figure 3".to_vec())));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct Tag {
    kind: Vec<u8>,
    key: Option<u64>,
    order: u64,
    props: ElementProps,
    keep: bool,
}

/// The properties a [`Tag`] carries apart from its type.
#[derive(Clone, Debug, Default, PartialEq)]
struct ElementProps {
    /// `/T`.
    title: Option<String>,
    /// `/Lang` (14.9.2).
    lang: Option<String>,
    /// `/Alt` (14.9.3).
    alt: Option<String>,
    /// `/ActualText` (14.9.4).
    actual_text: Option<String>,
    /// `/E` (14.9.5).
    expansion: Option<String>,
    /// `/ID`, and the `/IDTree` entry that finds it.
    id: Option<Vec<u8>>,
    /// The `/Table` owner's attributes (14.8.5.7).
    table: Option<TableAttributes>,
    /// What a list or an item of one says of its numbering (14.8.5.5).
    list: Option<ListAttributes>,
    /// What a field of a form is that is drawn and is none (14.8.5.6).
    print_field: Option<PrintField>,
    /// The Layout owner's `/WritingMode` (ISO 32000-2 §14.8.5.4.2).
    writing_mode: Option<LayoutWritingMode>,
    /// `/NS` (ISO 32000-2 Table 355): the namespace the element's type is in.
    namespace: Option<NamespaceId>,
    /// The attributes that namespace defines, by name, in the order stated:
    /// one attribute object owned by the namespace (ISO 32000-2 14.7.6).
    namespace_attributes: Vec<(String, String)>,
    /// `/AF` (ISO 32000-2 14.13): files associated with the element.
    files: Vec<NewAssociatedFile>,
    /// The type it is written as where it holds no link annotation.
    unlinked: Option<Vec<u8>>,
}

impl ElementProps {
    /// For a merged element: every property `other` states that `self` does
    /// not. Where both halves made a statement, the first half's stands.
    fn fill_from(&mut self, other: &ElementProps) {
        let ElementProps {
            title,
            lang,
            alt,
            actual_text,
            expansion,
            id,
            table,
            list,
            print_field,
            writing_mode,
            namespace,
            namespace_attributes,
            files,
            unlinked,
        } = other;
        if self.files.is_empty() {
            self.files.clone_from(files);
        }
        // Attributes belong to the namespace that defines them: a half that
        // named another keeps its own and takes none.
        if self.namespace_attributes.is_empty()
            && (self.namespace.is_none() || self.namespace == *namespace)
        {
            self.namespace_attributes.clone_from(namespace_attributes);
        }
        fill(&mut self.title, title);
        fill(&mut self.lang, lang);
        fill(&mut self.alt, alt);
        fill(&mut self.actual_text, actual_text);
        fill(&mut self.expansion, expansion);
        fill(&mut self.id, id);
        fill(&mut self.table, table);
        fill(&mut self.list, list);
        fill(&mut self.print_field, print_field);
        fill(&mut self.writing_mode, writing_mode);
        fill(&mut self.namespace, namespace);
        fill(&mut self.unlinked, unlinked);
    }

    /// Whether these say something about the element's content, which keeps
    /// an element that drew nothing. A namespace does not: it says what the
    /// element's *type* means, and an empty `/section` in a namespace is as
    /// empty as an empty `/Span` in none; nor do the attributes that
    /// namespace defines, which say how the type is meant, or the type of an
    /// element with no link. Nor does a writing mode, which says how the
    /// content is written where there is some, or a list's numbering, which
    /// says how the items are where there are some.
    fn says_something(&self) -> bool {
        let ElementProps {
            title,
            lang,
            alt,
            actual_text,
            expansion,
            id,
            table,
            list: _,
            print_field: _,
            writing_mode: _,
            namespace: _,
            namespace_attributes: _,
            files,
            unlinked: _,
        } = self;
        title.is_some()
            || lang.is_some()
            || alt.is_some()
            || actual_text.is_some()
            || expansion.is_some()
            || id.is_some()
            || table.is_some()
            || !files.is_empty()
    }
}

fn fill<T: Clone>(slot: &mut Option<T>, other: &Option<T>) {
    if slot.is_none() {
        slot.clone_from(other);
    }
}

impl Tag {
    /// An element of structure type `kind` — `P`, `H1`, `Figure`, `Span`, or
    /// a type of the caller's own that [`DocumentBuilder::map_role`] maps to
    /// one of them.
    #[must_use]
    pub fn new(kind: &[u8]) -> Tag {
        Tag {
            kind: kind.to_vec(),
            key: None,
            order: 0,
            props: ElementProps::default(),
            keep: false,
        }
    }

    /// Names the element, so that its halves drawn on different pages are
    /// one element — the [`Tag`] form of [`PageBuilder::tagged_keyed`], whose
    /// documentation says what `key` and `order` each answer.
    ///
    /// A quotation that begins at the foot of one page and ends at the head of the next:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor, Tag};
    /// let quotation = Tag::new(b"BlockQuote").lang("la").keyed(1, 0);
    /// # let mut builder = DocumentBuilder::new();
    /// for _ in 0..2 {
    ///     builder.add_page(200.0, 100.0, |page| {
    ///         page.tagged_with(&quotation, |page| page.raw(b"20 20 160 60 re f"));
    ///     });
    /// }
    /// let editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// let elements = editor.object_at("/Root/StructTreeRoot/K/0/K")?;
    /// assert_eq!(elements.as_array().map(|all| all.len()), Some(1));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn keyed(mut self, key: u64, order: u64) -> Tag {
        self.key = Some(key);
        self.order = order;
        self
    }

    /// `/T`, a title for the element (14.7.2 Table 323).
    #[must_use]
    pub fn title(mut self, text: &str) -> Tag {
        self.props.title = Some(text.to_owned());
        self
    }

    /// `/Lang`, the natural language of the element's content (14.9.2).
    ///
    /// A language tag as BCP 47 spells one (`en`, `fr-CA`, `zh-Hant`), or the
    /// empty string for a language that is not known. It is the caller's
    /// statement and is written as given; [`is_language_tag`] is the check a
    /// caller holding text from a document it did not write makes first.
    ///
    /// A title in another language than the rest, with what it says in full where it is short:
    ///
    /// ```
    /// # use tinker_pdf_cos::{is_language_tag, DocumentBuilder, Tag};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_base_font(b"F", b"Helvetica");
    /// let language = "de-CH"; // As it stands in a file of somebody else's.
    /// let short = Tag::new(b"Span").expansion("Schweizerische Bundesbahnen");
    /// let short = if is_language_tag(language) { short.lang(language) } else { short };
    /// builder.set_language("en");
    /// builder.add_page(200.0, 100.0, |page| {
    ///     page.tagged_with(&short, |page| page.text(b"F", 12.0, 20.0, 40.0, "SBB"));
    /// });
    /// # let file = builder.finish();
    /// # let holds = |text: &str| file.windows(text.len()).any(|part| part == text.as_bytes());
    /// # assert!(
    /// #     holds("/Lang (de-CH)")
    /// #         && holds("/E (Schweizerische Bundesbahnen)")
    /// #         && holds("/Lang (en)")
    /// # );
    /// ```
    #[must_use]
    pub fn lang(mut self, tag: &str) -> Tag {
        self.props.lang = Some(tag.to_owned());
        self
    }

    /// `/Alt`, a description of content that is not text (14.9.3) — what a
    /// `/Figure` is a picture *of*.
    #[must_use]
    pub fn alt(mut self, text: &str) -> Tag {
        self.props.alt = Some(text.to_owned());
        self
    }

    /// `/ActualText`, what the content *is* where the glyphs drawn do not say
    /// it (14.9.4): a drop capital drawn as a picture, a ligature, a word
    /// hyphenated across a line.
    ///
    /// The first letter of a chapter, which is a picture:
    ///
    /// ```
    /// # use tinker_pdf_cos::{DocumentBuilder, ImageData, Tag};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_base_font(b"F", b"Times-Roman");
    /// # builder.add_image(b"Initial", &ImageData::Gray8 { width: 1, height: 1, data: &[90] });
    /// builder.add_page(200.0, 100.0, |page| {
    ///     page.tagged(b"P", |page| {
    ///         page.tagged_with(&Tag::new(b"Span").actual_text("O"), |page| {
    ///             page.image(b"Initial", 20.0, 40.0, 30.0, 30.0);
    ///         });
    ///         page.text(b"F", 12.0, 52.0, 58.0, "nce there was a harbour");
    ///     });
    /// });
    /// # let file = builder.finish();
    /// # assert!(file.windows(15).any(|part| part == b"/ActualText (O)"));
    /// ```
    #[must_use]
    pub fn actual_text(mut self, text: &str) -> Tag {
        self.props.actual_text = Some(text.to_owned());
        self
    }

    /// `/E`, the expansion of an abbreviation or acronym (14.9.5).
    #[must_use]
    pub fn expansion(mut self, text: &str) -> Tag {
        self.props.expansion = Some(text.to_owned());
        self
    }

    /// `/ID`, the element's identifier (14.7.2 Table 323), which the
    /// structure tree root's `/IDTree` maps back to it and which a table
    /// cell's [`TableAttributes::headers`] names.
    ///
    /// Identifiers are unique in a document. The first element in the tree's
    /// order to carry one keeps it, or one that was ended with it before that
    /// came ([`DocumentBuilder::end_elements`]); any other is written without
    /// it, and [`DocumentBuilder::duplicate_element_ids`] says which before
    /// the document is finished.
    ///
    /// The heading of a column, and a cell that says it is under it:
    ///
    /// ```
    /// # use tinker_pdf_cos::{DocumentBuilder, TableAttributes, TableScope, Tag};
    /// let mut of_a_column = TableAttributes::default();
    /// of_a_column.scope = Some(TableScope::Column);
    /// let mut under_it = TableAttributes::default();
    /// under_it.headers = vec![b"depth".to_vec()];
    /// let heading = Tag::new(b"TH").id(b"depth").table(of_a_column);
    /// let cell = Tag::new(b"TD").table(under_it);
    ///
    /// # let mut builder = DocumentBuilder::new();
    /// builder.add_page(200.0, 100.0, |page| {
    ///     page.tagged(b"Table", |page| {
    ///         page.tagged(b"TR", |page| {
    ///             page.tagged_with(&heading, |page| page.raw(b"0 50 9 9 re f"))
    ///         });
    ///         page.tagged(b"TR", |page| {
    ///             page.tagged_with(&cell, |page| page.raw(b"0 0 9 9 re f"))
    ///         });
    ///     });
    /// });
    /// assert!(builder.duplicate_element_ids().is_empty());
    /// # let file = builder.finish();
    /// # assert!(file.windows(18).any(|part| part == b"/Headers [(depth)]"));
    /// ```
    #[must_use]
    pub fn id(mut self, id: &[u8]) -> Tag {
        self.props.id = Some(id.to_vec());
        self
    }

    /// The attributes of the `/Table` owner (14.8.5.7): which header cells
    /// head this cell, which way a header cell's heading runs, a table's
    /// summary, and a cell's spans. Written only when they state something.
    #[must_use]
    pub fn table(mut self, attributes: TableAttributes) -> Tag {
        self.props.table = Some(attributes);
        self
    }

    /// What a list says of its numbering, or an item of its own number: the
    /// `/ListNumbering` of the `/List` owner (14.8.5.5) and HTML's `start` and
    /// `value` of the `/HTML-4.01` owner, which 14.8.5.2 has for the
    /// attributes of a translation to HTML. Written only when they state
    /// something, an attribute object for each owner. Stating them does not
    /// keep an element that drew nothing.
    #[must_use]
    pub fn list(mut self, attributes: ListAttributes) -> Tag {
        self.props.list = Some(attributes);
        self
    }

    /// What a `/Form` is whose field is drawn on the page and is none of the document's: the
    /// attributes of the `/PrintField` owner (14.8.5.6), which let it have what is drawn as
    /// its content.
    #[doc(hidden)]
    #[must_use]
    pub fn print_field(mut self, field: PrintField) -> Tag {
        self.props.print_field = Some(field);
        self
    }

    /// The Layout owner's `/WritingMode` (ISO 32000-2 §14.8.5.4.2): the
    /// direction the element's lines are written in, which its descendants
    /// inherit where they state none. Written as an attribute object of its
    /// own, beside the Table attributes where the element has them.
    #[must_use]
    pub fn writing_mode(mut self, mode: LayoutWritingMode) -> Tag {
        self.props.writing_mode = Some(mode);
        self
    }

    /// The type the element is written as where it holds no link annotation in
    /// the end, for a `Link` whose target may yet turn out not to be there: a
    /// link to a name no page is ever given ([`Target::Named`]) is not written,
    /// and a `/Link` (14.8.4.4.2) holds the annotation that makes it one.
    ///
    /// A reference to a chapter that may be left out of the document in the end, as it is here:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor, Object, Tag, Target};
    /// let reference = Tag::new(b"Link").unlinked(b"Span");
    /// let chapter = Target::Named(b"chapter 9".to_vec());
    /// # let mut builder = DocumentBuilder::new();
    /// builder.add_page(200.0, 100.0, |page| {
    ///     page.tagged_with(&reference, |page| {
    ///         page.raw(b"20 40 60 1 re f");
    ///         page.link(20.0, 38.0, 80.0, 52.0, &chapter);
    ///     });
    /// });
    /// let editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// let kind = editor.object_at("/Root/StructTreeRoot/K/0/K/0/S")?;
    /// assert_eq!(kind, Object::Name(editor.intern(b"Span")));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn unlinked(mut self, kind: &[u8]) -> Tag {
        self.props.unlinked = Some(kind.to_vec());
        self
    }

    /// `/NS` (ISO 32000-2 Table 355): puts the element's type in `namespace`,
    /// so that `/S /section` means the `section` of that namespace — which
    /// [`DocumentBuilder::map_role_in`] can then map to what it stands for.
    ///
    /// An element naming no namespace is in ISO 32000-2's default standard
    /// structure namespace, after the `/RoleMap` is applied (14.8.6.1, as the
    /// approved errata state it), which is what every element this builder
    /// wrote before namespaces existed is.
    ///
    /// A handle from another builder is not written: the element is written
    /// in no namespace, as if this had not been called.
    #[must_use]
    pub fn namespace(mut self, namespace: NamespaceId) -> Tag {
        self.props.namespace = Some(namespace);
        self
    }

    /// An attribute the element's own namespace defines — MathML's
    /// `stretchy` on an `mo`, its `display` on a `math` — by its name in that
    /// namespace and its value as the namespace spells it.
    ///
    /// Written with every other of the element's in one attribute object
    /// owned by the namespace, `/O /NSO` with `/NS` naming it (ISO 32000-2
    /// 14.7.6), each a text string; `StructElement::namespace_attributes`
    /// reads them back. The same name again replaces the value.
    ///
    /// An element that names no namespace of this builder's
    /// ([`Tag::namespace`]) has no owner for them, and they are not written;
    /// nor are an empty name and the two an attribute object keeps for
    /// itself, `O` and `NS`. Stating one does not keep an element that drew
    /// nothing ([`Tag::keep_empty`] does).
    ///
    /// A bracket that is as high as what it is round:
    ///
    /// ```
    /// # use tinker_pdf_cos::{DocumentBuilder, Tag, MATHML_NAMESPACE};
    /// let mut builder = DocumentBuilder::with_version(2, 0);
    /// let mathml = builder.add_namespace(MATHML_NAMESPACE).ok_or("no namespaces")?;
    /// let bracket = Tag::new(b"mo").namespace(mathml).namespace_attribute("stretchy", "true");
    /// builder.add_page(200.0, 100.0, |page| {
    ///     page.tagged_with(&bracket, |page| page.raw(b"20 20 m 16 40 l 20 60 l S"));
    /// });
    /// # let file = builder.finish();
    /// # assert!(file.windows(16).any(|part| part == b"/stretchy (true)"));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn namespace_attribute(mut self, name: &str, value: &str) -> Tag {
        if name.is_empty() || name == "O" || name == "NS" {
            return self;
        }
        let stated = &mut self.props.namespace_attributes;
        match stated.iter_mut().find(|(known, _)| known == name) {
            Some((_, held)) => value.clone_into(held),
            None => stated.push((name.to_owned(), value.to_owned())),
        }
        self
    }

    /// `/AF` (ISO 32000-2 14.13): associates `file` with the element — the
    /// data a table was drawn from, the source a formula was typeset from.
    /// Each call adds one, in order.
    ///
    /// A file [`NewAssociatedFile::is_writable`] refuses is not added. In a
    /// document that may not carry associated files — see
    /// [`DocumentBuilder::associate_file`] — the element is opened without
    /// them, and under an archival profile [`PageBuilder::open_tag`] records
    /// [`ArchivalRefusal::AssociatedFile`].
    ///
    /// A list from left to right with the spreadsheet that it was made from:
    ///
    /// ```
    /// # use tinker_pdf_cos::{
    /// #     DocumentBuilder, FileRelationship, LayoutWritingMode, ListAttributes, ListNumbering,
    /// #     NewAssociatedFile, Tag,
    /// # };
    /// # let sheet = b"Buoys;3\nLamps;7\n".to_vec();
    /// let kind = FileRelationship::Source;
    /// let source = NewAssociatedFile::new("stores.csv", "text/csv", kind, sheet);
    /// let mut numbered = ListAttributes::default();
    /// numbered.numbering = Some(ListNumbering::Decimal);
    /// let list = Tag::new(b"L")
    ///     .list(numbered)
    ///     .writing_mode(LayoutWritingMode::LrTb)
    ///     .associated_file(source);
    ///
    /// let mut builder = DocumentBuilder::with_version(2, 0);
    /// builder.add_page(200.0, 100.0, |page| {
    ///     page.tagged_with(&list, |page| page.tagged(b"LI", |page| page.raw(b"20 40 90 9 re f")));
    /// });
    /// # let file = builder.finish();
    /// # let holds = |text: &str| file.windows(text.len()).any(|part| part == text.as_bytes());
    /// # assert!(holds("/AFRelationship /Source") && holds("/WritingMode /LrTb"));
    /// ```
    #[must_use]
    pub fn associated_file(mut self, file: NewAssociatedFile) -> Tag {
        if file.is_writable() {
            self.props.files.push(file);
        }
        self
    }

    /// Writes the element even if nothing is drawn inside it.
    ///
    /// An element carrying any property but a namespace is kept anyway; this
    /// is for one that carries none and still means something by being there
    /// empty — a table cell with nothing in it, which keeps the cells after
    /// it in their columns.
    ///
    /// A row of a table whose middle cell is empty, and is a cell all the same:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor, Tag};
    /// # let mut builder = DocumentBuilder::new();
    /// builder.add_page(200.0, 100.0, |page| {
    ///     page.tagged(b"Table", |page| {
    ///         page.tagged(b"TR", |page| {
    ///             page.tagged(b"TD", |page| page.raw(b"20 40 9 9 re f"));
    ///             page.tagged_with(&Tag::new(b"TD").keep_empty(), |_| {});
    ///             page.tagged(b"TD", |page| page.raw(b"120 40 9 9 re f"));
    ///         });
    ///     });
    /// });
    /// let editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// let row = editor.object_at("/Root/StructTreeRoot/K/0/K/0/K/0/K")?;
    /// assert_eq!(row.as_array().map(|cells| cells.len()), Some(3));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn keep_empty(mut self) -> Tag {
        self.keep = true;
        self
    }

    /// The structure type.
    #[must_use]
    pub fn kind(&self) -> &[u8] {
        &self.kind
    }

    fn boxed_props(&self) -> Option<Box<ElementProps>> {
        (self.props != ElementProps::default()).then(|| Box::new(self.props.clone()))
    }
}

/// The standard attributes of a table or a table cell (ISO 32000-1 14.8.5.7,
/// Table 349), written as an attribute object whose owner `/O` is `/Table`.
///
/// The same type the reader hands back (`StructElement::table` on the
/// facade), so a write followed by a read is an equality rather than a
/// translation.
///
/// A heading over two columns, and one that says nothing of itself:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{CosDocument, DocumentEditor, Object};
/// use tinker_pdf_cos::{DocumentBuilder, TableAttributes, TableScope, Tag};
///
/// let mut wide = TableAttributes::default();
/// assert!(wide.is_empty());
/// wide.scope = Some(TableScope::Column);
/// wide.col_span = Some(2);
///
/// let mut builder = DocumentBuilder::new();
/// builder.add_page(200.0, 100.0, |page| {
///     page.tagged(b"Table", |page| {
///         page.tagged(b"TR", |page| {
///             page.tagged_with(&Tag::new(b"TH").table(wide), |page| page.raw(b"0 0 9 9 re f"));
///         });
///     });
/// });
/// let editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// let span = editor.object_at("/Root/StructTreeRoot/K/0/K/0/K/0/K/0/A/ColSpan")?;
/// assert_eq!(span, Object::Int(2));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct TableAttributes {
    /// `/Headers` (PDF 1.5): the identifiers ([`Tag::id`]) of the header
    /// cells that head this one, in the order given.
    ///
    /// Written as given. An identifier no element carries is a reference into
    /// nothing, which a writer cannot repair and should not be handed.
    pub headers: Vec<Vec<u8>>,
    /// `/Scope` (PDF 1.5): which cells a header cell heads.
    pub scope: Option<TableScope>,
    /// `/Summary` (PDF 1.7): what the table is for, for a reader who cannot
    /// see it. A text string.
    pub summary: Option<String>,
    /// `/RowSpan`: how many rows the cell spans. Table 349's default is one,
    /// and a span of zero is not a span: it is not written.
    pub row_span: Option<u32>,
    /// `/ColSpan`: how many columns.
    pub col_span: Option<u32>,
}

impl TableAttributes {
    /// Whether this would write nothing at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.headers.is_empty()
            && self.scope.is_none()
            && self.summary.is_none()
            && self.row_span.unwrap_or(0) == 0
            && self.col_span.unwrap_or(0) == 0
    }
}

/// What a list (`/L`) says of how its items are numbered, and an item (`/LI`)
/// of its own number.
///
/// The same type the reader hands back (`StructElement::list` on the facade),
/// so a write followed by a read is an equality rather than a translation.
///
/// A list that goes on from an earlier one, in small roman numerals from four:
///
/// ```
/// use tinker_pdf_cos::{DocumentBuilder, ListAttributes, ListNumbering, Tag};
///
/// let mut on = ListAttributes::default();
/// assert!(on.is_empty());
/// on.numbering = Some(ListNumbering::LowerRoman);
/// on.start = Some(4);
///
/// let mut builder = DocumentBuilder::new();
/// builder.add_base_font(b"F", b"Helvetica");
/// builder.add_page(200.0, 100.0, |page| {
///     page.tagged_with(&Tag::new(b"L").list(on), |page| {
///         page.tagged(b"LI", |page| page.text(b"F", 12.0, 20.0, 40.0, "iv. Lights at sea"));
///     });
/// });
/// # let file = builder.finish();
/// # let holds = |text: &str| file.windows(text.len()).any(|part| part == text.as_bytes());
/// # assert!(holds("/ListNumbering /LowerRoman") && holds("/start 4"));
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct ListAttributes {
    /// `/ListNumbering` of the `/List` owner (ISO 32000-1 14.8.5.5, Table
    /// 347): the numbering or the bullet of the list's labels.
    pub numbering: Option<ListNumbering>,
    /// `start` of the `/HTML-4.01` owner, HTML's: the number of a numbered
    /// list's first item, 1 where it states none.
    pub start: Option<i32>,
    /// `value` of the `/HTML-4.01` owner, HTML's: the number of this item,
    /// one more than the item before it where it states none.
    pub value: Option<i32>,
}

impl ListAttributes {
    /// Whether this would write nothing at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == ListAttributes::default()
    }
}

/// A field of a form that is drawn on the page and is none of the document's (14.8.5.6,
/// Table 348).
#[doc(hidden)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrintField {
    pub role: PrintRole,
    /// Whether a check box or a radio button is on.
    pub is_on: Option<bool>,
    /// What the field is called, for who has it read aloud.
    pub called: Option<String>,
}

/// What sort of field that is.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrintRole {
    Radio,
    Check,
    Button,
    /// Text that is written in it, or one of several that is chosen.
    Text,
    /// A list, which is as text is before PDF 2.0.
    List,
}

/// Table 347's `/ListNumbering`, and the three names ISO 32000-2 adds to it
/// (Table 382): how the labels of a list are numbered, or that they are not.
///
/// What a list is numbered by, told by the name that a document has it by, and the choices for
/// one that is to have numbers:
///
/// ```
/// use tinker_pdf_cos::ListNumbering;
///
/// let read = ListNumbering::from_name(b"LowerAlpha").ok_or("no such numbering")?;
/// assert!(read.is_ordered());
/// assert_eq!(ListNumbering::from_name(b"Stars"), None);
///
/// let choices = ListNumbering::ALL.into_iter().filter(|numbering| numbering.is_ordered());
/// let names: Vec<&[u8]> = choices.map(ListNumbering::name).collect();
/// assert_eq!(names.len(), 6);
/// assert!(names.contains(&&b"Decimal"[..]) && !names.contains(&&b"Disc"[..]));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ListNumbering {
    /// `/None`: no numbering, whatever text the labels have.
    None,
    /// `/Unordered` (PDF 2.0): a bullet the list does not say.
    Unordered,
    /// `/Description` (PDF 2.0): each label a term, and its item what
    /// describes it.
    Description,
    /// `/Disc`: a solid circular bullet.
    Disc,
    /// `/Circle`: an open circular bullet.
    Circle,
    /// `/Square`: a solid square bullet.
    Square,
    /// `/Ordered` (PDF 2.0): numbered in a way the list does not say.
    Ordered,
    /// `/Decimal`: 1, 2, 3.
    Decimal,
    /// `/UpperRoman`: I, II, III.
    UpperRoman,
    /// `/LowerRoman`: i, ii, iii.
    LowerRoman,
    /// `/UpperAlpha`: A, B, C.
    UpperAlpha,
    /// `/LowerAlpha`: a, b, c.
    LowerAlpha,
}

impl ListNumbering {
    /// Every value.
    pub const ALL: [ListNumbering; 12] = [
        ListNumbering::None,
        ListNumbering::Unordered,
        ListNumbering::Description,
        ListNumbering::Disc,
        ListNumbering::Circle,
        ListNumbering::Square,
        ListNumbering::Ordered,
        ListNumbering::Decimal,
        ListNumbering::UpperRoman,
        ListNumbering::LowerRoman,
        ListNumbering::UpperAlpha,
        ListNumbering::LowerAlpha,
    ];

    /// The name Table 347 or Table 382 spells it with.
    #[must_use]
    pub const fn name(self) -> &'static [u8] {
        match self {
            ListNumbering::None => b"None",
            ListNumbering::Unordered => b"Unordered",
            ListNumbering::Description => b"Description",
            ListNumbering::Disc => b"Disc",
            ListNumbering::Circle => b"Circle",
            ListNumbering::Square => b"Square",
            ListNumbering::Ordered => b"Ordered",
            ListNumbering::Decimal => b"Decimal",
            ListNumbering::UpperRoman => b"UpperRoman",
            ListNumbering::LowerRoman => b"LowerRoman",
            ListNumbering::UpperAlpha => b"UpperAlpha",
            ListNumbering::LowerAlpha => b"LowerAlpha",
        }
    }

    /// The numbering a name spells, if it is one of the two tables'.
    #[must_use]
    pub fn from_name(name: &[u8]) -> Option<ListNumbering> {
        ListNumbering::ALL
            .into_iter()
            .find(|numbering| numbering.name() == name)
    }

    /// Whether the items follow one another by number: every numbering, and
    /// no bullet, no description and not [`ListNumbering::None`].
    #[must_use]
    pub const fn is_ordered(self) -> bool {
        match self {
            ListNumbering::Ordered
            | ListNumbering::Decimal
            | ListNumbering::UpperRoman
            | ListNumbering::LowerRoman
            | ListNumbering::UpperAlpha
            | ListNumbering::LowerAlpha => true,
            ListNumbering::None
            | ListNumbering::Unordered
            | ListNumbering::Description
            | ListNumbering::Disc
            | ListNumbering::Circle
            | ListNumbering::Square => false,
        }
    }
}

/// The Layout owner's `/WritingMode` (ISO 32000-2 §14.8.5.4.2, Table 378):
/// the direction an element's lines are written in, and the lines stacked
/// top to bottom.
///
/// A paragraph of Hebrew in a document of English:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{CosDocument, DocumentEditor, Object};
/// use tinker_pdf_cos::{DocumentBuilder, LayoutWritingMode, Tag};
///
/// let mode = LayoutWritingMode::RlTb;
/// let hebrew = Tag::new(b"P").lang("he").writing_mode(mode);
/// let mut builder = DocumentBuilder::new();
/// builder.add_page(200.0, 100.0, |page| {
///     page.tagged_with(&hebrew, |page| page.raw(b"20 40 160 12 re f"));
/// });
/// let editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// let written = editor.object_at("/Root/StructTreeRoot/K/0/K/0/A/WritingMode")?;
/// assert_eq!(written, Object::Name(editor.intern(mode.name())));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutWritingMode {
    /// `/LrTb`: each line left to right.
    LrTb,
    /// `/RlTb`: each line right to left.
    RlTb,
}

impl LayoutWritingMode {
    /// The name Table 378 spells it with.
    #[must_use]
    pub fn name(self) -> &'static [u8] {
        match self {
            LayoutWritingMode::LrTb => b"LrTb",
            LayoutWritingMode::RlTb => b"RlTb",
        }
    }
}

/// Table 349's `/Scope`: whether a header cell heads its row, its column, or
/// both.
///
/// Which cells a heading is for, off a table of somebody else's:
///
/// ```
/// use tinker_pdf_cos::TableScope;
///
/// let is_of = |scope: &[u8], column: usize, row: usize| match TableScope::from_name(scope) {
///     Some(TableScope::Row) => row == 0,
///     Some(TableScope::Column) => column == 0,
///     Some(TableScope::Both) => row == 0 || column == 0,
///     None => false,
/// };
/// // From the heading, one column on and none down.
/// assert!(is_of(b"Row", 1, 0) && !is_of(b"Column", 1, 0));
/// assert_eq!(TableScope::Both.name(), b"Both");
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableScope {
    /// `/Row`.
    Row,
    /// `/Column`.
    Column,
    /// `/Both`.
    Both,
}

impl TableScope {
    /// The name Table 349 spells it with.
    #[must_use]
    pub fn name(self) -> &'static [u8] {
        match self {
            TableScope::Row => b"Row",
            TableScope::Column => b"Column",
            TableScope::Both => b"Both",
        }
    }

    /// The scope a name spells, if it is one of Table 349's three.
    #[must_use]
    pub fn from_name(name: &[u8]) -> Option<TableScope> {
        match name {
            b"Row" => Some(TableScope::Row),
            b"Column" => Some(TableScope::Column),
            b"Both" => Some(TableScope::Both),
            _ => None,
        }
    }
}

/// Whether `text` has the shape of a language tag (14.9.2.2).
///
/// ISO 32000-1 14.9.2 defines the value by RFC 3066 and ISO 32000-2 by BCP 47,
/// and both build a tag out of subtags of one to eight letters and digits
/// joined by hyphens, the first of them letters only. This checks that shape
/// and consults no registry — the check that can be made without one, and the
/// grammar the facade's PDF/A validator holds parts 2 and 3 to. The empty
/// string is accepted: it says the language is unknown, which is a statement
/// rather than an omission, and ISO 19005's conforming fixtures write it.
///
/// What a person types where a language is asked for:
///
/// ```
/// use tinker_pdf_cos::is_language_tag;
///
/// assert!(is_language_tag("zh-Hant-TW") && is_language_tag(""));
/// assert!(!is_language_tag("English (UK)") && !is_language_tag("en_GB"));
/// ```
#[must_use]
pub fn is_language_tag(text: &str) -> bool {
    if text.is_empty() {
        return true;
    }
    text.split('-').enumerate().all(|(at, subtag)| {
        (1..=8).contains(&subtag.len())
            && if at == 0 {
                subtag.bytes().all(|b| b.is_ascii_alphabetic())
            } else {
                subtag.bytes().all(|b| b.is_ascii_alphanumeric())
            }
    })
}

impl PageBuilder {
    /// Sets `/MediaBox` (7.7.3.3) to the box between two opposite corners, in
    /// either order (7.9.5), in place of the `[0 0 width height]` the page was
    /// begun with: a page whose lower-left corner is not the origin.
    ///
    /// Returns false, changing nothing, for a corner that is no finite number
    /// and for a box with no area, as the file would state it.
    ///
    /// A drawing whose middle is the origin:
    ///
    /// ```
    /// # use tinker_pdf_cos::{pages, CosDocument, DocumentBuilder, Path, PathStyle, Stroke};
    /// # let mut builder = DocumentBuilder::new();
    /// builder.add_page(200.0, 100.0, |page| {
    ///     assert!(page.set_media_box(-100.0, -50.0, 100.0, 50.0));
    ///     page.draw(
    ///         &Path::new().circle([0.0, 0.0], 40.0),
    ///         &PathStyle::stroked(Stroke::default()),
    ///     );
    ///     assert!(!page.set_media_box(0.0, 0.0, 200.0, 0.0), "it is no page");
    /// });
    /// let doc = CosDocument::open(builder.finish())?;
    /// let page = pages::at(&doc, 0).ok_or("no page")?;
    /// assert_eq!((page.media_box.x0, page.size()), (-100.0, (200.0, 100.0)));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn set_media_box(&mut self, x0: f64, y0: f64, x1: f64, y1: f64) -> bool {
        let corners = box_between([x0, y0, x1, y1]);
        if corners.is_some() {
            self.media_box = corners;
        }
        corners.is_some()
    }

    /// Turns the page clockwise by `degrees` where it is shown or printed
    /// (`/Rotate`, 7.7.3.3): a multiple of 90, of which the page keeps the
    /// quarter turns past whole ones. What is drawn on it is drawn in the same
    /// coordinates whatever it is turned by.
    ///
    /// Returns false, changing nothing, for any other number of degrees.
    ///
    /// A wide table on a page that is printed upright and read turned:
    ///
    /// ```
    /// # use tinker_pdf_cos::{pages, CosDocument, DocumentBuilder};
    /// # let mut builder = DocumentBuilder::new();
    /// builder.add_page(200.0, 300.0, |page| {
    ///     assert!(page.set_rotation(90));
    ///     page.raw(b"q 0 1 -1 0 200 0 cm 20 20 260 160 re S Q"); // Along the longer side.
    ///     assert!(!page.set_rotation(45));
    /// });
    /// let doc = CosDocument::open(builder.finish())?;
    /// let page = pages::at(&doc, 0).ok_or("no page")?;
    /// assert_eq!((page.rotation, page.size()), (90, (300.0, 200.0)));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn set_rotation(&mut self, degrees: i64) -> bool {
        if degrees % 90 != 0 {
            return false;
        }
        self.rotation = degrees.rem_euclid(360);
        true
    }

    /// Has a unit of the page's own space be `points` seventy-seconds of an inch
    /// (`/UserUnit`, 14.11.2 and Table 30), in place of one. The page's boxes and
    /// all that is drawn on it are in those units, whichever of them were stated
    /// before this: it is how a page is larger than the 14 400 units a side that
    /// Annex C.2 has as the most.
    ///
    /// Returns false, changing nothing, for a number that is not finite and
    /// positive as the file would state it, and on a page of a version before 1.6,
    /// which has no such entry.
    ///
    /// A banner of ten metres by one, in units of ten points:
    ///
    /// ```
    /// # use tinker_pdf_cos::{pages, CosDocument, DocumentBuilder};
    /// let metres = |length: f64| length / 0.0254 * 72.0;
    /// # let mut builder = DocumentBuilder::new();
    /// builder.add_page(metres(10.0) / 10.0, metres(1.0) / 10.0, |page| {
    ///     assert!(page.set_user_unit(10.0));
    ///     assert!(!page.set_user_unit(0.0));
    /// });
    /// let doc = CosDocument::open(builder.finish())?;
    /// let (width, _) = pages::at(&doc, 0).ok_or("no page")?.size();
    /// assert!((width - metres(10.0)).abs() < 0.01);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn set_user_unit(&mut self, points: f64) -> bool {
        let points = crate::write::written_real(points);
        let is_one = self.version >= USER_UNIT_SINCE && points > 0.0;
        if is_one {
            self.user_unit = points;
        }
        is_one
    }

    /// Sets `/CropBox`, as `[x0 y0 x1 y1]` in points from the bottom-left.
    ///
    /// 7.7.3.3: the region a viewer displays, defaulting to `/MediaBox` when
    /// absent — which is why this is an option rather than a value every page
    /// carries. A caller that has nothing to say about the visible region
    /// should say nothing, because a `/CropBox` equal to the media box is a
    /// statement where its absence is not.
    ///
    /// Nothing is normalised or clipped here. 14.11.2 makes a consumer reduce
    /// these boxes to their intersection with the media box, and this crate's
    /// own page reader already does it, so a writer that clipped as well would
    /// be the same rule in two places — and the caller's numbers would no
    /// longer be the numbers in the file, which is the property that makes a
    /// diff against the source document readable.
    pub fn set_crop_box(&mut self, x0: f64, y0: f64, x1: f64, y1: f64) {
        self.crop_box = Some([x0, y0, x1, y1]);
    }

    /// Draws inside a tagged marked-content sequence (14.7.4), recording a
    /// structure element that claims exactly what was drawn.
    ///
    /// `tag` is the structure type and the content stream's tag at once —
    /// `P`, `H1`, `Figure`, `Span`. It is written as a name, so anything
    /// 7.3.5 requires escaping is escaped rather than refused.
    ///
    /// # Why a closure, and why the tree is not described
    ///
    /// The alternative was a pair of `begin`/`end` calls and a separate tree
    /// the caller hands over, naming marked-content ids. That shape lets a
    /// caller name an id that was never written, and lets an id be written
    /// that no element claims — the two defects `Document::structure()`
    /// reports as orphans and unreadable kids. Here neither is expressible:
    /// the element and the sequence are opened by the same call, so the tree
    /// is correct by construction and `finish` has nothing to validate.
    ///
    /// Nesting works, and reading order survives it. A sequence that resumes
    /// after a nested one closes gets a **fresh** id, so an element whose text
    /// continues after its child reads before *and* after the child rather
    /// than all of it afterwards. An empty resumption is dropped rather than
    /// written: a marked sequence with nothing in it is a node the reader
    /// would report and nobody asked for.
    ///
    /// The element reads where it is drawn, whatever orders the others were
    /// given ([`PageBuilder::tagged_keyed`]): inside another, at the place in
    /// that one's text where it is opened; as one of the outermost, after every
    /// one drawn before it, on its page and the pages before.
    ///
    /// Past [`MAX_TAG_DEPTH`] the content is drawn untagged rather than
    /// refused (ruling 2). The reader caps its own walk at the same depth, so
    /// an element written below it is one this engine could not read back.
    ///
    /// A paragraph with a word in it that is set apart, which reads in the middle of it:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_base_font(b"F", b"Helvetica");
    /// # builder.add_base_font(b"Bold", b"Helvetica-Bold");
    /// builder.add_page(200.0, 100.0, |page| {
    ///     page.tagged(b"P", |page| {
    ///         page.text(b"F", 12.0, 20.0, 40.0, "Moor at the ");
    ///         page.tagged(b"Span", |page| page.text(b"Bold", 12.0, 84.0, 40.0, "north"));
    ///         page.text(b"F", 12.0, 116.0, 40.0, " quay.");
    ///     });
    /// });
    /// let editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// let pieces = editor.object_at("/Root/StructTreeRoot/K/0/K/0/K")?;
    /// assert_eq!(pieces.as_array().map(|pieces| pieces.len()), Some(3));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn tagged(&mut self, tag: &[u8], draw: impl FnOnce(&mut PageBuilder)) {
        self.tagged_with(&Tag::new(tag), draw);
    }

    /// The same, for an element the caller can **name**.
    ///
    /// Two calls with one key, on any two pages, are two halves of one
    /// structure element: 14.7.2 Table 323 lets an element's kids name
    /// different pages, which is what a paragraph broken across a page break
    /// is and what a float whose box landed a page from where it reads needs.
    /// `finish` merges them and writes the kids on other pages as `/MCR`
    /// dictionaries carrying their own `/Pg`.
    ///
    /// `order` is where the element reads among its siblings, so a caller whose
    /// orders ascend as its document reads gets a tree that does however the
    /// pages fell. Nothing here checks that they ascend: an order is the
    /// caller's statement about its own document, the way
    /// [`crate::PageBuilder::tagged`]'s nesting already is.
    ///
    /// A paragraph that a page break goes through, by the number it has in the caller's own text:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_base_font(b"F", b"Helvetica");
    /// for (number, line) in
    ///     [(7, "The tide comes in"), (7, "twice a day."), (8, "So does the ferry.")]
    /// {
    ///     builder.add_page(200.0, 100.0, |page| {
    ///         page.tagged_keyed(b"P", number, number, |page| {
    ///             page.text(b"F", 12.0, 20.0, 40.0, line);
    ///         });
    ///     });
    /// }
    /// let editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// let paragraphs = editor.object_at("/Root/StructTreeRoot/K/0/K")?;
    /// assert_eq!(paragraphs.as_array().map(|all| all.len()), Some(2));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn tagged_keyed(
        &mut self,
        tag: &[u8],
        key: u64,
        order: u64,
        draw: impl FnOnce(&mut PageBuilder),
    ) {
        self.tagged_with(&Tag::new(tag).keyed(key, order), draw);
    }

    /// Draws inside the structure element `tag` describes — its type, and
    /// whatever of `/Alt`, `/ActualText`, `/E`, `/Lang` and `/T` it states
    /// (14.9) — recording an element that claims exactly what was drawn.
    ///
    /// The closure form of [`PageBuilder::open_tag`] and
    /// [`PageBuilder::close_tag`], and the one that cannot be misnested: the
    /// element is closed when the closure returns, along with anything the
    /// closure opened with `open_tag` and left open, and a `close_tag` inside
    /// the closure cannot close the closure's own element or anything around
    /// it.
    ///
    /// An element that draws nothing is kept when it says something — see
    /// [`Tag::keep_empty`] — and dropped when it does not, which is what
    /// [`PageBuilder::tagged`] has always done.
    ///
    /// A picture, and what is said to whoever does not see it:
    ///
    /// ```
    /// # use tinker_pdf_cos::{DocumentBuilder, Tag};
    /// # let mut builder = DocumentBuilder::new();
    /// builder.add_page(200.0, 100.0, |page| {
    ///     page.tagged_with(&Tag::new(b"Figure").alt("The harbour at low tide"), |page| {
    ///         page.fill_rect(20.0, 20.0, 160.0, 60.0, 0.6);
    ///     });
    /// });
    /// let file = builder.finish();
    /// let alt = b"/Alt (The harbour at low tide)";
    /// assert!(file.windows(alt.len()).any(|part| part == alt));
    /// ```
    pub fn tagged_with(&mut self, tag: &Tag, draw: impl FnOnce(&mut PageBuilder)) {
        let opened = self.open_tag(tag);
        self.scoped(draw);
        if opened {
            self.close_top();
        } else {
            self.refused_opens = self.refused_opens.saturating_sub(1);
        }
    }

    /// Runs `draw` as a scope for [`PageBuilder::open_tag`] and
    /// [`PageBuilder::close_tag`]: a `close_tag` inside it reaches nothing
    /// opened before it, and whatever it opens and leaves open is closed when
    /// it returns; and so for the layers and the sequences of associated files
    /// it begins and does not end.
    ///
    /// What makes a closure's own marked-content sequence safe to close when
    /// it returns — a `tagged_with` element's or a layer's — because the `EMC`
    /// that closes it closes whichever sequence is innermost.
    fn scoped(&mut self, draw: impl FnOnce(&mut PageBuilder)) {
        let reach = (self.tag_stack.len(), self.refused_opens);
        let floor = std::mem::replace(&mut self.floor, reach);
        let scopes = std::mem::replace(&mut self.scope_floor, self.scopes.len());
        draw(self);
        while self.scopes.len() > self.scope_floor {
            self.end_scope();
        }
        self.close_to_floor();
        self.floor = floor;
        self.scope_floor = scopes;
    }

    /// Closes what [`PageBuilder::open_tag`] opened in the innermost scope and
    /// nothing closed, innermost first. A refused open is always innermost —
    /// nothing can be opened while one is outstanding, because the stack is
    /// still at the cap — so the count is simply put back.
    fn close_to_floor(&mut self) {
        self.refused_opens = self.refused_opens.min(self.floor.1);
        while self.tag_stack.len() > self.floor.0 {
            self.close_top();
        }
    }

    /// Opens the structure element `tag` describes, so that everything drawn
    /// until the matching [`PageBuilder::close_tag`] belongs to it — across
    /// any number of drawing calls, and **across pages**.
    ///
    /// The explicit form of [`PageBuilder::tagged_with`], for a caller whose
    /// drawing is not shaped like a closure: a layout engine that meets the
    /// start of a paragraph in one call and its end several calls later, or
    /// on a later page.
    ///
    /// # Across a page break
    ///
    /// An element still open when its page is handed to
    /// [`DocumentBuilder::push_page`] is closed on that page and **reopened on
    /// the next page begun**, with everything open around it, as the same
    /// element: 14.7.2 Table 323 lets an element's kids name different pages,
    /// and `finish` writes the two halves as one element whose kids on its
    /// second page are `/MCR` dictionaries carrying their own `/Pg`. So a
    /// paragraph opened on page 3 and closed on page 4 is one `/P`. Nothing is
    /// carried to a page begun *before* the push — [`DocumentBuilder::begin_page`]
    /// takes what the last push left, as it takes the resources.
    ///
    /// Returns false, opening nothing, past [`MAX_TAG_DEPTH`] nested elements
    /// — the depth this crate's reader walks to — and what is drawn is then
    /// drawn into the element around it (ruling 2). The matching `close_tag`
    /// is still owed, and closes nothing.
    ///
    /// A layout that is told where a paragraph begins and where it ends, two pages apart:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor, Tag};
    /// # let mut builder = DocumentBuilder::new();
    /// builder.add_page(200.0, 100.0, |page| {
    ///     assert!(page.open_tag(&Tag::new(b"P")));
    ///     page.raw(b"20 40 160 12 re f");
    /// });
    /// builder.add_page(200.0, 100.0, |page| {
    ///     page.raw(b"20 60 160 12 re f"); // Of the same paragraph.
    ///     assert!(page.close_tag());
    ///     assert!(!page.close_tag(), "nothing is open");
    /// });
    /// let editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// let elements = editor.object_at("/Root/StructTreeRoot/K/0/K")?;
    /// assert_eq!(elements.as_array().map(|all| all.len()), Some(1));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn open_tag(&mut self, tag: &Tag) -> bool {
        if self.tag_stack.len() >= MAX_TAG_DEPTH || self.refused_opens > 0 {
            self.refused_opens += 1;
            return false;
        }

        // The parent's sequence closes before the child's opens: 14.7.4.2
        // scopes content to the innermost sequence, and leaving the parent's
        // open would make the child's content belong to both.
        let here = self.tag_stack.last().map(TaggedNode::here);
        if here.is_some() {
            self.close_marked();
        }

        // Associated files where the document may not carry them are dropped
        // here, where a profile's refusal can still be recorded.
        let mut props = tag.boxed_props();
        if let Some(held) = props.as_mut() {
            if !held.files.is_empty() && !self.associated_allowed {
                held.files.clear();
                if self.archival_space.is_some() {
                    self.refusals.push(ArchivalRefusal::AssociatedFile);
                }
            }
        }
        let props = props.filter(|held| **held != ElementProps::default());

        let mcid = self.open_marked(&tag.kind);
        let Numbers { keys, order } = self.numbers;
        let order = match here {
            // One without a key was given no order, and reads where it is
            // drawn. For one of the outermost that is after those of the pages
            // before too, so it is settled where they are all known
            // ([`structure`]).
            Some(here) if tag.key.is_none() => here,
            _ => (order, tag.order),
        };
        let mut node = TaggedNode::new(
            tag.kind.clone(),
            tag.key.map(|key| NodeKey::Caller((keys, key))),
            order,
            props,
            tag.keep,
        );
        // **The element's own first sequence is seeded from `order`**, and
        // that is why no separate "say where this content sits" call is
        // needed: `tagged_keyed` is called once per page, with the position
        // of the first run drawn on *that* page, so a merged element's text
        // already carries where it was written rather than which page it
        // landed on. A `mark_order` method existed here and was deleted
        // when its counted injection fired zero twice, against a fixture
        // written specifically to catch it.
        node.push_kid(TaggedKid::Content { mcid, order });
        self.tag_stack.push(node);
        true
    }

    /// Closes the innermost element [`PageBuilder::open_tag`] opened.
    ///
    /// Returns false, closing nothing, when there is nothing this call may
    /// close: no element open, or only elements opened outside a running
    /// [`PageBuilder::tagged_with`] or [`PageBuilder::optional`] closure this
    /// call is inside, which are not the closure's to close. A close matching
    /// a refused `open_tag` is accepted and closes nothing.
    pub fn close_tag(&mut self) -> bool {
        if self.refused_opens > 0 {
            if self.refused_opens <= self.floor.1 {
                return false;
            }
            self.refused_opens -= 1;
            return true;
        }
        if self.tag_stack.len() <= self.floor.0 {
            return false;
        }
        self.close_top();
        true
    }

    /// Continues the innermost open element in a **fresh** marked-content
    /// sequence that reads at `order`.
    ///
    /// For a caller whose element has something drawn elsewhere reading in
    /// the middle of it: an EPUB paragraph whose picture is drawn before its
    /// text, in painting order, and reads between two of its words. The text
    /// before this call and the text after it become two sequences, and
    /// `finish` sorts the picture's element between them by `order` — which
    /// one sequence spanning both could not express.
    ///
    /// A sequence with nothing drawn in it is taken back as usual, so a call
    /// that splits nothing writes nothing. Returns false, doing nothing, when
    /// no element is open or an open was refused past the depth cap.
    ///
    /// A picture that is drawn first, under the text, and that reads between two of its words:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor, Tag};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_base_font(b"F", b"Helvetica");
    /// builder.add_page(200.0, 100.0, |page| {
    ///     page.tagged_keyed(b"P", 1, 0, |page| {
    ///         page.tagged_with(&Tag::new(b"Figure").alt("an anchor").keyed(2, 1), |page| {
    ///             page.fill_rect(58.0, 38.0, 12.0, 12.0, 0.8);
    ///         });
    ///         page.continue_at(0);
    ///         page.text(b"F", 12.0, 20.0, 40.0, "Look for ");
    ///         assert!(page.continue_at(2));
    ///         page.text(b"F", 12.0, 72.0, 40.0, " on the wall.");
    ///     });
    /// });
    /// let editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// let middle = editor.object_at("/Root/StructTreeRoot/K/0/K/0/K/1")?;
    /// assert!(middle.as_dict().is_some(), "the figure, between two pieces of the text");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn continue_at(&mut self, order: u64) -> bool {
        if self.refused_opens > 0 {
            return false;
        }
        let Some(tag) = self.tag_stack.last().map(|node| node.tag.clone()) else {
            return false;
        };
        self.close_marked();
        let mcid = self.open_marked(&tag);
        let order = (self.numbers.order, order);
        if let Some(node) = self.tag_stack.last_mut() {
            node.push_kid(TaggedKid::Content { mcid, order });
        }
        true
    }

    /// Begins a marked-content sequence that states `text` as what everything
    /// drawn in it stands for, `/Span << /ActualText … >> BDC` (14.9.4): a
    /// reader reads `text` in place of the glyphs, so a line whose glyphs
    /// read otherwise by where they stand reads as `text`. Ended by
    /// [`PageBuilder::end_stated`].
    ///
    /// **The span is no structure element**, and may begin inside one element
    /// and end inside another — a line's first glyph in a paragraph's
    /// sequence and its last in a span of it. Marked content nests (14.6), so
    /// the sequence open when it begins is closed before it and continued
    /// inside it in a fresh one, and so again when it ends: whatever is drawn
    /// in it keeps the elements it is drawn in, each in sequences of its own.
    /// Refused, writing nothing, inside a [`PageBuilder::optional`] or
    /// [`PageBuilder::with_associated_files`] scope, whose sequence this does
    /// not close; its `end_stated` ends nothing. A span still open when the
    /// page is pushed is ended on it.
    ///
    /// Letters that are set far apart, and that read as the word they are:
    ///
    /// ```
    /// # use tinker_pdf_cos::{pages, CosDocument, DocumentBuilder};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_base_font(b"F", b"Helvetica");
    /// builder.add_page(200.0, 100.0, |page| {
    ///     assert!(page.begin_stated("HARBOUR"));
    ///     for (place, letter) in ["H", "A", "R", "B", "O", "U", "R"].iter().enumerate() {
    ///         page.text(b"F", 12.0, 20.0 + 22.0 * place as f64, 40.0, letter);
    ///     }
    ///     assert!(page.end_stated());
    ///     assert!(!page.end_stated(), "none is begun");
    /// });
    /// # let doc = CosDocument::open(builder.finish())?;
    /// # let page = pages::at(&doc, 0).ok_or("no page")?;
    /// # let content = String::from_utf8(pages::content_bytes(&doc, &page))?;
    /// # assert!(content.starts_with("/Span <</ActualText (HARBOUR)>> BDC"), "{content}");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn begin_stated(&mut self, text: &str) -> bool {
        if self.optional_depth > 0 {
            self.stated.push(false);
            return false;
        }
        let open = !self.tag_stack.is_empty();
        if open {
            self.close_marked();
        }
        open_stated(&mut self.content, text, self.version);
        self.stated.push(true);
        if open {
            self.resume_parent();
        }
        true
    }

    /// Ends the innermost span [`PageBuilder::begin_stated`] began, closing
    /// the sequence open inside it and continuing it after. Returns false,
    /// writing nothing, where no span is open or the one open was refused, and
    /// in a layer or a sequence of associated files for one begun outside it,
    /// which is open still when that ends.
    pub fn end_stated(&mut self) -> bool {
        let mut around = self.scopes.iter().rev();
        let around = around.find_map(|scope| scope.written.as_ref());
        if self.stated.len() <= around.map_or(0, |scope| scope.stated) {
            return false;
        }
        if !self.stated.pop().unwrap_or(false) {
            return false;
        }
        let open = !self.tag_stack.is_empty();
        if open {
            self.close_marked();
        }
        self.content.extend_from_slice(b"EMC\n");
        if open {
            self.resume_parent();
        }
        true
    }

    /// Closes the innermost open element and hands it to its parent, or to
    /// the page's roots.
    fn close_top(&mut self) {
        self.close_marked();
        let Some(node) = self.tag_stack.pop() else {
            return;
        };
        if node.is_kept() {
            match self.tag_stack.last_mut() {
                Some(parent) => parent.push_kid(TaggedKid::Element(node)),
                None => self.tag_roots.push(node),
            }
        }
        // Reopen the parent so anything drawn after this child still belongs
        // to it. If nothing is, `close_marked` takes the reopening back.
        self.resume_parent();
    }

    /// Closes every element still open, giving each one that has none a key
    /// so its continuation on the next page merges with it, and says what to
    /// reopen there. See [`PageBuilder::open_tag`].
    fn carry_over(&mut self, next_key: &mut u64) -> (Vec<CarriedTag>, usize) {
        // A layer still open is ended on its page, with what was opened in it.
        self.scope_floor = 0;
        while !self.scopes.is_empty() {
            self.end_scope();
        }
        let mut carried = Vec::with_capacity(self.tag_stack.len());
        for node in &mut self.tag_stack {
            let key = match node.key {
                Some(key) => key,
                None => {
                    let key = NodeKey::Carried(*next_key);
                    *next_key = next_key.saturating_add(1);
                    node.key = Some(key);
                    key
                }
            };
            carried.push(CarriedTag {
                tag: node.tag.clone(),
                key,
                order: node.order,
                reach: node.order,
                props: node.props.clone(),
                keep: node.keep,
            });
        }
        self.floor = (0, 0);
        // From the innermost: each of the others has the one in it by then.
        for tag in carried.iter_mut().rev() {
            if let Some(node) = self.tag_stack.last() {
                tag.reach = node.next_order();
            }
            self.close_top();
        }
        // A span still open is ended on its page, round sequences that are
        // all closed now (`PageBuilder::begin_stated`).
        for written in std::mem::take(&mut self.stated).into_iter().rev() {
            if written {
                self.content.extend_from_slice(b"EMC\n");
            }
        }
        (carried, std::mem::take(&mut self.refused_opens))
    }

    /// Reopens what the previous page carried over, outermost first, and the
    /// innermost one's sequence so what is drawn first belongs to it.
    fn reopen(&mut self, carried: &[CarriedTag], refused: usize) {
        for tag in carried {
            let mut node = TaggedNode::new(
                tag.tag.clone(),
                Some(tag.key),
                tag.order,
                tag.props.clone(),
                tag.keep,
            );
            node.reach.push(tag.reach);
            self.tag_stack.push(node);
        }
        self.refused_opens = refused;
        self.resume_parent();
    }

    /// Opens a fresh marked-content sequence for the innermost open structure
    /// element, if there is one, so what is drawn next belongs to it.
    ///
    /// The one way a sequence is reopened, whether a nested element or an
    /// optional-content scope interrupted it.
    fn resume_parent(&mut self) {
        let Some(tag) = self.tag_stack.last().map(|parent| parent.tag.clone()) else {
            return;
        };
        let mcid = self.open_marked(&tag);
        let Some(parent) = self.tag_stack.last_mut() else {
            return;
        };
        // The resumption reads **after** whatever interrupted it, so it takes
        // an order past its siblings' rather than the parent's own. Without
        // this a paragraph's second half sorts back in front of the span that
        // split it.
        let order = parent.next_order();
        parent.push_kid(TaggedKid::Content { mcid, order });
    }

    /// Associates `file` with this page: the page's `/AF` (ISO 32000-2
    /// 14.13; the Arlington model lists the page among `/AF`'s holders).
    ///
    /// Returns false, adding nothing, where [`DocumentBuilder::associate_file`]
    /// would, and for the same reasons; under a profile that refuses it the
    /// refusal is recorded as [`ArchivalRefusal::AssociatedFile`].
    ///
    /// A page that was scanned, with the picture that came off the scanner:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     CosDocument, DocumentBuilder, DocumentEditor, FileRelationship, NewAssociatedFile,
    /// #     Object,
    /// # };
    /// # let scan = b"II*\0 and the rest of a TIFF".to_vec();
    /// let kind = FileRelationship::Source;
    /// let original = NewAssociatedFile::new("page-1.tif", "image/tiff", kind, scan);
    /// let mut builder = DocumentBuilder::with_version(2, 0);
    /// builder.add_page(200.0, 100.0, |page| assert!(page.associate_file(original)));
    /// let editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// let written = editor.object_at("/Root/Pages/Kids/0/AF/0/AFRelationship")?;
    /// assert_eq!(written, Object::Name(editor.intern(kind.name())));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn associate_file(&mut self, file: NewAssociatedFile) -> bool {
        if !self.associated_allowed {
            if self.archival_space.is_some() {
                self.refusals.push(ArchivalRefusal::AssociatedFile);
            }
            return false;
        }
        if !file.is_writable() {
            return false;
        }
        self.associated.push(file);
        true
    }

    /// Gives this page an output intent of its own — the page's
    /// `/OutputIntents` (ISO 32000-2's PageObject entry, per the Arlington
    /// model), which a reader takes over the catalog's for this page.
    ///
    /// Each call adds one entry, written as a direct dictionary in the
    /// array, the shape of the PDF Association's PDF 2.0 example. A
    /// destination profile is written once however many pages name the same
    /// bytes, so pages that share a condition share its stream.
    ///
    /// Returns false, adding nothing, when:
    ///
    /// - the document declares a version before 2.0, where a page has no
    ///   such entry ([`DocumentBuilder::with_version`]);
    /// - the document is written under an [`ArchivalProfile`], which writes
    ///   the catalog's intent itself and refuses every device colour against
    ///   that one profile — a page naming another would be a combination
    ///   this writer does not check;
    /// - `/S` or the required `/OutputConditionIdentifier` is empty, or a
    ///   destination profile is given with no bytes;
    /// - what it says of a profile elsewhere or of how inks are laid over one
    ///   another cannot be written ([`ProfileReference::is_writable`],
    ///   [`MixingHints::is_writable`]), or its spectral data names an ink
    ///   twice or by no name, or has no bytes for one.
    ///
    /// A cover that is printed on another paper than the pages inside:
    ///
    /// ```
    /// # use tinker_pdf_cos::{DeviceSpace, DocumentBuilder, NewOutputIntent};
    /// # let coated = b"an ICC profile".to_vec();
    /// let intent = NewOutputIntent::new(b"GTS_PDFX", "FOGRA51")
    ///     .registry("https://registry.color.org")
    ///     .profile(coated, DeviceSpace::Cmyk);
    /// let mut builder = DocumentBuilder::with_version(2, 0);
    /// builder.add_page(200.0, 100.0, |cover| assert!(cover.output_intent(intent.clone())));
    /// builder.add_page(200.0, 100.0, |_| {});
    ///
    /// let mut older = DocumentBuilder::new();
    /// older.add_page(200.0, 100.0, |page| assert!(!page.output_intent(intent)));
    /// ```
    pub fn output_intent(&mut self, intent: NewOutputIntent) -> bool {
        if !self.page_intents
            || !intent.has_writable_inks()
            || intent.subtype.is_empty()
            || intent.output_condition_identifier.is_empty()
            || intent
                .destination_profile
                .as_ref()
                .is_some_and(|(bytes, _)| bytes.is_empty())
        {
            return false;
        }
        self.output_intents.push(intent);
        true
    }

    /// Draws inside an optional content group — `/OC /name BDC … EMC`
    /// (8.11.3.2) — so what is drawn shows or hides with the layer
    /// [`DocumentBuilder::add_layer`] returned.
    ///
    /// # Nesting with tagged content
    ///
    /// A layer and a structure element are both marked-content sequences, and
    /// `EMC` closes whichever is innermost. [`PageBuilder::tagged`] keeps the
    /// sequence carrying an element's `/MCID` innermost at all times — it
    /// closes the parent's before a child's opens and reopens it after — and
    /// a layer opened between the two would break that: the parent's `EMC`
    /// would close the layer, and the layer's the parent. So a layer opened
    /// inside an element **splits** the element's sequence around itself: the
    /// open sequence is closed, the layer opened, and a fresh sequence for the
    /// same element opened inside the layer, with the mirror image on the way
    /// out. Every `/MCID` sequence stays innermost, the element claims every
    /// piece in reading order, and the layer contains exactly what the
    /// closure drew. An element opened inside a layer nests inside it with no
    /// splitting at all.
    ///
    /// **The closure is a scope**, as a [`PageBuilder::tagged_with`] closure
    /// is, and for the same reason: the layer's `EMC` closes whatever sequence
    /// is innermost. So a [`PageBuilder::close_tag`] inside it cannot close an
    /// element opened outside it — that would end the element's sequence
    /// inside the layer and leave the layer's own close one `EMC` too many —
    /// and an element [`PageBuilder::open_tag`] opens inside it and leaves
    /// open is closed when it returns, where otherwise the layer's `EMC` would
    /// end the element's sequence and leave everything drawn afterwards
    /// inside the layer.
    ///
    /// A layer whose closure drew nothing writes nothing, for the reason an
    /// empty `tagged` writes nothing.
    ///
    /// What several layers decide about
    /// ([`DocumentBuilder::add_layer_membership`]) is drawn into as a layer is.
    ///
    /// Returns false, drawing **nothing**, for a layer this page cannot name —
    /// one registered after the page was begun, or on another builder — and
    /// past [`crate::limits::MAX_NEST_DEPTH`] nested layers. Nothing rather
    /// than the content unmarked, because content drawn outside the layer its
    /// caller put it in shows when the layer is hidden, and hiding it was the
    /// point.
    ///
    /// A plan with its measurements on a layer of their own:
    ///
    /// ```
    /// # use tinker_pdf_cos::{pages, CosDocument, DocumentBuilder};
    /// let mut builder = DocumentBuilder::new();
    /// # builder.add_base_font(b"F", b"Helvetica");
    /// let measurements = builder.add_layer("Measurements", true).ok_or("no layers")?;
    /// builder.add_page(200.0, 100.0, |page| {
    ///     page.raw(b"20 20 160 60 re S");
    ///     assert!(page.optional(measurements, |page| {
    ///         page.text(b"F", 8.0, 90.0, 10.0, "16 m");
    ///     }));
    /// });
    /// # let doc = CosDocument::open(builder.finish())?;
    /// # let page = pages::at(&doc, 0).ok_or("no page")?;
    /// # let content = String::from_utf8(pages::content_bytes(&doc, &page))?;
    /// # assert_eq!(content.matches("/OC /").count(), 1);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn optional(&mut self, layer: LayerId, draw: impl FnOnce(&mut PageBuilder)) -> bool {
        let began = self.begin_optional(layer);
        if began {
            self.scoped(draw);
        }
        self.end_scope();
        began
    }

    /// Begins to draw inside a layer, until [`PageBuilder::end_optional`]: the
    /// explicit form of [`PageBuilder::optional`], for a caller whose drawing
    /// is not shaped like a closure. What is drawn between the two is written
    /// as a closure's is, byte for byte.
    ///
    /// It is a scope as a closure is: an element opened inside it and left
    /// open is closed when it ends, and one opened outside it cannot be closed
    /// inside it. A layer still open when the page is pushed is ended on it.
    ///
    /// Returns false, writing nothing, where [`PageBuilder::optional`] does.
    /// What is drawn then is in no layer, and shows whatever the layer says.
    /// The matching `end_optional` is still owed, and ends nothing.
    ///
    /// A drawing that comes operator by operator, and says itself where a layer begins:
    ///
    /// ```
    /// # use tinker_pdf_cos::DocumentBuilder;
    /// let mut builder = DocumentBuilder::new();
    /// let notes = builder.add_layer("Notes", true).ok_or("no layers")?;
    /// let drawing = ["20 20 160 60 re S", "begin notes", "30 30 9 9 re f", "end", "0 0 9 9 re f"];
    /// builder.add_page(200.0, 100.0, |page| {
    ///     for line in drawing {
    ///         match line {
    ///             "begin notes" => assert!(page.begin_optional(notes)),
    ///             "end" => assert!(page.end_optional()),
    ///             operators => page.raw(operators.as_bytes()),
    ///         }
    ///     }
    ///     assert!(!page.end_optional(), "none is open");
    /// });
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn begin_optional(&mut self, layer: LayerId) -> bool {
        let resource = layer.resource();
        let is_known =
            layer.builder == self.builder && holds(&self.resources.properties, &resource);
        let has_room = self.optional_depth < crate::limits::MAX_NEST_DEPTH as usize;
        let files = self.marked_files.len();
        let written = (is_known && has_room).then(|| self.write_scope(b"/OC ", &resource, files));
        self.begin_scope(ScopeKind::Layer, written)
    }

    /// Ends the layer [`PageBuilder::begin_optional`] began last.
    ///
    /// Returns false, ending nothing, where that one was refused, where none
    /// is open or a sequence of associated files is open inside it, and in a
    /// closure for one begun outside it.
    pub fn end_optional(&mut self) -> bool {
        self.end_innermost(ScopeKind::Layer)
    }

    /// Everything until the scope ends is inside it, whether it was written or
    /// refused. Returns which.
    fn begin_scope(&mut self, kind: ScopeKind, written: Option<WrittenScope>) -> bool {
        let reach = (self.tag_stack.len(), self.refused_opens);
        let floor = std::mem::replace(&mut self.floor, reach);
        let began = written.is_some();
        self.scopes.push(MarkedScope {
            kind,
            floor,
            written,
        });
        began
    }

    /// Writes `tag resource BDC`, keeping every `/MCID` sequence innermost as
    /// [`PageBuilder::optional`] describes.
    ///
    /// `tag` is the tag already spelled as a name token with its trailing
    /// space (`/OC `, `/AF `); `resource` is escaped on the way out. `files` is
    /// how many lists of associated files there were before.
    fn write_scope(&mut self, tag: &[u8], resource: &[u8], files: usize) -> WrittenScope {
        let tagged = !self.tag_stack.is_empty();
        if tagged {
            self.close_marked();
        }
        let start = self.content.len();
        self.content.extend_from_slice(tag);
        self.resource_name(resource);
        self.content.extend_from_slice(b" BDC\n");
        let opened = self.content.len();
        if tagged {
            self.resume_parent();
        }
        self.optional_depth += 1;
        WrittenScope {
            tagged,
            start,
            opened,
            stated: self.stated.len(),
            files,
        }
    }

    /// Ends the innermost scope if it is of `kind` and the running closure's
    /// own. Returns whether it ended one that was written.
    fn end_innermost(&mut self, kind: ScopeKind) -> bool {
        let own = self.scopes.get(self.scope_floor..);
        let last = own.and_then(<[MarkedScope]>::last);
        last.is_some_and(|scope| scope.kind == kind) && self.end_scope()
    }

    /// Ends the innermost scope, with what was opened in it and is open still,
    /// and writes its `EMC`; or unwrites its `BDC` where nothing was drawn in
    /// it. Returns whether it was written at all.
    fn end_scope(&mut self) -> bool {
        let Some(scope) = self.scopes.pop() else {
            return false;
        };
        self.close_to_floor();
        self.floor = scope.floor;
        let Some(written) = scope.written else {
            return false;
        };
        self.optional_depth -= 1;
        self.stated.truncate(written.stated);
        if written.tagged {
            self.close_marked();
        }
        if self.content.len() == written.opened {
            // Nothing was drawn since the `BDC`, so the bytes from `start`
            // are exactly the ones it wrote; and what a nested scope pushed
            // sits after `files`, and one that drew something made this one
            // draw something, so the list at `files` is this one's own.
            self.content.truncate(written.start);
            self.marked_files.truncate(written.files);
        } else {
            self.content.extend_from_slice(b"EMC\n");
        }
        if written.tagged {
            self.resume_parent();
        }
        true
    }

    /// Draws a marked-content sequence associated with files: `/AF /AFn BDC
    /// … EMC` (ISO 32000-2 14.13.5), whose named property list carries the
    /// files in an `/MCAF` array, as the approved errata amend the clause —
    /// Table 409a: *"An array of one or more file specification dictionaries
    /// (7.11.3, "File specification dictionaries") which denote the
    /// associated files for this marked-content sequence. Each file
    /// specification dictionary in the array shall have an AFRelationship
    /// entry."*
    ///
    /// The property list is a named resource in the page's `/Properties`,
    /// never inline. The errata's NOTE 4 says why — a file specification
    /// names its embedded file stream by indirect reference, which a content
    /// stream cannot write, so *"named property resources are always used"* —
    /// and the clause's last paragraph connects a sequence to files *"only if
    /// the tag is AF and the named property list is defined according to
    /// Table 409a"*. `BDC`, and never `DP` or `MP`, which the clause forbids
    /// with this tag because they mark a point and not a sequence.
    ///
    /// Nesting with tagged content and with layers is
    /// [`PageBuilder::optional`]'s, and so is the closure being a scope: a
    /// structure element open around the call has its sequence split around
    /// this one, every `/MCID` sequence stays innermost, and an element the
    /// closure opens and leaves open is closed when it returns. A sequence
    /// whose closure drew nothing writes nothing, its files included.
    ///
    /// Returns false — and the closure **still runs**, drawing outside any
    /// such sequence, as an element [`Tag::associated_file`] could not give
    /// its file to is still opened — when:
    ///
    /// - the document may not carry associated files, for
    ///   [`DocumentBuilder::associate_file`]'s reasons (under a profile that
    ///   refuses them the refusal is recorded as
    ///   [`ArchivalRefusal::AssociatedFile`]);
    /// - no file is given, or [`NewAssociatedFile::is_writable`] refuses one —
    ///   Table 409a asks for one or more, and a sequence associated with
    ///   fewer files than the caller named is not the one asked for;
    /// - [`crate::limits::MAX_NEST_DEPTH`] layers and associated sequences are
    ///   already open, or the page's `/Properties` would pass
    ///   [`crate::limits::MAX_DICT_ENTRIES`], the most entries this crate's
    ///   reader keeps of one dictionary.
    ///
    /// A chart among the text of a page, with the figures it was drawn from:
    ///
    /// ```
    /// # use tinker_pdf_cos::{
    /// #     pages, CosDocument, DocumentBuilder, FileRelationship, NewAssociatedFile,
    /// # };
    /// let kind = FileRelationship::Data;
    /// let figures =
    ///     NewAssociatedFile::new("tides.csv", "text/csv", kind, b"1,4.2\n2,4.5\n".to_vec());
    /// let mut builder = DocumentBuilder::with_version(2, 0);
    /// builder.add_page(200.0, 100.0, |page| {
    ///     assert!(page.with_associated_files(vec![figures.clone()], |page| {
    ///         page.fill_rect(20.0, 20.0, 20.0, 42.0, 0.4);
    ///         page.fill_rect(50.0, 20.0, 20.0, 45.0, 0.4);
    ///     }));
    /// });
    /// # let doc = CosDocument::open(builder.finish())?;
    /// # let page = pages::at(&doc, 0).ok_or("no page")?;
    /// # assert!(pages::content_bytes(&doc, &page).starts_with(b"/AF /AF0 BDC"));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn with_associated_files(
        &mut self,
        files: Vec<NewAssociatedFile>,
        draw: impl FnOnce(&mut PageBuilder),
    ) -> bool {
        let began = self.begin_associated_files(files);
        self.scoped(draw);
        self.end_scope();
        began
    }

    /// Begins a marked-content sequence associated with `files`, until
    /// [`PageBuilder::end_associated_files`]: the explicit form of
    /// [`PageBuilder::with_associated_files`], and a scope as
    /// [`PageBuilder::begin_optional`]'s is.
    ///
    /// Returns false, writing nothing, where that writes nothing. What is
    /// drawn then is drawn without the files. The matching
    /// `end_associated_files` is still owed, and ends nothing.
    ///
    /// A chart whose bars are drawn as they are worked out:
    ///
    /// ```
    /// # use tinker_pdf_cos::{DocumentBuilder, FileRelationship, NewAssociatedFile};
    /// # let figures = |data: Vec<u8>| {
    /// #     NewAssociatedFile::new("tides.csv", "text/csv", FileRelationship::Data, data)
    /// # };
    /// let heights = [42.0, 45.0, 39.0];
    /// let mut builder = DocumentBuilder::with_version(2, 0);
    /// builder.add_page(200.0, 100.0, |page| {
    ///     assert!(page.begin_associated_files(vec![figures(b"42,45,39".to_vec())]));
    ///     for (place, height) in heights.iter().enumerate() {
    ///         page.fill_rect(20.0 + 30.0 * place as f64, 20.0, 20.0, *height, 0.4);
    ///     }
    ///     assert!(page.end_associated_files());
    ///     assert!(!page.end_associated_files(), "none is begun");
    /// });
    /// ```
    pub fn begin_associated_files(&mut self, files: Vec<NewAssociatedFile>) -> bool {
        if !self.associated_allowed {
            if self.archival_space.is_some() {
                self.refusals.push(ArchivalRefusal::AssociatedFile);
            }
            return self.begin_scope(ScopeKind::Files, None);
        }
        let properties = self.resources.properties.len() + self.marked_files.len();
        if files.is_empty()
            || files.len() > crate::limits::MAX_ARRAY_LEN
            || !files.iter().all(NewAssociatedFile::is_writable)
            || self.optional_depth >= crate::limits::MAX_NEST_DEPTH as usize
            || properties >= crate::limits::MAX_DICT_ENTRIES
        {
            return self.begin_scope(ScopeKind::Files, None);
        }
        // Named and listed before anything is drawn in it: a sequence begun
        // inside is then named after this one and counted against
        // `/Properties` with it. Named from `marked_files.len()` once this one
        // had ended, a nested sequence took the same name as the one around
        // it, the outer's list overwrote the inner's at `finish`, and the
        // inner's files were written with nothing naming them. A sequence that
        // drew nothing is taken out again and its number left unused.
        let resource = format!("AF{}", self.next_marked_file).into_bytes();
        self.next_marked_file += 1;
        let at = self.marked_files.len();
        self.marked_files.push((resource.clone(), files));
        let written = self.write_scope(b"/AF ", &resource, at);
        self.begin_scope(ScopeKind::Files, Some(written))
    }

    /// Ends the sequence [`PageBuilder::begin_associated_files`] began last,
    /// as [`PageBuilder::end_optional`] ends a layer.
    pub fn end_associated_files(&mut self) -> bool {
        self.end_innermost(ScopeKind::Files)
    }

    /// Writes a resource name into the content stream as a name token.
    ///
    /// **Every name an operator here takes goes through this**, and through
    /// the same escaper the writer uses for dictionary keys. 7.3.5 makes a
    /// delimiter, white space, `#` and any byte outside `!`..`~` a `#xx`
    /// escape; written raw, `/Fm B Do` is the name `/Fm` and an operand `B`,
    /// so the page names a resource its `/Resources` does not carry and draws
    /// nothing — while the dictionary, which was always escaped, holds the
    /// resource under the whole name. One escaper for both sides is what
    /// makes the name a page uses and the name it registered the same bytes.
    fn resource_name(&mut self, resource: &[u8]) {
        crate::write::write_name(&mut self.content, resource);
    }

    /// Writes `/Tag <</MCID n>> BDC` and returns the id it handed out.
    fn open_marked(&mut self, tag: &[u8]) -> u32 {
        let mcid = self.next_mcid;
        self.next_mcid += 1;
        self.opened = Some(self.content.len());
        crate::write::write_name(&mut self.content, tag);
        self.content
            .extend_from_slice(format!(" <</MCID {mcid}>> BDC\n").as_bytes());
        self.opened_end = self.content.len();
        mcid
    }

    /// Writes `EMC`, or unwrites the `BDC` when nothing was drawn since it.
    ///
    /// The empty case is not hypothetical: it is what a resumption after the
    /// last nested child always is. Writing it would leave a marked sequence
    /// with no content, which `Document::structure` reports as a node, so the
    /// bytes are taken back and the id handed back with them.
    ///
    /// Taking bytes back is safe because [`Self::open_marked`] only appends
    /// and `opened_end` is the length immediately after it: a content length
    /// still equal to it means nothing has been written since, and the bytes
    /// from `opened` onwards are exactly the ones it wrote. Handing the id
    /// back is safe for the same reason — a nested `tagged` would have moved
    /// the length, so the id being dropped is always the last one issued.
    fn close_marked(&mut self) {
        let Some(at) = self.opened.take() else {
            self.content.extend_from_slice(b"EMC\n");
            return;
        };
        if self.content.len() != self.opened_end {
            self.content.extend_from_slice(b"EMC\n");
            return;
        }
        self.content.truncate(at);
        self.next_mcid -= 1;
        // The kid that named this id, which is not always the last one: a
        // link annotation associated while the sequence was open sits after
        // it, and popping that instead would leave the element claiming an id
        // this page no longer has and dropping the annotation's `/OBJR`.
        let mcid = self.next_mcid;
        if let Some(node) = self.tag_stack.last_mut() {
            if let Some(at) = node
                .kids
                .iter()
                .rposition(|kid| matches!(kid, TaggedKid::Content { mcid: m, .. } if *m == mcid))
            {
                node.remove_kid(at);
            }
        }
    }

    /// Sets `/BleedBox` (14.11.2), in the same coordinates as
    /// [`PageBuilder::set_crop_box`].
    pub fn set_bleed_box(&mut self, x0: f64, y0: f64, x1: f64, y1: f64) {
        self.bleed_box = Some([x0, y0, x1, y1]);
    }

    /// Sets `/TrimBox` (14.11.2), what is left of the page once it is cut, in the
    /// same coordinates as [`PageBuilder::set_crop_box`].
    ///
    /// A card to be cut out of a larger sheet, whose colour goes nine units over the edge, and of
    /// which a viewer shows no more than is left:
    ///
    /// ```
    /// # use tinker_pdf_cos::{pages, CosDocument, DocumentBuilder};
    /// # let mut builder = DocumentBuilder::new();
    /// builder.add_page(240.0, 140.0, |page| {
    ///     page.set_trim_box(20.0, 20.0, 220.0, 120.0);
    ///     page.set_bleed_box(11.0, 11.0, 229.0, 129.0);
    ///     page.set_crop_box(20.0, 20.0, 220.0, 120.0);
    ///     page.fill_rect(11.0, 11.0, 218.0, 118.0, 0.9);
    /// });
    /// let doc = CosDocument::open(builder.finish())?;
    /// let page = pages::at(&doc, 0).ok_or("no page")?;
    /// assert_eq!((page.trim_box.width(), page.bleed_box.width()), (200.0, 218.0));
    /// assert_eq!(page.size(), (200.0, 100.0));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn set_trim_box(&mut self, x0: f64, y0: f64, x1: f64, y1: f64) {
        self.trim_box = Some([x0, y0, x1, y1]);
    }

    /// Writes text at a position, in points from the bottom-left.
    ///
    /// `font` names a font registered with [`DocumentBuilder::add_base_font`].
    ///
    /// Two lines, the second fifteen points below the first:
    ///
    /// ```
    /// # use tinker_pdf_cos::{pages, CosDocument};
    /// use tinker_pdf_cos::DocumentBuilder;
    ///
    /// let mut builder = DocumentBuilder::new();
    /// builder.add_base_font(b"Text", b"Times-Roman");
    /// builder.add_page(200.0, 100.0, |page| {
    ///     for (line, words) in ["The ferry leaves", "from the north quay."].iter().enumerate() {
    ///         page.text(b"Text", 12.0, 20.0, 60.0 - 15.0 * line as f64, words);
    ///     }
    /// });
    /// let doc = CosDocument::open(builder.finish())?;
    /// let page = pages::at(&doc, 0).ok_or("no page")?;
    /// let content = String::from_utf8(pages::content_bytes(&doc, &page))?;
    /// assert!(content.contains("20 45 Td (from the north quay.) Tj"));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn text(&mut self, font: &[u8], size: f64, x: f64, y: f64, text: &str) {
        // Recorded so `finish` can subset an embedded font to what the
        // document actually draws: each of the builder's own calls records
        // what it writes, and what `raw` writes is read as the page is pushed.
        self.used
            .entry(font.to_vec())
            .or_default()
            .extend(text.chars());

        self.content.extend_from_slice(b"BT ");
        self.resource_name(font);
        self.content
            .extend_from_slice(format!(" {size} Tf {x} {y} Td (").as_bytes());

        // 7.3.4.2: the three characters that must be escaped in a literal.
        for byte in text.bytes() {
            if matches!(byte, b'(' | b')' | b'\\') {
                self.content.push(b'\\');
            }
            self.content.push(byte);
        }
        self.content.extend_from_slice(b") Tj ET\n");
    }

    /// Writes text the caller has already encoded, with a character and a word
    /// spacing (9.3.2, 9.3.3).
    ///
    /// [`PageBuilder::text`] takes a `&str` and writes its **UTF-8 bytes**,
    /// which is right for a font whose encoding agrees with ASCII and wrong
    /// the moment one character does not: `é` in a `WinAnsiEncoding` font is
    /// one byte and `text` would write two. So a caller that chose its own
    /// codes — see [`DocumentBuilder::add_named_font`] — passes them here, and
    /// says separately which characters they stand for so that an embedded
    /// program is still subset to what the page drew.
    ///
    /// `characters` is recorded and not written; `codes` is written and not
    /// interpreted. A caller that passes a `characters` its `codes` do not
    /// spell gets a document whose subset is wrong, which is why they are two
    /// parameters rather than one derived from the other.
    ///
    /// A word with a letter that ASCII has not, by its code in `WinAnsiEncoding`, set wide:
    ///
    /// ```
    /// # use tinker_pdf_cos::DocumentBuilder;
    /// # let mut builder = DocumentBuilder::new();
    /// builder.add_base_font(b"F", b"Helvetica");
    /// builder.add_page(200.0, 100.0, |page| {
    ///     let (letters, words) = (1.5, 0.0);
    ///     page.encoded_text(b"F", 12.0, 20.0, 40.0, (letters, words), b"Caf\xe9", "Café");
    /// });
    /// # let file = builder.finish();
    /// # assert!(file.windows(6).any(|part| part == b"1.5 Tc"));
    /// ```
    #[allow(clippy::too_many_arguments)]
    pub fn encoded_text(
        &mut self,
        font: &[u8],
        size: f64,
        x: f64,
        y: f64,
        spacing: (f64, f64),
        codes: &[u8],
        characters: &str,
    ) {
        self.used
            .entry(font.to_vec())
            .or_default()
            .extend(characters.chars());

        let (character_spacing, word_spacing) = spacing;
        self.content.extend_from_slice(b"BT ");
        self.resource_name(font);
        self.content.extend_from_slice(
            format!(" {size} Tf {character_spacing} Tc {word_spacing} Tw {x} {y} Td (").as_bytes(),
        );
        literal_codes(&mut self.content, codes);
        self.content.extend_from_slice(b") Tj ET\n");
    }

    /// Writes several pieces of text on one baseline, each in its own font
    /// and at its own position, as **one** text object (9.4).
    ///
    /// [`PageBuilder::encoded_text`] and [`PageBuilder::glyphs`] each write a
    /// text object of their own, one string from one position, and let the
    /// font's advances and `Tc` place every glyph after the first. That
    /// cannot state a position for one glyph in the middle of a run — a mark
    /// drawn back over the letter before it — and two text objects in a row
    /// are not one line to a reader that finds lines in a content stream:
    /// the end of a text object puts the pen down, and this crate's own
    /// `tinker-pdf-content` resumes a line after one only where the next
    /// glyph starts within half an em of where the last glyph ended. A mark
    /// drawn inside its letter ended short of where the next glyph started,
    /// by every `letter-spacing` in between, and a word set wide enough came
    /// back a line a letter. Here the pieces are moved between with `Td`
    /// inside one `BT`/`ET` pair, so nothing between them ends a text object.
    ///
    /// `size` is every piece's, `y` the baseline, in points from the bottom;
    /// `spacing` is the character and the word spacing, written once as
    /// [`PageBuilder::encoded_text`] writes them. A composite font's piece is
    /// drawn with a word spacing of zero, as [`PageBuilder::glyphs`]'s callers
    /// arrange: 9.3.3 applies `Tw` to a single-byte code 32 only, and a
    /// reader that applied it to a two-byte one would move every glyph after
    /// a glyph whose index is 32. So is a [`PieceText::UnspacedCodes`] piece,
    /// whose code 32 is a character and not a word space, and which 9.3.3
    /// would move by `Tw` all the same; `Tw` is written again before the next
    /// piece that takes the word spacing, so each piece is spaced as its own
    /// font's codes say. A word spacing that is a zero already is written as
    /// given, of either sign, so a caller that sets none gets the bytes it got
    /// before that variant existed.
    ///
    /// Each piece's characters or glyphs are recorded exactly as the
    /// single-piece writers record them, so subsetting, `/W` and `/ToUnicode`
    /// see what the page drew.
    ///
    /// A piece of glyphs whose font is not a registered composite font is
    /// not drawn — the refusal [`PageBuilder::glyphs`] makes of its whole
    /// run, made here of that piece alone, so the rest of the line is still
    /// drawn where it was placed (ruling 2). Returns whether every piece was
    /// drawn: false for any piece left out so, and — having written nothing
    /// — for no pieces, for a size, a spacing or a position that is not a
    /// finite number, and for two pieces drawn one after the other whose
    /// distance apart is not one (two positions of opposite sign past half
    /// of `f64::MAX`), since the move between them is written as that
    /// distance.
    pub fn text_pieces(
        &mut self,
        size: f64,
        y: f64,
        spacing: (f64, f64),
        pieces: &[TextPiece<'_>],
    ) -> bool {
        self.text_pieces_stated(size, y, spacing, pieces, &[])
    }

    /// [`PageBuilder::text_pieces`], each piece `stated` names, by its place
    /// among `pieces`, drawn inside `/Span <</ActualText …>> BDC … EMC` in
    /// the one text object (14.9.4), its text a text string of the version
    /// this document declares: what a reader reads for the piece in place of
    /// what its codes or glyphs give back. With none this is `text_pieces`,
    /// byte for byte.
    ///
    /// An abbreviation that is read out in full, in the middle of its line:
    ///
    /// ```
    /// # use tinker_pdf_cos::{DocumentBuilder, PieceText, TextPiece};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_base_font(b"F", b"Helvetica");
    /// let piece = |x, codes: &'static [u8], characters| TextPiece {
    ///     font: b"F",
    ///     x,
    ///     text: PieceText::Codes { codes, characters },
    /// };
    /// let line = [piece(20.0, b"at ", "at "), piece(33.0, b"12 kn", "12 kn")];
    /// builder.add_page(200.0, 100.0, |page| {
    ///     let stated = [(1, "twelve knots")];
    ///     assert!(page.text_pieces_stated(12.0, 40.0, (0.0, 0.0), &line, &stated));
    ///     assert!(page.text_pieces(12.0, 20.0, (0.0, 0.0), &line), "and as it stands");
    /// });
    /// # let file = builder.finish();
    /// # assert!(file.windows(26).any(|part| part == b"/ActualText (twelve knots)"));
    /// ```
    pub fn text_pieces_stated(
        &mut self,
        size: f64,
        y: f64,
        spacing: (f64, f64),
        pieces: &[TextPiece<'_>],
        stated: &[(usize, &str)],
    ) -> bool {
        let (character_spacing, word_spacing) = spacing;
        if ![size, y, character_spacing, word_spacing]
            .iter()
            .chain(pieces.iter().map(|piece| &piece.x))
            .all(|value| value.is_finite())
        {
            return false;
        }
        let drawable: Vec<(usize, &TextPiece<'_>)> = pieces
            .iter()
            .enumerate()
            .filter(|(_, piece)| match piece.text {
                PieceText::Codes { .. } | PieceText::UnspacedCodes { .. } => true,
                PieceText::Glyphs(_) => self.composite.contains_key(piece.font),
            })
            .collect();
        if drawable.is_empty() {
            return false;
        }
        // Each move is written as the difference of two drawn pieces'
        // positions, and two finite positions of opposite sign past half of
        // `f64::MAX` differ by an infinity, which 7.3.3 has no spelling for
        // (`inf 0 Td`): refused as a position that is not finite is.
        if drawable
            .windows(2)
            .any(|pair| matches!(pair, [(_, from), (_, to)] if !(to.x - from.x).is_finite()))
        {
            return false;
        }

        self.content.extend_from_slice(b"BT");
        let mut font: Option<&[u8]> = None;
        let mut spaced: Option<f64> = None;
        let mut at: Option<f64> = None;
        for &(place, piece) in &drawable {
            let states = stated
                .iter()
                .find(|(stated_place, _)| *stated_place == place)
                .map(|(_, text)| *text);
            if let Some(text) = states {
                self.content.extend_from_slice(b"\n/Span <</ActualText ");
                crate::write::write_string(
                    &mut self.content,
                    &encode_text_string(text, self.version),
                );
                self.content.extend_from_slice(b">> BDC\n");
            }
            if font != Some(piece.font) {
                self.content.push(b' ');
                self.resource_name(piece.font);
                self.content
                    .extend_from_slice(format!(" {size} Tf").as_bytes());
                font = Some(piece.font);
            }
            if at.is_none() {
                self.content
                    .extend_from_slice(format!(" {character_spacing} Tc").as_bytes());
            }
            let words = match piece.text {
                PieceText::Codes { .. } => word_spacing,
                PieceText::Glyphs(_) => 0.0,
                // A zero of either sign as given, so that a document that sets
                // no word spacing is written as before.
                PieceText::UnspacedCodes { .. } if word_spacing == 0.0 => word_spacing,
                PieceText::UnspacedCodes { .. } => 0.0,
            };
            if spaced != Some(words) {
                self.content
                    .extend_from_slice(format!(" {words} Tw").as_bytes());
                spaced = Some(words);
            }
            // 9.4.2: `Td` moves from the start of the current line, which is
            // where the last `Td` put it, not from where the last glyph left
            // the pen — so the move is from piece to piece.
            match at {
                None => self
                    .content
                    .extend_from_slice(format!(" {} {y} Td", piece.x).as_bytes()),
                Some(from) => self
                    .content
                    .extend_from_slice(format!(" {} 0 Td", piece.x - from).as_bytes()),
            }
            at = Some(piece.x);
            match piece.text {
                PieceText::Codes { codes, characters }
                | PieceText::UnspacedCodes { codes, characters } => {
                    self.used
                        .entry(piece.font.to_vec())
                        .or_default()
                        .extend(characters.chars());
                    self.content.extend_from_slice(b" (");
                    literal_codes(&mut self.content, codes);
                    self.content.extend_from_slice(b") Tj");
                }
                PieceText::Glyphs(glyphs) => {
                    // Each piece kept above names a composite font.
                    let Some(composite) = self.composite.get(piece.font) else {
                        continue;
                    };
                    let hex = composite.codes.hex(glyphs.iter().map(|glyph| glyph.id));
                    let mapping = self.drawn.entry(composite.font).or_default();
                    for glyph in glyphs {
                        let text = mapping.entry(glyph.id).or_default();
                        if text.is_empty() && !glyph.text.is_empty() {
                            *text = glyph.text.to_string();
                        }
                    }
                    self.content.extend_from_slice(b" <");
                    self.content.extend_from_slice(hex.as_bytes());
                    self.content.extend_from_slice(b"> Tj");
                }
            }
            if states.is_some() {
                self.content.extend_from_slice(b"\nEMC\n");
            }
        }
        self.content.extend_from_slice(b" ET\n");
        drawable.len() == pieces.len()
    }

    /// Fills a rectangle in device grey, from black (0) to white (1).
    pub fn fill_rect(&mut self, x: f64, y: f64, w: f64, h: f64, grey: f64) {
        let grey = grey.clamp(0.0, 1.0);
        self.content
            .extend_from_slice(format!("{grey} g {x} {y} {w} {h} re f\n").as_bytes());
    }

    /// Draws a registered image, or a placed page
    /// ([`DocumentBuilder::add_placed_page`]), into the given rectangle.
    ///
    /// 8.9.5.2: an image occupies the unit square, so placing it is entirely
    /// a matter of the transform — which is what this writes. A placed page is
    /// as large as its own document shows it, and is scaled from that. An image
    /// the document was told the orientation of
    /// ([`DocumentBuilder::orient_image`]) fills the rectangle as it is shown.
    ///
    /// A picture as wide as its column, and as high as that makes it:
    ///
    /// ```
    /// # use tinker_pdf_cos::{DocumentBuilder, PictureFile};
    /// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/picture.png");
    /// # let bytes = std::fs::read(path)?;
    /// let picture = PictureFile::read(&bytes)?.picture(0)?;
    /// let (across, down) = picture.size();
    /// let width = 160.0;
    /// let height = width * f64::from(down) / f64::from(across);
    /// let mut builder = DocumentBuilder::new();
    /// assert!(builder.add_image(b"Photo", &picture.image()));
    /// builder.add_page(200.0, 200.0, |page| {
    ///     page.image(b"Photo", 20.0, 180.0 - height, width, height);
    /// });
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn image(&mut self, resource: &[u8], x: f64, y: f64, w: f64, h: f64) {
        let [a, b, c, d, e, f] = self.resources.placing(resource, [x, y, w, h]);
        self.content
            .extend_from_slice(format!("q {a} {b} {c} {d} {e} {f} cm ").as_bytes());
        self.resource_name(resource);
        self.content.extend_from_slice(b" Do Q\n");
    }

    /// Sets the non-stroking colour, as red, green and blue from zero to one.
    ///
    /// **Refused** when the document is written under an [`ArchivalProfile`]
    /// whose destination profile is not an RGB one: ISO 19005-1 6.2.3.3 admits
    /// `DeviceRGB` only where the output intent says what an RGB triple means,
    /// and painting one under a CMYK intent is a colour nobody can reproduce.
    /// Returns whether the operator was written.
    pub fn set_fill_rgb(&mut self, r: f64, g: f64, b: f64) -> bool {
        if self.refuses_device_space(DeviceSpace::Rgb) {
            return false;
        }
        let c = |v: f64| v.clamp(0.0, 1.0);
        self.content
            .extend_from_slice(format!("{} {} {} rg\n", c(r), c(g), c(b)).as_bytes());
        true
    }

    /// Sets the non-stroking colour in a registered `/ICCBased` space:
    /// `/Name cs c1 … cn scn` (8.6.5.5, Table 74).
    ///
    /// The space must already have been registered with
    /// [`DocumentBuilder::add_icc_color_space`] under this page's document, and
    /// `components` are the channel values in that profile's own space, each
    /// clamped to `[0, 1]`.
    ///
    /// **The operand count comes from the space, not from the caller.**
    /// 8.6.5.5's `/N` says how many operands `scn` takes, so a caller handing
    /// over four values for a three-channel profile has them truncated here,
    /// and one handing over two has them padded with zero — rather than a
    /// reader being left to guess at a content stream whose arity disagrees
    /// with its space. This is the guarantee the XPS painter has been making
    /// privately since `ContextColor` landed; it belongs to every caller.
    ///
    /// Returns false for a name no `/ICCBased` space was registered under,
    /// which is the one case where writing anything at all would name a
    /// resource the page does not carry.
    ///
    /// A box in the inks of one press, whatever a reader's screen makes of them, and its edge in
    /// black alone:
    ///
    /// ```
    /// # use tinker_pdf_cos::{pages, CosDocument, DocumentBuilder};
    /// # let profile = b"an ICC profile";
    /// let mut builder = DocumentBuilder::new();
    /// assert!(builder.add_icc_color_space(b"Press", profile, 4));
    /// builder.add_page(200.0, 100.0, |page| {
    ///     assert!(page.set_fill_icc(b"Press", &[0.0, 0.8, 0.9, 0.1]));
    ///     assert!(page.set_stroke_icc(b"Press", &[0.0, 0.0, 0.0, 1.0]));
    ///     page.raw(b"20 20 160 60 re B");
    ///     assert!(!page.set_fill_icc(b"Screen", &[1.0, 0.0, 0.0]), "there is none");
    /// });
    /// # let doc = CosDocument::open(builder.finish())?;
    /// # let page = pages::at(&doc, 0).ok_or("no page")?;
    /// # let content = String::from_utf8(pages::content_bytes(&doc, &page))?;
    /// # assert!(content.contains("/Press cs\n0 0.8 0.9 0.1 scn"), "{content}");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn set_fill_icc(&mut self, resource: &[u8], components: &[f64]) -> bool {
        self.set_icc(resource, components, false)
    }

    /// The same for the **stroking** colour, which Table 74 spells in capitals.
    pub fn set_stroke_icc(&mut self, resource: &[u8], components: &[f64]) -> bool {
        self.set_icc(resource, components, true)
    }

    /// Both of the above. `stroking` picks Table 74's case.
    fn set_icc(&mut self, resource: &[u8], components: &[f64], stroking: bool) -> bool {
        let Some(channels) = self.resources.icc_channels.get(resource).copied() else {
            return false;
        };
        self.resource_name(resource);
        self.content
            .extend_from_slice(if stroking { b" CS\n" } else { b" cs\n" });
        for at in 0..usize::from(channels) {
            let value = components.get(at).copied().unwrap_or(0.0).clamp(0.0, 1.0);
            self.content
                .extend_from_slice(format!("{value} ").as_bytes());
        }
        self.content
            .extend_from_slice(if stroking { b"SCN\n" } else { b"scn\n" });
        true
    }

    /// Sets the non-stroking colour in a registered CIE-based space:
    /// `/Name cs c1 … cn sc` (8.6.8, Table 74).
    ///
    /// The space must have been registered with
    /// [`DocumentBuilder::add_cie_color_space`]. **The operand count and the
    /// ranges come from the space**, as they do for
    /// [`PageBuilder::set_fill_icc`]: one component for `/CalGray`, three for
    /// `/CalRGB` and `/Lab`, extra values dropped and missing ones written as
    /// zero, which is black in all three. Each is clamped to the space's own
    /// range — 0 to 1 for `/CalGray` and `/CalRGB` (8.6.5.2, 8.6.5.3), and
    /// for `/Lab` (8.6.5.4) `L*` to 0..100 and `a*` and `b*` to the space's
    /// `/Range`, which is what a `/Lab` colour's components are and why they
    /// cannot share the 0..1 clamp every other setter applies.
    ///
    /// Returns false for a name no CIE-based space was registered under.
    ///
    /// A swatch of a colour that was measured, and a line round it in one that no screen shows:
    ///
    /// ```
    /// # use tinker_pdf_cos::{pages, CieSpace, CosDocument, DocumentBuilder};
    /// let range = [-128.0, 127.0, -128.0, 127.0];
    /// let lab = CieSpace::Lab { white: [0.9642, 1.0, 0.8249], black: [0.0; 3], range };
    /// let mut builder = DocumentBuilder::new();
    /// builder.add_cie_color_space(b"Lab", &lab);
    /// builder.add_page(200.0, 100.0, |page| {
    ///     assert!(page.set_fill_cie(b"Lab", &[52.0, 48.0, 31.0]));
    ///     assert!(page.set_stroke_cie(b"Lab", &[60.0, 300.0, 0.0])); // As far as the range goes.
    ///     page.raw(b"20 20 160 60 re B");
    /// });
    /// # let doc = CosDocument::open(builder.finish())?;
    /// # let page = pages::at(&doc, 0).ok_or("no page")?;
    /// # let content = String::from_utf8(pages::content_bytes(&doc, &page))?;
    /// # assert!(content.contains("/Lab CS\n60 127 0 SC"), "{content}");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn set_fill_cie(&mut self, resource: &[u8], components: &[f64]) -> bool {
        self.set_cie(resource, components, false)
    }

    /// The same for the **stroking** colour: `CS` and `SC`.
    pub fn set_stroke_cie(&mut self, resource: &[u8], components: &[f64]) -> bool {
        self.set_cie(resource, components, true)
    }

    /// Both of the above. `stroking` picks Table 74's case.
    fn set_cie(&mut self, resource: &[u8], components: &[f64], stroking: bool) -> bool {
        let Some(space) = self.resources.cie.get(resource).copied() else {
            return false;
        };
        self.resource_name(resource);
        self.content
            .extend_from_slice(if stroking { b" CS\n" } else { b" cs\n" });
        for value in space.clamp(components) {
            self.content
                .extend_from_slice(format!("{value} ").as_bytes());
        }
        self.content
            .extend_from_slice(if stroking { b"SC\n" } else { b"sc\n" });
        true
    }

    /// Sets the non-stroking colour in a registered `/Separation` or
    /// `/DeviceN` space: `/Name cs t1 … tn scn` (8.6.8, Table 74).
    ///
    /// The space must have been registered with
    /// [`DocumentBuilder::add_separation_color_space`] or
    /// [`DocumentBuilder::add_device_n_color_space`]. `tints` are the colorants'
    /// tints in the order the space names them, each clamped to `[0, 1]`
    /// (8.6.6.4: zero is no ink, one is the ink at full strength).
    ///
    /// **The operand count comes from the space**, as it does for
    /// [`PageBuilder::set_fill_icc`] and for the same reason: a `/Separation`
    /// takes one tint and a `/DeviceN` one per colorant, so extra values are
    /// dropped and missing ones written as zero — no ink — rather than left
    /// for a reader to guess about.
    ///
    /// Returns false for a name no such space was registered under.
    ///
    /// A label in an ink of its own, pale within and full round the edge:
    ///
    /// ```
    /// # use tinker_pdf_cos::{DeviceSpace, DocumentBuilder, Function};
    /// let gold = Function::Exponential {
    ///     domain: [0.0, 1.0],
    ///     c0: vec![0.0; 4],
    ///     c1: vec![0.0, 0.2, 0.7, 0.3],
    ///     n: 1.0,
    /// };
    /// let mut builder = DocumentBuilder::new();
    /// builder.add_separation_color_space(b"Gold", b"Gold 871", DeviceSpace::Cmyk, &gold);
    /// builder.add_page(200.0, 100.0, |page| {
    ///     assert!(page.set_fill_tint(b"Gold", &[0.2]));
    ///     assert!(page.set_stroke_tint(b"Gold", &[1.0]));
    ///     page.raw(b"20 20 160 60 re B");
    ///     assert!(!page.set_fill_tint(b"Silver", &[1.0]), "there is none");
    /// });
    /// ```
    pub fn set_fill_tint(&mut self, resource: &[u8], tints: &[f64]) -> bool {
        self.set_tint(resource, tints, false)
    }

    /// The same for the **stroking** colour: `CS` and `SCN`.
    pub fn set_stroke_tint(&mut self, resource: &[u8], tints: &[f64]) -> bool {
        self.set_tint(resource, tints, true)
    }

    /// Both of the above. `stroking` picks Table 74's case.
    fn set_tint(&mut self, resource: &[u8], tints: &[f64], stroking: bool) -> bool {
        let Some(count) = self.resources.tints.get(resource).copied() else {
            return false;
        };
        self.resource_name(resource);
        self.content
            .extend_from_slice(if stroking { b" CS\n" } else { b" cs\n" });
        for at in 0..count {
            let value = tints.get(at).copied().unwrap_or(0.0);
            // A NaN clamps to NaN, which is not a PDF number: it is no ink.
            let value = if value.is_nan() {
                0.0
            } else {
                value.clamp(0.0, 1.0)
            };
            self.content
                .extend_from_slice(format!("{value} ").as_bytes());
        }
        self.content
            .extend_from_slice(if stroking { b"SCN\n" } else { b"scn\n" });
        true
    }

    /// Whether the profile in force refuses this device space, recording the
    /// refusal if it does.
    fn refuses_device_space(&mut self, space: DeviceSpace) -> bool {
        let Some(destination) = self.archival_space else {
            return false;
        };
        // The same reading the validator's 6.2.3.3 rule makes: grey is a value
        // on the neutral axis of whatever device the intent names.
        if space == DeviceSpace::Gray || space == destination {
            return false;
        }
        self.refusals.push(ArchivalRefusal::DeviceColour { space });
        true
    }

    /// Sets the **stroking** colour, as red, green and blue from zero to one.
    ///
    /// `RG`, not `rg`. The two are different parameters of the graphics state
    /// and always have been; only this writer conflated them, by having one.
    /// Refused under a profile on the same terms as
    /// [`PageBuilder::set_fill_rgb`], and for the same clause.
    ///
    /// A red line round a grey box:
    ///
    /// ```
    /// # use tinker_pdf_cos::{pages, CosDocument, DocumentBuilder};
    /// # let mut builder = DocumentBuilder::new();
    /// builder.add_page(200.0, 100.0, |page| {
    ///     assert!(page.set_fill_rgb(0.9, 0.9, 0.9) && page.set_stroke_rgb(0.8, 0.1, 0.1));
    ///     page.raw(b"20 20 160 60 re B");
    /// });
    /// # let doc = CosDocument::open(builder.finish())?;
    /// # let page = pages::at(&doc, 0).ok_or("no page")?;
    /// # let content = String::from_utf8(pages::content_bytes(&doc, &page))?;
    /// # assert!(
    /// #     content.contains("0.9 0.9 0.9 rg") && content.contains("0.8 0.1 0.1 RG"),
    /// #     "{content}"
    /// # );
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn set_stroke_rgb(&mut self, r: f64, g: f64, b: f64) -> bool {
        if self.refuses_device_space(DeviceSpace::Rgb) {
            return false;
        }
        let c = |v: f64| v.clamp(0.0, 1.0);
        self.content
            .extend_from_slice(format!("{} {} {} RG\n", c(r), c(g), c(b)).as_bytes());
        true
    }

    /// Applies a graphics state registered with
    /// [`DocumentBuilder::add_ext_gstate`] — the `gs` operator.
    ///
    /// The parameters stay in force until a `Q` restores an earlier state, so
    /// a caller setting an alpha for one shape brackets it with
    /// [`PageBuilder::raw`]`(b"q")` and `(b"Q")`. That is deliberate rather
    /// than an omission: `q`/`Q` nest around whole subtrees of drawing and an
    /// API that paired them with one `gs` could not express the ordinary case.
    ///
    /// Returns false when nothing is registered under `resource`, rather than
    /// writing a `gs` naming a resource the page does not carry.
    ///
    /// A stamp that is faint, and a line after it that is not:
    ///
    /// ```
    /// # use tinker_pdf_cos::{DocumentBuilder, ExtGState};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_base_font(b"F", b"Helvetica-Bold");
    /// let faint = ExtGState { fill_alpha: Some(0.2), ..ExtGState::default() };
    /// builder.add_ext_gstate(b"Faint", &faint);
    /// builder.add_page(200.0, 100.0, |page| {
    ///     page.raw(b"q");
    ///     assert!(page.set_ext_gstate(b"Faint"));
    ///     page.text(b"F", 48.0, 20.0, 30.0, "DRAFT");
    ///     page.raw(b"Q");
    ///     page.text(b"F", 12.0, 20.0, 80.0, "Harbour rules");
    ///     assert!(!page.set_ext_gstate(b"Loud"), "there is none");
    /// });
    /// ```
    pub fn set_ext_gstate(&mut self, resource: &[u8]) -> bool {
        if !holds(&self.resources.ext_gstates, resource) {
            return false;
        }
        self.resource_name(resource);
        self.content.extend_from_slice(b" gs\n");
        true
    }

    /// Draws a form XObject registered with [`DocumentBuilder::add_form`].
    ///
    /// The form's own `/Matrix` and `/BBox` place and clip it, so this writes
    /// the `Do` and nothing else; a caller wanting it somewhere else brackets
    /// the call with a `cm` through [`PageBuilder::raw`].
    ///
    /// One drawing three times, smaller each time and further on:
    ///
    /// ```
    /// # use tinker_pdf_cos::{DocumentBuilder, FormXObject};
    /// # let mut builder = DocumentBuilder::new();
    /// let content = b"0 0 m 20 40 l 40 0 l h f";
    /// let tree = FormXObject { bbox: [0.0, 0.0, 40.0, 40.0], matrix: None, group: None, content };
    /// builder.add_form(b"Tree", &tree);
    /// builder.add_page(200.0, 100.0, |page| {
    ///     for (x, size) in [(20.0, 1.5), (90.0, 1.0), (140.0, 0.6)] {
    ///         page.raw(format!("q {size} 0 0 {size} {x} 20 cm").as_bytes());
    ///         assert!(page.form(b"Tree"));
    ///         page.raw(b"Q");
    ///     }
    /// });
    /// ```
    pub fn form(&mut self, resource: &[u8]) -> bool {
        if !holds(&self.resources.forms, resource) {
            return false;
        }
        self.resource_name(resource);
        self.content.extend_from_slice(b" Do\n");
        true
    }

    /// Paints a shading registered with [`DocumentBuilder::add_shading`] over
    /// the current clip — the `sh` operator (8.7.4.1).
    ///
    /// `sh` fills the clip, not a shape. A *shape* is filled with a gradient by
    /// [`PageBuilder::set_fill_pattern`] with a pattern that
    /// [`DocumentBuilder::add_shading_pattern`] registered, or by a clip set
    /// with `W n` through [`PageBuilder::raw`] before this call.
    ///
    /// A round button, the shading within the circle and nowhere else:
    ///
    /// ```
    /// # use tinker_pdf_cos::{DeviceSpace, DocumentBuilder, Function, Shading};
    /// # let mut builder = DocumentBuilder::new();
    /// # let function =
    /// #     Function::Exponential { domain: [0.0, 1.0], c0: vec![0.4], c1: vec![0.9], n: 1.0 };
    /// let coords = [0.0, 20.0, 0.0, 80.0];
    /// let color_space = DeviceSpace::Gray;
    /// let metal = Shading::Axial { color_space, coords, function, extend: (true, true) };
    /// builder.add_shading(b"Metal", &metal);
    /// builder.add_page(100.0, 100.0, |page| {
    ///     page.raw(b"q 80 50 m 80 90 20 90 20 50 c 20 10 80 10 80 50 c W n");
    ///     assert!(page.shading(b"Metal"));
    ///     page.raw(b"Q");
    /// });
    /// ```
    pub fn shading(&mut self, resource: &[u8]) -> bool {
        if !holds(&self.resources.shadings, resource) {
            return false;
        }
        self.resource_name(resource);
        self.content.extend_from_slice(b" sh\n");
        true
    }

    /// Sets the non-stroking colour to a tiling pattern registered with
    /// [`DocumentBuilder::add_tiling_pattern`].
    ///
    /// A shading pattern registered with [`DocumentBuilder::add_shading_pattern`]
    /// is set the same way.
    ///
    /// 8.7.3.2: the colour space has to become `/Pattern` before a pattern
    /// name can be an `scn` operand, so both operators are written together —
    /// a `scn` without its `cs` is a name in whatever space was in force, and
    /// the reader is entitled to read it as a number.
    ///
    /// A bar of a chart that is dotted, for whoever prints it in black, and so is the line round
    /// the next:
    ///
    /// ```
    /// # use tinker_pdf_cos::{DocumentBuilder, TilingPattern, TilingType};
    /// # let mut builder = DocumentBuilder::new();
    /// let dots = TilingPattern {
    ///     bbox: [0.0, 0.0, 4.0, 4.0],
    ///     x_step: 4.0,
    ///     y_step: 4.0,
    ///     matrix: None,
    ///     tiling_type: TilingType::ConstantSpacing,
    ///     content: b"1 1 1.5 1.5 re f",
    /// };
    /// builder.add_tiling_pattern(b"Dots", &dots);
    /// builder.add_page(200.0, 100.0, |page| {
    ///     assert!(page.set_fill_pattern(b"Dots") && page.set_stroke_pattern(b"Dots"));
    ///     page.raw(b"20 20 40 60 re f 6 w 90 20 40 40 re S");
    ///     assert!(!page.set_fill_pattern(b"Stripes"), "there is none");
    /// });
    /// ```
    pub fn set_fill_pattern(&mut self, resource: &[u8]) -> bool {
        if !holds(&self.resources.patterns, resource) {
            return false;
        }
        self.content.extend_from_slice(b"/Pattern cs ");
        self.resource_name(resource);
        self.content.extend_from_slice(b" scn\n");
        true
    }

    /// Sets the **stroking** colour to a tiling pattern — `CS` and `SCN`.
    ///
    /// Or to a shading pattern, as [`PageBuilder::set_fill_pattern`] does.
    pub fn set_stroke_pattern(&mut self, resource: &[u8]) -> bool {
        if !holds(&self.resources.patterns, resource) {
            return false;
        }
        self.content.extend_from_slice(b"/Pattern CS ");
        self.resource_name(resource);
        self.content.extend_from_slice(b" SCN\n");
        true
    }

    /// Draws glyphs **by index** with a composite font registered with
    /// [`DocumentBuilder::add_cid_font`].
    ///
    /// The string is two bytes a glyph, big-endian, because `/Identity-H`
    /// makes the code the CID. Under a TrueType program `/CIDToGIDMap
    /// /Identity` then makes the CID the glyph index, and under a CFF that is
    /// not CID-keyed 9.7.4.2's own rule does, so the code is the index the
    /// caller named; a **CID-keyed** CFF turns a CID into a glyph through its
    /// charset instead (9.7.4.2), so the code written is the CID the charset
    /// gives that glyph. Written as a hex string rather than a literal: a
    /// code is arbitrary bytes and hex needs no escaping decisions at all.
    ///
    /// Returns false when `resource` is not a registered **composite** font,
    /// rather than writing two-byte codes into a font whose codes are one byte
    /// — which would draw the wrong glyphs at the wrong widths and look like a
    /// font problem rather than an encoding one.
    ///
    /// Two glyphs of a font by their numbers, and a font that has no such codes:
    ///
    /// ```
    /// # use tinker_pdf_cos::{DocumentBuilder, Glyph};
    /// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
    /// # let program = std::fs::read(path)?;
    /// let mut builder = DocumentBuilder::new();
    /// builder.add_cid_font(b"Composite", b"TwoColours", &program);
    /// builder.add_embedded_font(b"Simple", b"TwoColours", &program);
    /// let line = [Glyph { id: 1, text: "A" }, Glyph { id: 4, text: " " }];
    /// builder.add_page(200.0, 100.0, |page| {
    ///     assert!(page.glyphs(b"Composite", 12.0, 20.0, 40.0, &line));
    ///     assert!(!page.glyphs(b"Simple", 12.0, 20.0, 40.0, &line));
    /// });
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn glyphs(&mut self, font: &[u8], size: f64, x: f64, y: f64, glyphs: &[Glyph<'_>]) -> bool {
        let Some(composite) = self.composite.get(font) else {
            return false;
        };
        let hex = composite.codes.hex(glyphs.iter().map(|glyph| glyph.id));

        // Recorded so `finish` can write `/W` from the font's own `hmtx` for
        // the glyphs the document drew, and a `/ToUnicode` from the text they
        // stood for. The first non-empty text a glyph is drawn with stands:
        // `/ToUnicode` is a function from code to text, so a glyph drawn twice
        // with two meanings has to resolve to one, and taking the first keeps
        // the answer the same however many times the document is written.
        let mapping = self.drawn.entry(composite.font).or_default();
        for glyph in glyphs {
            let text = mapping.entry(glyph.id).or_default();
            if text.is_empty() && !glyph.text.is_empty() {
                *text = glyph.text.to_string();
            }
        }

        self.content.extend_from_slice(b"BT ");
        self.resource_name(font);
        self.content
            .extend_from_slice(format!(" {size} Tf {x} {y} Td <").as_bytes());
        self.content.extend_from_slice(hex.as_bytes());
        self.content.extend_from_slice(b"> Tj ET\n");
        true
    }

    /// Appends raw content-stream operators.
    ///
    /// An escape hatch for callers that know the operator set; nothing checks
    /// what goes in, so a malformed sequence produces a malformed page.
    ///
    /// What its text-showing operators show is read when the page is pushed,
    /// in the font the page's `Tf`, `q` and `Q` leave selected — whether its
    /// own or a text call's before it — and an embedded font keeps those
    /// glyphs in its subset (`docs/features/fonts.md`): a simple font's codes
    /// read through the `WinAnsiEncoding` it is written with, a composite
    /// font's through `/Identity-H`, which also states their widths in `/W`.
    /// A CJK font's the document names ([`DocumentBuilder::cjk_font`]) are the
    /// text in UTF-16, and `/W` states the widths of its characters.
    ///
    /// A drawing that is stretched, turned by a little and clipped to a box, which is all in what
    /// the operators say:
    ///
    /// ```
    /// # use tinker_pdf_cos::{pages, CosDocument, DocumentBuilder};
    /// # let mut builder = DocumentBuilder::new();
    /// builder.add_page(200.0, 100.0, |page| {
    ///     page.raw(b"q 20 20 160 60 re W n 2 0.1 -0.1 1 10 10 cm");
    ///     page.fill_rect(0.0, 0.0, 60.0, 60.0, 0.5);
    ///     page.raw(b"Q");
    /// });
    /// let doc = CosDocument::open(builder.finish())?;
    /// let page = pages::at(&doc, 0).ok_or("no page")?;
    /// assert!(pages::content_bytes(&doc, &page).starts_with(b"q 20 20 160 60 re W n"));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn raw(&mut self, operators: &[u8]) {
        let start = self.content.len();
        self.content.extend_from_slice(operators);
        self.raw_spans.push(start..self.content.len());
        self.content.push(b'\n');
    }

    /// Adds a link annotation over a rectangle (12.5.6.5).
    ///
    /// The rectangle is in the page's own coordinates, points from the
    /// bottom-left, in the same order as [`PageBuilder::set_crop_box`]. It is
    /// **normalised** to 7.9.5's corner order, so a caller that measured a
    /// line of text downwards gets a rectangle a viewer can hit-test rather
    /// than an inverted one.
    ///
    /// An annotation is not a drawing operator and does not join the content
    /// stream: nothing here paints, and `/Border [0 0 0]` keeps a viewer from
    /// painting either. What it adds is a region of the page that goes
    /// somewhere.
    ///
    /// Returns false, adding nothing, for:
    ///
    /// - a rectangle with a `NaN` or an infinity in it, which is not a
    ///   rectangle a PDF number can spell;
    /// - a rectangle enclosing no area, which is a region no click can land
    ///   in — the same refusal [`DocumentBuilder::add_form`] makes of a
    ///   degenerate `/BBox`;
    /// - a target that cannot be written: see [`crate::dest::DestKind::is_writable`]
    ///   and [`crate::dest::uri_of`];
    /// - a page already carrying [`crate::limits::MAX_ARRAY_LEN`] links, which
    ///   is where this repository's own reader stops walking an `/Annots`
    ///   array.
    ///
    /// # Inside a structure element
    ///
    /// Called while an element is open — inside [`PageBuilder::tagged_with`]
    /// or between [`PageBuilder::open_tag`] and its close — the annotation
    /// becomes a **content item of that element**: the element's `/K` gains an
    /// `/OBJR` naming it (14.7.4.3) and the annotation a `/StructParent` whose
    /// `/ParentTree` entry names the element back (14.7.4.4). That is the
    /// shape 14.8.4.4.2 gives a `/Link` element — the text it encloses and an
    /// object reference to the annotation that makes it go somewhere — and
    /// what ISO 14289-1 asks of every annotation in a tagged file. Outside any
    /// element the annotation is written as it always was, in no structure.
    ///
    /// A line of a contents page that goes to its chapter, and that is a link to whoever hears the
    /// document as well:
    ///
    /// ```
    /// # use tinker_pdf_cos::{links, pages, CosDocument, DestKind, DocumentBuilder, Tag, Target};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_base_font(b"F", b"Helvetica");
    /// let chapter = Target::Page { index: 1, view: DestKind::Fit };
    /// builder.add_page(200.0, 100.0, |page| {
    ///     page.tagged_with(&Tag::new(b"Link"), |page| {
    ///         page.text(b"F", 12.0, 20.0, 40.0, "Tides");
    ///         assert!(page.link(20.0, 36.0, 52.0, 52.0, &chapter));
    ///     });
    ///     assert!(!page.link(20.0, 36.0, 20.0, 52.0, &chapter), "nobody could click it");
    /// });
    /// builder.add_page(200.0, 100.0, |_| {});
    /// let doc = CosDocument::open(builder.finish())?;
    /// assert_eq!(links(&doc, pages::references(&doc)[0]).len(), 1);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn link(&mut self, x0: f64, y0: f64, x1: f64, y1: f64, target: &Target) -> bool {
        if !self.push_link(x0, y0, x1, y1, target, None) {
            return false;
        }
        let link = self.links.len() - 1;
        if let Some(node) = self.tag_stack.last_mut() {
            let order = node.next_order();
            node.push_kid(TaggedKid::Object { link, order });
        }
        true
    }

    /// A link annotation that belongs to the structure element named `key`
    /// — one opened with [`PageBuilder::tagged_keyed`] or [`Tag::keyed`] —
    /// on this page or any other, whether or not it is open now.
    ///
    /// For a caller that knows which element a link is for and draws the two
    /// apart: a layout whose link rectangles are measured after the text is
    /// drawn, as an EPUB's are. `finish` finds the element by its key and
    /// writes the association [`PageBuilder::link`] describes; an annotation
    /// whose key names no element is written in no structure, as an
    /// untagged one is. Refused for the same reasons `link` refuses.
    ///
    /// A link whose place is known once the line is laid out, for the element that was drawn
    /// before:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor, Tag, Target};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_base_font(b"F", b"Helvetica");
    /// let address = Target::Uri("https://example.org/ferry".to_string());
    /// builder.add_page(200.0, 100.0, |page| {
    ///     page.tagged_with(&Tag::new(b"Link").keyed(12, 0), |page| {
    ///         page.text(b"F", 12.0, 20.0, 40.0, "the timetable");
    ///     });
    ///     assert!(page.link_for(12, 20.0, 36.0, 92.0, 52.0, &address));
    /// });
    /// let editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// let of_the_link = editor.object_at("/Root/StructTreeRoot/K/0/K/0/K")?;
    /// assert_eq!(of_the_link.as_array().map(|all| all.len()), Some(2));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn link_for(
        &mut self,
        key: u64,
        x0: f64,
        y0: f64,
        x1: f64,
        y1: f64,
        target: &Target,
    ) -> bool {
        let key = (self.numbers.keys, key);
        self.push_link(x0, y0, x1, y1, target, Some(key))
    }

    fn push_link(
        &mut self,
        x0: f64,
        y0: f64,
        x1: f64,
        y1: f64,
        target: &Target,
        owner: Option<Scoped>,
    ) -> bool {
        if !all_finite(&[x0, y0, x1, y1]) {
            return false;
        }
        let rect = normalised([x0, y0, x1, y1]);
        if !is_box(&rect) {
            return false;
        }
        if !target.is_writable() {
            return false;
        }
        if self.links.len() >= crate::limits::MAX_ARRAY_LEN {
            return false;
        }
        self.links.push(LinkAnnotation {
            rect,
            target: target.clone(),
            owner,
            files: Vec::new(),
        });
        true
    }

    /// Associates `file` with one of this page's link annotations: the
    /// annotation's `/AF` (ISO 32000-2 14.13; the Arlington model lists every
    /// annotation subtype among `/AF`'s holders). `link` counts the links
    /// [`PageBuilder::link`] and [`PageBuilder::link_for`] accepted on this
    /// page, from zero, in the order they were added — the order they reach
    /// `/Annots`.
    ///
    /// Returns false, adding nothing, for a `link` this page does not have,
    /// and where [`PageBuilder::associate_file`] would, for the same reasons.
    ///
    /// A link to a page of the web, with a copy of the page for when it is gone:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     CosDocument, DocumentBuilder, DocumentEditor, FileRelationship, NewAssociatedFile,
    /// #     Target,
    /// # };
    /// let kind = FileRelationship::Supplement;
    /// let copy = NewAssociatedFile::new("ferry.html", "text/html", kind, b"<p>At 8.15.".to_vec());
    /// let mut builder = DocumentBuilder::with_version(2, 0);
    /// builder.add_page(200.0, 100.0, |page| {
    ///     let ferry = Target::Uri("https://example.org/ferry".to_string());
    ///     assert!(page.link(20.0, 36.0, 92.0, 52.0, &ferry));
    ///     assert!(page.associate_file_with_link(0, copy.clone()));
    ///     assert!(!page.associate_file_with_link(1, copy), "the page has one link");
    /// });
    /// let editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// assert!(editor.object_at("/Root/Pages/Kids/0/Annots/0/AF/0").is_ok());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn associate_file_with_link(&mut self, link: usize, file: NewAssociatedFile) -> bool {
        if link >= self.links.len() {
            return false;
        }
        if !self.associated_allowed {
            if self.archival_space.is_some() {
                self.refusals.push(ArchivalRefusal::AssociatedFile);
            }
            return false;
        }
        if !file.is_writable() {
            return false;
        }
        match self.links.get_mut(link) {
            Some(annotation) if annotation.files.len() < crate::limits::MAX_ARRAY_LEN => {
                annotation.files.push(file);
                true
            }
            _ => false,
        }
    }
}

/// Reads a JPEG's dimensions and component count from its frame header.
///
/// Public because a caller sometimes has to know how big a JPEG is *before* it
/// hands the bytes over, and the number it uses must be **this** number. Gap 29
/// is the caller: a CBZ page's `/MediaBox` is the image's own pixel size, so a
/// second SOF reader in the facade would be two paths through one picture and a
/// stretched page on the day they disagreed. It reads a header and decodes
/// nothing, which is also why it is safe to call on every entry of an archive.
#[must_use]
pub fn jpeg_shape(data: &[u8]) -> Option<(u32, u32, u8)> {
    let (_, frame) = jpeg_frame(data)?;
    let h = frame.get(1..3)?;
    let w = frame.get(3..5)?;
    Some((
        u32::from(u16::from_be_bytes([w[0], w[1]])),
        u32::from(u16::from_be_bytes([h[0], h[1]])),
        *frame.get(5)?,
    ))
}

/// How many bits each sample of a JPEG was coded in, by its frame header (T.81
/// B.2.2).
#[must_use]
pub fn jpeg_precision(data: &[u8]) -> Option<u8> {
    jpeg_frame(data)?.1.first().copied()
}

/// Whether `/DCTDecode` reads a JPEG (7.4.8), by its frame header: one of the
/// sequential process or of the progressive one, Huffman-coded, of 8 bits a
/// sample. `None` where it has no frame header that reads.
pub(crate) fn dct_decode_reads(data: &[u8]) -> Option<bool> {
    let (marker, frame) = jpeg_frame(data)?;
    // T.81 Table B.1: SOF0 is the baseline of the sequential process, SOF1 the
    // rest of it, and SOF2 the progressive one.
    Some(matches!(marker, 0xC0..=0xC2) && *frame.first()? == 8)
}

/// The marker of a JPEG's frame header, and what the file has from there on,
/// past the header's length.
fn jpeg_frame(data: &[u8]) -> Option<(u8, &[u8])> {
    if data.get(..2) != Some(&[0xFF, 0xD8]) {
        return None;
    }
    let mut at = 2usize;
    while let Some((marker, segment, next)) = jpeg_segment(data, at) {
        // Any SOF marker; 0xC4, 0xC8 and 0xCC are tables, not frames.
        if (0xC0..=0xCF).contains(&marker) && !matches!(marker, 0xC4 | 0xC8 | 0xCC) {
            return Some((marker, data.get(segment..)?));
        }
        at = next;
    }
    None
}

/// The first marker segment of a JPEG at or after `at`: its marker, where its
/// bytes past the length begin, and where what follows it does. Markers that
/// stand alone carry no segment and are passed over.
fn jpeg_segment(data: &[u8], mut at: usize) -> Option<(u8, usize, usize)> {
    while at + 3 < data.len() {
        if data.get(at) != Some(&0xFF) {
            at += 1;
            continue;
        }
        let marker = *data.get(at + 1)?;
        if marker == 0xFF {
            // T.81 B.1.1.2: any number may stand before a marker, and the last
            // of them is its own.
            at += 1;
            continue;
        }
        at += 2;
        if matches!(marker, 0x01 | 0xD0..=0xD9) {
            continue;
        }
        let length = data
            .get(at..at + 2)
            .map(|b| usize::from(u16::from_be_bytes([b[0], b[1]])))?;
        return Some((marker, at + 2, at + length.max(2)));
    }
    None
}

/// Whether a JPEG file holds the complement of its ink: four components under
/// Adobe's `APP14` marker, whose values are 255 for no ink, where a file of
/// four components without it means 0 (ISO/IEC 10918-6, 6.1, 6.5.3).
///
/// A `/DCTDecode` image is read as its samples stand (7.4.8), so a file placed
/// as one here takes a `/Decode` of `[1 0]` for each component, which is what
/// the file itself says of them.
#[must_use]
pub fn jpeg_complemented(data: &[u8]) -> bool {
    matches!(jpeg_shape(data), Some((_, _, 4))) && jpeg_transform_flag(data).is_some()
}

/// The transform flag of a JPEG's Adobe `APP14` marker (ISO/IEC 10918-6,
/// 6.5.3), 0 for components that are coded as they are; `None` for a stream
/// that has none before its first scan.
pub(crate) fn jpeg_transform_flag(data: &[u8]) -> Option<u8> {
    let mut at = 2usize;
    while let Some((marker, segment, next)) = jpeg_segment(data, at) {
        // The scans begin: nothing past the first is a header.
        if marker == 0xDA {
            return None;
        }
        let bytes = data.get(segment..next).unwrap_or_default();
        if let (0xEE, true, Some(&flag)) = (marker, bytes.starts_with(b"Adobe"), bytes.get(11)) {
            return Some(flag);
        }
        at = next;
    }
    None
}

/// Adobe's `APP14` marker (ISO/IEC 10918-6, 6.5.3), whole, that says a JPEG's
/// components are coded as they are.
pub(crate) const COMPONENTS_AS_THEY_ARE: [u8; 16] =
    *b"\xFF\xEE\x00\x0EAdobe\x00\x64\x00\x00\x00\x00\x00";

/// The `/Decode` that reads four components as their complements (8.9.5.2),
/// which a file [`jpeg_complemented`] holds takes.
pub(crate) fn complemented_decode() -> Object {
    Object::Array([1, 0].repeat(4).into_iter().map(Object::Int).collect())
}

/// Where a link annotation or an outline entry goes.
///
/// **Three kinds**, which is the writing side of the distinction
/// [`crate::dest::Destination`] draws on the reading side (ruling 6): a page in
/// this document, a *name* the document's own `/Names /Dests` tree resolves to
/// a page, and a URI that leaves it altogether. None is ever written as
/// another. A named destination is written as the name and stays one when it
/// is read back — it is never flattened to the explicit array it stands for,
/// because the name is the part a later edit can repoint without touching a
/// single link.
///
/// A [`Target::Page`] naming an index past the end of the document is **not**
/// an error and is not repaired. Nothing here knows how many pages there will
/// be: a page's links are written while the page is drawn, and a chapter that
/// links forward to a chapter not yet added is the ordinary case rather than
/// the exotic one. What is written for an index that never arrives is *no
/// destination at all* — a link with a rectangle and nothing behind it, which
/// [`crate::dest::links`] already reports as `target: None`, and an outline
/// entry with no destination, which is the shape 12.3.3 gives a heading. The
/// alternative is a link to whichever page happened to be last, which is the
/// plausible-and-wrong answer this repository refuses everywhere else.
///
/// A [`Target::Named`] follows the same rule for the same reason, one step
/// removed: the name may be registered after the link that uses it, so it is
/// judged at `finish`. A name that by then is not registered with
/// [`DocumentBuilder::add_named_destination`], or whose page never arrived, is
/// **dangling**, and a dangling name is refused rather than written: a link
/// naming one is not written at all — a rectangle that goes nowhere is a
/// defect the strict validator reports, where a missing link is not — and an
/// outline entry naming one is written with no destination, which is the
/// shape 12.3.3 gives a heading. [`DocumentBuilder::dangling_destinations`]
/// names every such name before the document is finished, so the refusal is
/// not silent.
///
/// The three ways that a link goes: to a page, to a place by its name, and out of the document.
///
/// ```
/// use tinker_pdf_cos::{DestKind, DocumentBuilder, Target};
///
/// let targets = [
///     Target::Page { index: 1, view: DestKind::Fit },
///     Target::Named(b"timetable".to_vec()),
///     Target::Uri("https://example.org/ferry".to_string()),
/// ];
/// let mut builder = DocumentBuilder::new();
/// builder.add_page(200.0, 100.0, |page| {
///     for (line, target) in targets.iter().enumerate() {
///         let y = 20.0 * line as f64;
///         assert!(page.link(20.0, y, 180.0, y + 15.0, target));
///     }
///     let nowhere = Target::Uri(" ".to_string());
///     assert!(!page.link(20.0, 80.0, 180.0, 95.0, &nowhere));
/// });
/// builder.add_page(200.0, 100.0, |_| {});
/// builder.add_named_destination(b"timetable", 1, DestKind::FitH { top: Some(60.0) });
/// assert!(builder.dangling_destinations().is_empty());
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Target {
    /// A page in this document, positioned as `view` says (12.3.2.2).
    Page {
        /// Zero-based page index.
        index: u32,
        /// How the page is positioned when the link is followed (Table 151).
        view: DestKind,
    },
    /// A URI, written as the `/URI` action of 12.6.4.7, or an IRI, written as
    /// the URI it stands for: RFC 3987 3.1 maps `https://b\u{fc}cher.example/` to
    /// `https://b%C3%BCcher.example/`. [`crate::dest::uri_of`] is the mapping,
    /// and says what is refused.
    Uri(String),
    /// A named destination (12.3.2.3), written as a byte string `/Dest` and
    /// resolved through the catalog's `/Names /Dests` tree, which `finish`
    /// writes from [`DocumentBuilder::add_named_destination`].
    ///
    /// The name is bytes, not text: 7.9.6 compares name-tree keys byte for
    /// byte, so a name is matched literally, never after a decoding that might
    /// normalise it. An empty name is refused — it cannot be told apart from
    /// a destination nobody named.
    Named(Vec<u8>),
    /// A place that is said later ([`DocumentBuilder::place_ahead`]), written as the
    /// [`Target::Page`] that it is said to be.
    #[doc(hidden)]
    Place((u32, u64)),
}

impl Target {
    /// Whether this target can be written.
    pub(crate) fn is_writable(&self) -> bool {
        match self {
            Target::Page { view, .. } => view.is_writable(),
            Target::Uri(uri) => crate::dest::uri_of(uri).is_some(),
            Target::Named(name) => !name.is_empty(),
            Target::Place(_) => true,
        }
    }

    /// The name this target resolves through, if it is a named one.
    fn name(&self) -> Option<&[u8]> {
        match self {
            Target::Named(name) => Some(name),
            Target::Page { .. } | Target::Uri(_) | Target::Place(_) => None,
        }
    }

    /// Writes the target into a dictionary that may carry either spelling.
    ///
    /// 12.5.6.5 makes `/Dest` and `/A` **alternatives**, and says a link
    /// carrying both is malformed; 12.3.3 says the same of an outline item. So
    /// exactly one is inserted, never both — and which one is decided by the
    /// kind of target rather than by a flag, so the malformed shape is not
    /// expressible.
    ///
    /// `page` has the object of the page at an index, and `is_live` whether the
    /// document's `/Dests` tree holds a name. One outside it is dangling and
    /// writes nothing, for the reason the type's own documentation gives.
    pub(crate) fn write(
        &self,
        names: &NameTable,
        page: &dyn Fn(u32) -> Option<ObjRef>,
        is_live: &dyn Fn(&[u8]) -> bool,
        dict: &mut Dict,
    ) {
        match self {
            Target::Page { index, view } => {
                // An index past the end writes nothing; see the type's own
                // documentation for why that is the answer.
                if let Some(page) = page(*index) {
                    dict.insert(
                        names.intern(b"Dest"),
                        crate::dest::destination_array(names, page, view),
                    );
                }
            }
            Target::Uri(uri) => {
                if let Some(action) = crate::dest::uri_action(names, uri) {
                    dict.insert(names.intern(b"A"), Object::Dict(action));
                }
            }
            // 12.3.2.3: in PDF 1.2 and later a name in `/Dest` is a byte
            // string, looked up in the `/Names /Dests` tree, whose keys are
            // strings. A name *object* is the pre-1.2 `/Dests` dictionary's
            // spelling, which this writer does not emit.
            Target::Named(name) => {
                if is_live(name) {
                    dict.insert(
                        names.intern(b"Dest"),
                        Object::String(PdfString::literal(name.clone())),
                    );
                }
            }
            // One that is said is written as the page it is on.
            Target::Place(_) => {}
        }
    }
}

/// One link annotation on a page, held until the page is written, or what the
/// link leads to where that comes later (12.5.6.5).
struct LinkAnnotation {
    /// `/Rect`, already normalised to 7.9.5's corner order.
    rect: [f64; 4],
    /// Where it goes.
    target: Target,
    /// The key of the structure element it belongs to, for one added by
    /// [`PageBuilder::link_for`].
    owner: Option<Scoped>,
    /// Its `/AF`, from [`PageBuilder::associate_file_with_link`].
    files: Vec<NewAssociatedFile>,
}

/// One outline entry to write (12.3.3).
///
/// Two chapters under a heading that goes nowhere itself, open as the document is:
///
/// ```
/// use tinker_pdf_cos::{outline, CosDocument, DestKind, DocumentBuilder, OutlineEntry, Target};
///
/// let chapter = |title: &str, index| OutlineEntry {
///     title: title.to_string(),
///     target: Some(Target::Page { index, view: DestKind::Fit }),
///     ..OutlineEntry::default()
/// };
/// let part = OutlineEntry {
///     title: "The coast".to_string(),
///     open: true,
///     children: vec![chapter("Tides", 0), chapter("Lights", 1)],
///     ..OutlineEntry::default()
/// };
/// let mut builder = DocumentBuilder::new();
/// builder.add_page(200.0, 100.0, |_| {});
/// builder.add_page(200.0, 100.0, |_| {});
/// assert!(builder.set_outline(vec![part]));
///
/// let read = outline(&CosDocument::open(builder.finish())?);
/// assert!(read[0].open && read[0].destination.is_none());
/// assert_eq!(read[0].children[1].title, "Lights");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OutlineEntry {
    /// The visible text.
    pub title: String,
    /// Where the entry goes, or `None` for a heading that only groups the
    /// entries beneath it.
    ///
    /// 12.3.3 makes `/Dest` optional, and an entry without one is a real
    /// shape rather than a degraded one: a part title above three chapters
    /// often points nowhere itself.
    pub target: Option<Target>,
    /// How the title is shown: its colour, and in italics or bold. The default
    /// writes nothing of it.
    pub style: OutlineStyle,
    /// Whether the entry is shown expanded when the document is opened.
    ///
    /// 12.3.3 spells this as the **sign** of `/Count` rather than as a flag,
    /// and only for an entry that has descendants: the entry is required to
    /// carry a count at all only when there is something under it. So this
    /// field is ignored for an entry with no children — an entry with nothing
    /// beneath it is neither open nor closed — and an entry that has some
    /// round-trips through [`crate::outline::outline`]'s own `open` flag.
    pub open: bool,
    /// Nested entries.
    pub children: Vec<OutlineEntry>,
}

/// Whether an outline can be written *and read back by this repository*.
///
/// Two independent limits, and both are the **reader's** rather than
/// invented here — the same argument `MAX_FUNCTION_DEPTH` above is written
/// under, and the reason neither joins `bounds_ledger.rs`. Nothing in an
/// [`OutlineEntry`] comes from a file, so a constant over one could never be
/// the thing that stopped an attacker; what these are instead is the shape
/// [`crate::outline::outline`] can walk:
///
/// - it stops recursing past [`crate::limits::MAX_NEST_DEPTH`], counting the
///   top level as depth zero, and warns `OutlineTruncated`;
/// - it stops walking one `/Next` chain after
///   [`crate::limits::MAX_TREE_ENTRIES`] siblings, and warns the same.
///
/// A writer whose output its own reader silently truncates is not a writer.
/// The walk is **iterative**, so a caller handing over a tree a thousand deep
/// is refused rather than overflowing a stack finding out.
pub(crate) fn outline_is_writable(entries: &[OutlineEntry]) -> bool {
    let mut stack: Vec<(&[OutlineEntry], u32)> = vec![(entries, 0)];
    while let Some((level, depth)) = stack.pop() {
        if depth > crate::limits::MAX_NEST_DEPTH {
            return false;
        }
        if level.len() > crate::limits::MAX_TREE_ENTRIES {
            return false;
        }
        for entry in level {
            let target = entry.target.as_ref();
            if target.is_some_and(|target| !target.is_writable()) || !entry.style.is_writable() {
                return false;
            }
            if !entry.children.is_empty() {
                stack.push((&entry.children, depth + 1));
            }
        }
    }
    true
}

// ---- the archival profile (ISO 19005) -------------------------------------

/// An output intent (ISO 32000-1 14.11.5 Table 365) for
/// [`PageBuilder::output_intent`]: the output device or condition a page's
/// colours are meant for.
///
/// PDF 2.0 lets a **page** carry its own `/OutputIntents`, which the PDF
/// Association's example file for it describes as able to *"override the
/// output intent for the document in the catalog"*; the Arlington model lists
/// the page entry as 2.0's. Built by chaining from [`NewOutputIntent::new`].
///
/// What a sheet is printed on, for a machine that knows the name of it and for a person:
///
/// ```
/// use tinker_pdf_cos::{DeviceSpace, DocumentBuilder, NewOutputIntent};
///
/// # let coated = b"an ICC profile".to_vec();
/// let intent = NewOutputIntent::new(b"GTS_PDFX", "FOGRA51")
///     .condition("Offset printing on coated paper")
///     .registry("https://registry.color.org")
///     .info("As agreed with the printer")
///     .profile(coated, DeviceSpace::Cmyk);
/// assert_eq!(intent.output_condition_identifier, "FOGRA51");
///
/// let mut builder = DocumentBuilder::with_version(2, 0);
/// builder.add_page(200.0, 100.0, |page| {
///     assert!(page.output_intent(intent));
///     assert!(!page.output_intent(NewOutputIntent::new(b"GTS_PDFX", "")));
/// });
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct NewOutputIntent {
    /// `/S`: `GTS_PDFX`, `GTS_PDFA1`, `ISO_PDFE1`, or another a reader
    /// knows. Written as a name.
    pub subtype: Vec<u8>,
    /// `/OutputConditionIdentifier`, the one entry Table 365 requires: a
    /// registered condition's name, or `Custom`.
    pub output_condition_identifier: String,
    /// `/OutputCondition`: the condition, for a person.
    pub output_condition: Option<String>,
    /// `/RegistryName`: the registry the identifier is in.
    pub registry_name: Option<String>,
    /// `/Info`.
    pub info: Option<String>,
    /// `/DestOutputProfile`: an ICC profile's bytes and the kind of device
    /// it characterises, which gives the stream's `/N` — declared, not read
    /// out of the bytes, for the reason [`ArchivalProfile::destination_space`]
    /// gives.
    pub destination_profile: Option<(Vec<u8>, DeviceSpace)>,
    /// `/DestOutputProfileRef`: a profile that the document does not hold.
    pub profile_reference: Option<ProfileReference>,
    /// `/MixingHints`: how the inks are laid over one another.
    pub mixing_hints: Option<MixingHints>,
    /// `/SpectralData`: what light each of some inks sends back.
    pub spectral_data: Vec<NewSpectralData>,
}

impl NewOutputIntent {
    /// An intent of subtype `subtype` naming the condition `identifier`.
    #[must_use]
    pub fn new(subtype: &[u8], identifier: &str) -> NewOutputIntent {
        NewOutputIntent {
            subtype: subtype.to_vec(),
            output_condition_identifier: identifier.to_owned(),
            output_condition: None,
            registry_name: None,
            info: None,
            destination_profile: None,
            profile_reference: None,
            mixing_hints: None,
            spectral_data: Vec::new(),
        }
    }

    /// `/OutputCondition`.
    #[must_use]
    pub fn condition(mut self, text: &str) -> NewOutputIntent {
        self.output_condition = Some(text.to_owned());
        self
    }

    /// `/RegistryName`.
    #[must_use]
    pub fn registry(mut self, text: &str) -> NewOutputIntent {
        self.registry_name = Some(text.to_owned());
        self
    }

    /// `/Info`.
    #[must_use]
    pub fn info(mut self, text: &str) -> NewOutputIntent {
        self.info = Some(text.to_owned());
        self
    }

    /// `/DestOutputProfile`: `bytes` is an ICC profile of a `space` device.
    #[must_use]
    pub fn profile(mut self, bytes: Vec<u8>, space: DeviceSpace) -> NewOutputIntent {
        self.destination_profile = Some((bytes, space));
        self
    }
}

/// What an associated file is to the object it is associated with: ISO
/// 32000-2 7.11.3's `/AFRelationship` (14.13).
///
/// The values the Arlington model lists for the key, the first four since
/// ISO 19005-3 carried them on 1.7 and the next three since 2.0. The approved
/// errata quote the entry's definition and leave the list to the 2.0 text.
///
/// What a file is to a document, by the word that somebody typed, and what they may type:
///
/// ```
/// use tinker_pdf_cos::{FileRelationship, NewAssociatedFile};
///
/// let kind = |typed: &str| FileRelationship::from_name(typed.as_bytes());
/// let data = kind("Data").ok_or("no such word")?;
/// let file = NewAssociatedFile::new("tides.csv", "text/csv", data, b"day,height\n".to_vec());
/// assert_eq!(file.relationship, FileRelationship::Data);
///
/// let words: Vec<String> = FileRelationship::ALL
///     .iter()
///     .map(|kind| String::from_utf8_lossy(kind.name()).into_owned())
///     .collect();
/// assert!(words.contains(&"Source".to_string()) && kind("Spreadsheet").is_none());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum FileRelationship {
    /// `/Source`: the file the content was made from.
    Source,
    /// `/Data`: the data the content presents — a table's spreadsheet.
    Data,
    /// `/Alternative`: another rendition of the content.
    Alternative,
    /// `/Supplement`: material that adds to the content.
    Supplement,
    /// `/EncryptedPayload` (2.0): an encrypted document that an unencrypted one
    /// carries, whose specification has an `/EP` dictionary too
    /// ([`PayloadEncryption`]).
    EncryptedPayload,
    /// `/FormData` (2.0): the data of a form.
    FormData,
    /// `/Schema` (2.0): a schema for the content.
    Schema,
    /// `/Unspecified`: a relationship the producer does not state, and the
    /// Arlington model's default for the key.
    Unspecified,
}

impl FileRelationship {
    /// Every value, in the Arlington model's order.
    pub const ALL: [FileRelationship; 8] = [
        FileRelationship::Source,
        FileRelationship::Data,
        FileRelationship::Alternative,
        FileRelationship::Supplement,
        FileRelationship::EncryptedPayload,
        FileRelationship::FormData,
        FileRelationship::Schema,
        FileRelationship::Unspecified,
    ];

    /// The name the value is written as.
    #[must_use]
    pub const fn name(self) -> &'static [u8] {
        match self {
            FileRelationship::Source => b"Source",
            FileRelationship::Data => b"Data",
            FileRelationship::Alternative => b"Alternative",
            FileRelationship::Supplement => b"Supplement",
            FileRelationship::EncryptedPayload => b"EncryptedPayload",
            FileRelationship::FormData => b"FormData",
            FileRelationship::Schema => b"Schema",
            FileRelationship::Unspecified => b"Unspecified",
        }
    }

    /// The value a name spells, or `None` for one the list does not hold.
    #[must_use]
    pub fn from_name(name: &[u8]) -> Option<FileRelationship> {
        FileRelationship::ALL
            .into_iter()
            .find(|relationship| relationship.name() == name)
    }
}

/// What a file specification says of an encrypted document it is of: its `/EP`,
/// an encrypted payload dictionary (ISO 32000-2 7.6.7).
///
/// The two say which filter is needed to decrypt the document, and which version of
/// it. What a filter's name is there is Table 28's to say, whose text is not at
/// hand; the Arlington model has both as names, and the first as required.
///
/// An encrypted report within a cover that anybody can open, and which program has to read it:
///
/// ```
/// use tinker_pdf_cos::{DocumentBuilder, FileRelationship, NewAssociatedFile, PayloadEncryption};
///
/// # let sealed = b"%PDF-2.0, encrypted".to_vec();
/// let vault = PayloadEncryption::new("Vault").version("2");
/// assert!(vault.is_writable() && !PayloadEncryption::new("").is_writable());
///
/// let kind = FileRelationship::EncryptedPayload;
/// let report = NewAssociatedFile::new("report.pdf", "application/pdf", kind, sealed);
/// assert!(!report.is_writable(), "nothing says what it is encrypted by");
/// let report = report.encrypted_by(vault);
/// let mut cover = DocumentBuilder::with_version(2, 0);
/// cover.add_page(200.0, 100.0, |_| {});
/// assert!(cover.associate_file(report));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct PayloadEncryption {
    /// `/Subtype`.
    pub subtype: String,
    /// `/Version`.
    pub version: Option<String>,
}

impl PayloadEncryption {
    /// One of `subtype`, without a version.
    #[must_use]
    pub fn new(subtype: &str) -> PayloadEncryption {
        PayloadEncryption {
            subtype: subtype.to_owned(),
            version: None,
        }
    }

    /// The same of a version of that filter.
    #[must_use]
    pub fn version(mut self, version: &str) -> PayloadEncryption {
        self.version = Some(version.to_owned());
        self
    }

    /// Whether both entries can be written as names: neither is empty, nor has a
    /// NUL (7.3.5).
    #[must_use]
    pub fn is_writable(&self) -> bool {
        let is_name = |text: &str| !text.is_empty() && !text.contains('\0');
        is_name(&self.subtype) && self.version.as_deref().is_none_or(is_name)
    }

    /// The dictionary.
    pub(crate) fn dictionary(&self, name: impl Fn(&[u8]) -> Name) -> Dict {
        let mut out = Dict::new();
        out.insert(Name::TYPE, Object::Name(name(b"EncryptedPayload")));
        out.insert(
            name(b"Subtype"),
            Object::Name(name(self.subtype.as_bytes())),
        );
        if let Some(version) = &self.version {
            out.insert(name(b"Version"), Object::Name(name(version.as_bytes())));
        }
        out
    }
}

/// A file to associate with the document, a page or a structure element
/// (ISO 32000-2 14.13): embedded, and connected to its holder by the holder's
/// `/AF` array.
///
/// Written as a file specification dictionary carrying `/F`, `/UF`, `/Desc`,
/// `/AFRelationship` and an `/EF` naming one embedded file stream, whose
/// `/Subtype` is the MIME type — which the errata's Table 44 requires of a
/// stream used as an associated file — and whose `/Params` hold `/Size` and
/// the MD5 `/CheckSum`, as `DocumentEditor::attach_file` writes them. Not
/// filed in `/Names /EmbeddedFiles`: the errata say that is "not required
/// unless stated otherwise".
///
/// The figures that a chart was drawn from, with the page that has it:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{CosDocument, DocumentEditor, Object, PdfString};
/// use tinker_pdf_cos::{DocumentBuilder, FileRelationship, NewAssociatedFile};
///
/// let kind = FileRelationship::Data;
/// let figures = NewAssociatedFile::new("tides.csv", "text/csv", kind, b"1,4.2\n2,4.5\n".to_vec())
///     .description("The heights of the chart, in metres");
/// assert!(figures.is_writable());
/// let no_type = NewAssociatedFile::new("tides.csv", "a table", kind, Vec::new());
/// assert!(!no_type.is_writable());
///
/// let mut builder = DocumentBuilder::with_version(2, 0);
/// builder.add_page(200.0, 100.0, |page| assert!(page.associate_file(figures)));
/// let editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// let name = editor.object_at("/Root/Pages/Kids/0/AF/0/UF")?;
/// assert_eq!(name, Object::String(PdfString::literal(b"tides.csv".to_vec())));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct NewAssociatedFile {
    /// The name to offer when the file is saved out: `/UF` as a text string,
    /// and `/F` beside it with every byte outside printable ASCII replaced.
    pub filename: String,
    /// The embedded file stream's `/Subtype`, a MIME type such as `text/csv`.
    pub mime_type: String,
    /// `/AFRelationship`.
    pub relationship: FileRelationship,
    /// `/Desc`.
    pub description: Option<String>,
    /// `/EP`, which a file that is an encrypted payload has and no other.
    pub encryption: Option<PayloadEncryption>,
    /// The file's bytes.
    pub data: Vec<u8>,
}

impl NewAssociatedFile {
    /// `data`, offered as `filename`, of type `mime_type`, standing to its
    /// holder as `relationship` says.
    #[must_use]
    pub fn new(
        filename: &str,
        mime_type: &str,
        relationship: FileRelationship,
        data: Vec<u8>,
    ) -> NewAssociatedFile {
        NewAssociatedFile {
            filename: filename.to_owned(),
            mime_type: mime_type.to_owned(),
            relationship,
            description: None,
            encryption: None,
            data,
        }
    }

    /// The same file as an encrypted payload, encrypted as `encryption` says:
    /// its relationship is [`FileRelationship::EncryptedPayload`].
    ///
    /// Whatever it was said to be before:
    ///
    /// ```
    /// # use tinker_pdf_cos::{FileRelationship, NewAssociatedFile, PayloadEncryption};
    /// # let sealed = b"%PDF-2.0, encrypted".to_vec();
    /// let kind = FileRelationship::Unspecified;
    /// let report = NewAssociatedFile::new("report.pdf", "application/pdf", kind, sealed)
    ///     .encrypted_by(PayloadEncryption::new("Vault"));
    /// assert_eq!(report.relationship, FileRelationship::EncryptedPayload);
    /// assert!(report.is_writable());
    /// ```
    #[must_use]
    pub fn encrypted_by(mut self, encryption: PayloadEncryption) -> NewAssociatedFile {
        self.relationship = FileRelationship::EncryptedPayload;
        self.encryption = Some(encryption);
        self
    }

    /// `/Desc`.
    #[must_use]
    pub fn description(mut self, text: &str) -> NewAssociatedFile {
        self.description = Some(text.to_owned());
        self
    }

    /// Whether this can be written: a file name, a MIME type of the shape
    /// veraPDF's published PDF/A rules 6.8-1 (part 3) and 6.9-1 (part 4)
    /// test — `^[-\w+\.]+\/[-\w+\.]+$`, so one `/` between two runs of
    /// letters, digits, `_`, `-`, `+` and `.`, which also keeps out the
    /// `;`, `=` and `#` the errata's Table 44 forbids — and an `/EP` that can
    /// be written where it is an encrypted payload
    /// ([`FileRelationship::EncryptedPayload`]), and none where it is not.
    #[must_use]
    pub fn is_writable(&self) -> bool {
        let token = |part: &str| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'+' | b'.'))
        };
        let mime = self
            .mime_type
            .split_once('/')
            .is_some_and(|(kind, sub)| token(kind) && token(sub));
        let is_payload = self.relationship == FileRelationship::EncryptedPayload;
        let encryption = match &self.encryption {
            Some(encryption) => is_payload && encryption.is_writable(),
            None => !is_payload,
        };
        !self.filename.is_empty() && mime && encryption
    }
}

/// Which part of ISO 19005 a document is written under.
///
/// The vocabulary is deliberately this crate's own and not the facade's
/// `tinker_pdf::Part`. `tinker-pdf-cos` is a leaf and the validator lives in
/// the facade, so the two cannot share a type without an edge that ruling 8
/// refuses. They are checked against each other in
/// `crates/tinker-pdf/tests/pdfa_writer.rs`, which builds under this profile
/// and validates against that one — which is the only place the agreement
/// matters and the only place a divergence would show.
///
/// The names of what a file may claim to be, for a choice of them:
///
/// ```
/// use tinker_pdf_cos::{ArchivalLevel, ArchivalPart};
///
/// let levels =
///     [ArchivalLevel::A, ArchivalLevel::B, ArchivalLevel::U, ArchivalLevel::E, ArchivalLevel::F];
/// let names = |part: ArchivalPart| -> Vec<String> {
///     let of_it = levels.into_iter().filter(|level| part.allows(*level));
///     let name = |level: ArchivalLevel| {
///         format!("PDF/A-{}{}", part.number(), level.letter().to_lowercase())
///     };
///     of_it.map(name).collect()
/// };
/// assert_eq!(names(ArchivalPart::One), ["PDF/A-1a", "PDF/A-1b"]);
/// assert_eq!(names(ArchivalPart::Three), ["PDF/A-3a", "PDF/A-3b", "PDF/A-3u"]);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ArchivalPart {
    /// ISO 19005-1, on PDF 1.4.
    One,
    /// ISO 19005-2, on PDF 1.7.
    Two,
    /// ISO 19005-3: part 2 plus arbitrary embedded files.
    Three,
    /// ISO 19005-4, on PDF 2.0.
    Four,
}

impl ArchivalPart {
    /// The `pdfaid:part` value.
    #[must_use]
    pub const fn number(self) -> u8 {
        match self {
            ArchivalPart::One => 1,
            ArchivalPart::Two => 2,
            ArchivalPart::Three => 3,
            ArchivalPart::Four => 4,
        }
    }

    /// The PDF version the part is defined on, which is what 6.1.2 requires
    /// the header to declare.
    pub(crate) const fn version(self) -> (u8, u8) {
        match self {
            ArchivalPart::One => (1, 4),
            ArchivalPart::Two | ArchivalPart::Three => (1, 7),
            ArchivalPart::Four => (2, 0),
        }
    }

    /// Whether this part defines `level`.
    #[must_use]
    pub const fn allows(self, level: ArchivalLevel) -> bool {
        matches!(
            (self, level),
            (ArchivalPart::One, ArchivalLevel::A | ArchivalLevel::B)
                | (
                    ArchivalPart::Two | ArchivalPart::Three,
                    ArchivalLevel::A | ArchivalLevel::B | ArchivalLevel::U
                )
                | (ArchivalPart::Four, ArchivalLevel::E | ArchivalLevel::F)
        )
    }
}

/// The conformance level, for the parts that have one.
///
/// What a file says of its level in its metadata, which one of part 4 may leave out:
///
/// ```
/// use tinker_pdf_cos::ArchivalLevel;
///
/// let claim = |part: u8, level: Option<ArchivalLevel>| {
///     let level = level.map_or(String::new(), |level| {
///         format!("<pdfaid:conformance>{}</pdfaid:conformance>", level.letter())
///     });
///     format!("<pdfaid:part>{part}</pdfaid:part>{level}")
/// };
/// let basic = claim(2, Some(ArchivalLevel::B));
/// assert_eq!(basic, "<pdfaid:part>2</pdfaid:part><pdfaid:conformance>B</pdfaid:conformance>");
/// assert_eq!(claim(4, None), "<pdfaid:part>4</pdfaid:part>");
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ArchivalLevel {
    /// Accessible: level B plus a tagged structure tree.
    A,
    /// Basic.
    B,
    /// Unicode. Parts 2 and 3.
    U,
    /// Engineering. Part 4.
    E,
    /// Embedded files. Part 4.
    F,
}

impl ArchivalLevel {
    /// The `pdfaid:conformance` letter.
    #[must_use]
    pub const fn letter(self) -> &'static str {
        match self {
            ArchivalLevel::A => "A",
            ArchivalLevel::B => "B",
            ArchivalLevel::U => "U",
            ArchivalLevel::E => "E",
            ArchivalLevel::F => "F",
        }
    }
}

/// The `pdfaid:rev` a part 4 document declares.
///
/// ISO 19005-4:2020 is the only published amendment, so this is a constant
/// rather than a parameter. A knob for a revision that does not exist would be
/// a way for a caller to write a claim no standard backs.
const ARCHIVAL_REVISION: u16 = 2020;

/// What a document built under an ISO 19005 profile promises.
///
/// # The destination profile is mandatory
///
/// There is no `Option` here and no default. An output intent is a statement
/// about the device a document's colours are *for*, which is the caller's to
/// make and not this crate's to assume, and it is the same answer the
/// no-bundled-faces policy gives about a typeface.
///
/// A caller who wants sRGB states the engine's own profile,
/// `tinker_pdf::SRGB_PROFILE`, which `tinker-pdf-color` computes from IEC
/// 61966-2-1's published numbers when the engine is built
/// (`docs/design/icc.md`, RC-19). The ICC's own sRGB profiles are not
/// vendored: they carry the ICC's bespoke permission notice, which has no
/// SPDX identifier `deny.toml` allows, so they cannot clear `cargo xtask
/// vendor` ([THIRDPARTY.md], the roadmap's NG-03).
///
/// [THIRDPARTY.md]: https://github.com/tinker-pdf/tinker-pdf/blob/main/THIRDPARTY.md
///
/// A letter for an archive, in the colours of a screen:
///
/// ```
/// use tinker_pdf_cos::{
///     ArchivalLevel, ArchivalPart, ArchivalProfile, DeviceSpace, DocumentBuilder,
/// };
///
/// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
/// # let program = std::fs::read(path)?;
/// # let srgb = b"an ICC profile".to_vec();
/// let letter = ArchivalProfile {
///     part: ArchivalPart::Two,
///     level: Some(ArchivalLevel::B),
///     destination_profile: srgb,
///     destination_space: DeviceSpace::Rgb,
///     output_condition: "sRGB".to_string(),
///     language: Some("en-GB".to_string()),
/// };
/// let mut builder = DocumentBuilder::archival(letter);
/// assert!(builder.add_embedded_font(b"F", b"TwoColours", &program));
/// builder.add_page(200.0, 100.0, |page| {
///     assert!(page.set_fill_rgb(0.1, 0.2, 0.5));
///     page.text(b"F", 12.0, 20.0, 40.0, "A");
/// });
/// assert!(builder.finish_archival()?.starts_with(b"%PDF-1.7"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArchivalProfile {
    /// Which part.
    pub part: ArchivalPart,
    /// The level, which parts 1 to 3 require and part 4 leaves optional.
    pub level: Option<ArchivalLevel>,
    /// The ICC destination profile, embedded as the output intent's
    /// `/DestOutputProfile` (14.11.5). **Mandatory** — see the type note.
    pub destination_profile: Vec<u8>,
    /// Which kind of device the profile characterises.
    ///
    /// Declared rather than read out of the bytes, and deliberately: reading
    /// it would put an ICC parser in this crate, and `tinker-pdf-cos` has no
    /// edge to `tinker-pdf-color` and should not grow one to answer a question
    /// the caller already knows the answer to. It is what the writer refuses
    /// device colours against.
    pub destination_space: DeviceSpace,
    /// `/OutputConditionIdentifier` (14.11.5 Table 365), which every output
    /// intent is required to carry.
    pub output_condition: String,
    /// The document's natural language, written as the catalog's `/Lang`.
    ///
    /// Required at level A (ISO 19005-1 6.8.4) and refused-on at
    /// [`DocumentBuilder::finish_archival`] when it is absent there.
    pub language: Option<String>,
}

impl ArchivalProfile {
    /// What the profile has against itself, whatever is written under it: a level that its part
    /// does not define, none where the part has to have one, or no destination profile.
    ///
    /// Plumbing, for a save of a document that is there already.
    #[doc(hidden)]
    #[must_use]
    pub fn refusal(&self) -> Option<ArchivalRefusal> {
        match self.level {
            Some(level) if !self.part.allows(level) => {
                return Some(ArchivalRefusal::LevelNotInPart)
            }
            None if self.part != ArchivalPart::Four => return Some(ArchivalRefusal::LevelMissing),
            _ => {}
        }
        let is_for_none = self.destination_profile.is_empty();
        is_for_none.then_some(ArchivalRefusal::DestinationProfileMissing)
    }
}

/// What the writer refused, and the clause it refused under.
///
/// Every variant is a **refusal**: the call that would have written the
/// forbidden thing wrote nothing and said so. Nothing here is discovered at
/// validation time — which is the whole point of the profile, since a builder
/// that emitted what the validator rejects would make the validator the last
/// line of defence rather than the second.
///
/// What was asked for and is not in the file, for whoever asked, each with where the standard
/// says so:
///
/// ```
/// use tinker_pdf_cos::{ArchivalRefusal, DeviceSpace, DocumentBuilder};
/// # use tinker_pdf_cos::{ArchivalLevel, ArchivalPart, ArchivalProfile};
///
/// # let mut builder = DocumentBuilder::archival(ArchivalProfile {
/// #     part: ArchivalPart::One,
/// #     level: Some(ArchivalLevel::B),
/// #     destination_profile: b"an ICC profile".to_vec(),
/// #     destination_space: DeviceSpace::Cmyk,
/// #     output_condition: "FOGRA39".to_string(),
/// #     language: None,
/// # });
/// assert!(!builder.add_base_font(b"F", b"Helvetica"));
/// builder.add_page(200.0, 100.0, |page| assert!(!page.set_fill_rgb(1.0, 0.0, 0.0)));
///
/// let refusals: &[ArchivalRefusal] = builder.refusals();
/// assert_eq!(refusals[1], ArchivalRefusal::DeviceColour { space: DeviceSpace::Rgb });
/// let clauses: Vec<&str> = refusals.iter().map(ArchivalRefusal::clause).collect();
/// assert_eq!(clauses, ["6.3.4", "6.2.3.3"]);
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ArchivalRefusal {
    /// A font with no embedded program: the standard 14, or a named-encoding
    /// font over one.
    ///
    /// Remedy: embed a font with `DocumentBuilder::add_embedded_font` in place
    /// of the standard one.
    UnembeddedFont {
        /// The resource name the caller asked for.
        resource: Vec<u8>,
    },
    /// Transparency in a part 1 document, which forbids it outright.
    ///
    /// Remedy: draw it without an alpha, a mask or a blend mode, or write under
    /// part 2 or later, which has them.
    Transparency {
        /// Which construct: `Group`, `SMask`, `BM`, `CA` or `ca`.
        feature: &'static str,
    },
    /// A device colour space the destination profile does not admit.
    ///
    /// Remedy: use colours of the destination profile's own kind, or define
    /// each by an ICC profile with `DocumentBuilder::add_icc_color_space`.
    DeviceColour {
        /// The space the caller asked to paint in.
        space: DeviceSpace,
    },
    /// An `/Info` entry part 4 does not admit.
    ///
    /// Remedy: leave the entry out, and say it in the XMP metadata, which part
    /// 4 has for it.
    InfoEntry {
        /// The key.
        key: Vec<u8>,
    },
    /// A conformance level the part does not define.
    ///
    /// Remedy: ask for a level that the part has: A or B in part 1, A, B or U
    /// in parts 2 and 3, E or F or none in part 4.
    LevelNotInPart,
    /// A part 1-to-3 profile with no conformance level.
    ///
    /// Remedy: name a level: B is the least of them.
    LevelMissing,
    /// Level A with a page that tagged nothing.
    ///
    /// Remedy: tag the page (`PageBuilder::open_tag`, `PageBuilder::tagged`),
    /// or ask for level B.
    UntaggedPage {
        /// Which page, counting from zero.
        page: usize,
    },
    /// Level A with no natural language.
    ///
    /// Remedy: state the document's language with
    /// `DocumentBuilder::set_language`, or ask for level B.
    LanguageMissing,
    /// A profile with no destination profile bytes.
    ///
    /// Remedy: give the profile the bytes of an ICC profile of the colours that
    /// the document is meant for.
    DestinationProfileMissing,
    /// Optional content in a part 1 document, which forbids it outright: the
    /// catalog of such a file may not carry `/OCProperties`.
    ///
    /// Remedy: leave the layers out, or write under part 2 or later, which has
    /// them.
    OptionalContent,
    /// A way of showing the document's layers that is to have the name of
    /// another ([`DocumentBuilder::add_layer_configuration`]), under parts 2
    /// to 4: ISO 19005-2 6.9 requires each to have one that no other has.
    ///
    /// Remedy: give the configuration a name that no other has.
    LayerConfigurationName {
        /// The name both would have.
        name: String,
    },
    /// An order of the document's layers that leaves one of them out
    /// ([`DocumentBuilder::set_layer_order`]), under parts 2 to 4: ISO
    /// 19005-2 6.9 requires one that is there to name every layer.
    ///
    /// Remedy: name every layer in the order, or give none.
    LayerOrder {
        /// Whose order it is: that of the way the document opens in, or that
        /// of the configuration at this index.
        configuration: Option<usize>,
    },
    /// A `/DeviceN` naming a spot colour its `/Colorants` does not describe,
    /// under parts 2 to 4: ISO 19005-2 6.2.4.4 requires an entry for every
    /// spot colour a `/DeviceN` uses.
    ///
    /// Remedy: describe each spot colour with
    /// `DocumentBuilder::add_device_n_color_space_with`.
    UndescribedColorant {
        /// The first colorant without an entry.
        colorant: Vec<u8>,
    },
    /// A `/Separation` for a colorant an earlier one already names, with a
    /// different alternate or tint transform, under parts 2 to 4: ISO
    /// 19005-2 6.2.4.4 requires every `/Separation` array of one name in a
    /// file to agree on both.
    ///
    /// Remedy: give the colorant the same alternate space and tint wherever it
    /// is named, or another name where it is another ink.
    InconsistentSeparation {
        /// The colorant both name.
        colorant: Vec<u8>,
    },
    /// An associated file (ISO 32000-2 14.13) under a part that admits no
    /// embedded file this writer can vouch for. Part 1 forbids embedded files
    /// outright; part 2, and part 4 without level F, require the embedded
    /// file itself to conform (veraPDF's published rules 6.8-5 and 6.9-3),
    /// which nothing here can check of a caller's bytes; and part 4 level F
    /// requires an `/EmbeddedFiles` name tree (6.9-5) this writer does not
    /// keep. Part 3 admits them, and they are written.
    ///
    /// Remedy: write under part 3, which takes any file, or leave the file out.
    AssociatedFile,
    /// An image of more than eight bits a sample in a part 1 document: its
    /// `/BitsPerComponent` may be 1, 2, 4 or 8 (ISO 19005-1 6.2.4), PDF 1.4
    /// having no other.
    ///
    /// Remedy: give the image in 8 bits a sample, or write under part 2 or
    /// later as JPEG 2000.
    SampleDepth {
        /// How many bits its samples are of.
        bits: u8,
    },
    /// A JPEG 2000 image whose colours its own file alone can state, where the part
    /// does not take the file: one that has to go in by its samples, which the file
    /// says are luminance and colour differences (sYCC), say, and one of another
    /// number of colours than one, three or four (ISO 19005-2 6.2.8.3).
    ///
    /// Remedy: give the image with colours of one, three or four components, as
    /// RGB rather than as luminance and differences.
    ImageColour,
    /// A save that is to encrypt the file, which no part has
    /// (`tinker_pdf::write::save_archival`). The builder encrypts nothing.
    ///
    /// Remedy: save without encryption: no part of the standard has any.
    Encrypted,
    /// A document that is there already and says that it is of a later version of PDF
    /// than a file of the part may be of: of 2.0, under parts 1 to 3. What the version
    /// brought is in it still, and saying an earlier one would not take it out.
    ///
    /// Remedy: write under part 4, which is of PDF 2.0.
    LaterVersion {
        /// The version, as its header and its catalog have it.
        version: (u8, u8),
    },
    /// A document that is there already, whose metadata cannot be read, so that what it
    /// says cannot be kept beside what the file says under the profile.
    ///
    /// Remedy: write the document's metadata again first, with
    /// `DocumentEditor::set_xmp_metadata`.
    UnreadableMetadata,
}

impl ArchivalRefusal {
    /// The clause the refusal cites, as ISO 19005-1 numbers it.
    ///
    /// Part 1's numbering, once, for every part — the same choice
    /// `tinker_pdf::StagedRule` makes and for the same reason: a refusal is
    /// about a rule, and the rule is one thing however many numbers the parts
    /// give it. The two spot-colour rules have no part 1 counterpart, and
    /// are cited as parts 2 to 4 number them, 6.2.4.4; and neither have the
    /// two of how layers are shown, which are cited as part 2 numbers them.
    #[must_use]
    pub const fn clause(&self) -> &'static str {
        match self {
            ArchivalRefusal::UnembeddedFont { .. } => "6.3.4",
            ArchivalRefusal::Transparency { .. } => "6.4",
            ArchivalRefusal::DeviceColour { .. } => "6.2.3.3",
            ArchivalRefusal::InfoEntry { .. } => "6.1.3",
            ArchivalRefusal::LevelNotInPart
            | ArchivalRefusal::LevelMissing
            | ArchivalRefusal::LanguageMissing => "6.7.11",
            ArchivalRefusal::UntaggedPage { .. } => "6.8.2",
            ArchivalRefusal::DestinationProfileMissing => "6.2.2",
            ArchivalRefusal::OptionalContent => "6.1.13",
            ArchivalRefusal::LayerConfigurationName { .. } | ArchivalRefusal::LayerOrder { .. } => {
                "6.9"
            }
            ArchivalRefusal::UndescribedColorant { .. }
            | ArchivalRefusal::InconsistentSeparation { .. } => "6.2.4.4",
            ArchivalRefusal::AssociatedFile => "6.1.11",
            ArchivalRefusal::SampleDepth { .. } | ArchivalRefusal::ImageColour => "6.2.4",
            ArchivalRefusal::Encrypted => "6.1.3",
            ArchivalRefusal::LaterVersion { .. } => "6.1.2",
            ArchivalRefusal::UnreadableMetadata => "6.7.2",
        }
    }
}

impl core::fmt::Display for ArchivalRefusal {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}: ", self.clause())?;
        match self {
            ArchivalRefusal::UnembeddedFont { resource } => write!(
                f,
                "the font resource {} has no embedded program, and ISO 19005 \
                 has no standard-14 exception",
                String::from_utf8_lossy(resource)
            ),
            ArchivalRefusal::Transparency { feature } => {
                write!(f, "part 1 admits no transparency, and this sets /{feature}")
            }
            ArchivalRefusal::DeviceColour { space } => write!(
                f,
                "the output intent's destination profile does not admit /{}",
                String::from_utf8_lossy(space.pdf_name())
            ),
            ArchivalRefusal::InfoEntry { key } => write!(
                f,
                "part 4 admits no /Info entry but /ModDate, and this is /{}",
                String::from_utf8_lossy(key)
            ),
            ArchivalRefusal::LevelNotInPart => {
                f.write_str("the part does not define that conformance level")
            }
            ArchivalRefusal::LevelMissing => {
                f.write_str("parts 1 to 3 require a conformance level")
            }
            ArchivalRefusal::UntaggedPage { page } => write!(
                f,
                "level A requires a tagged structure tree, and page {page} \
                 tagged nothing"
            ),
            ArchivalRefusal::LanguageMissing => {
                f.write_str("level A requires the document's natural language")
            }
            ArchivalRefusal::DestinationProfileMissing => {
                f.write_str("an output intent needs an ICC destination profile")
            }
            ArchivalRefusal::OptionalContent => f.write_str(
                "part 1 admits no optional content, and a layer is an optional \
                 content group",
            ),
            ArchivalRefusal::LayerConfigurationName { name } => write!(
                f,
                "every configuration of a document's layers has a name of its own, and \
                 {name:?} is another's"
            ),
            ArchivalRefusal::LayerOrder { configuration } => {
                match configuration {
                    None => f.write_str("the order of the document's layers")?,
                    Some(index) => write!(f, "the order in the layer configuration {index}")?,
                }
                f.write_str(" leaves a layer out, and has to name every one")
            }
            ArchivalRefusal::UndescribedColorant { colorant } => write!(
                f,
                "the DeviceN space names the spot colour /{} and its \
                 /Colorants has no entry for it",
                String::from_utf8_lossy(colorant)
            ),
            ArchivalRefusal::InconsistentSeparation { colorant } => write!(
                f,
                "a Separation space for /{} is already written with another \
                 alternate or tint transform, and every one of that name must agree",
                String::from_utf8_lossy(colorant)
            ),
            ArchivalRefusal::AssociatedFile => f.write_str(
                "this part admits no embedded file this writer can vouch for, and an \
                 associated file is one",
            ),
            ArchivalRefusal::SampleDepth { bits } => write!(
                f,
                "part 1 admits no image of more than 8 bits a sample, and this is of {bits}"
            ),
            ArchivalRefusal::ImageColour => f.write_str(
                "a JPEG 2000 image is in colours that its own file alone can state, and this \
                 part does not take the file",
            ),
            ArchivalRefusal::Encrypted => {
                f.write_str("a file of no part is encrypted, and this one was to be")
            }
            ArchivalRefusal::LaterVersion {
                version: (major, minor),
            } => write!(
                f,
                "the document says that it is of PDF {major}.{minor}, and a file of this part \
                 is of none that is so late"
            ),
            ArchivalRefusal::UnreadableMetadata => f.write_str(
                "the document's metadata cannot be read, so what it says cannot be kept beside \
                 the claim",
            ),
        }
    }
}

impl std::error::Error for ArchivalRefusal {}

/// Assembles a document.
///
/// A report of two pages, with its title, its language and a bookmark for each page:
///
/// ```
/// use tinker_pdf_cos::{metadata, outline, pages, CosDocument};
/// use tinker_pdf_cos::{DestKind, DocumentBuilder, OutlineEntry, Target};
///
/// let mut builder = DocumentBuilder::new();
/// builder.add_base_font(b"Text", b"Helvetica");
/// builder.set_info(b"Title", "Harbour report");
/// builder.set_language("en-GB");
/// let mut bookmarks = Vec::new();
/// for (index, title) in [(0, "Tides"), (1, "Lights")] {
///     builder.add_page(200.0, 100.0, |page| page.text(b"Text", 18.0, 20.0, 60.0, title));
///     let target = Some(Target::Page { index, view: DestKind::Fit });
///     bookmarks.push(OutlineEntry { title: title.into(), target, ..OutlineEntry::default() });
/// }
/// assert!(builder.set_outline(bookmarks));
///
/// let report = CosDocument::open(builder.finish())?;
/// assert_eq!((pages::count(&report), outline(&report).len()), (2, 2));
/// assert_eq!(metadata(&report).title.as_deref(), Some("Harbour report"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub struct DocumentBuilder {
    names: Arc<NameTable>,
    objects: ObjectSet,
    next: u32,
    pages: Vec<PageBuilder>,
    /// Everything a page added from here on may name.
    resources: ResourceSet,
    /// Which form resources carry a `/Group`, so an `/SMask` naming one that
    /// does not can be refused (11.6.5.2).
    groups: BTreeSet<Vec<u8>>,
    /// The documents pages are placed from
    /// ([`DocumentBuilder::add_placed_page`]).
    placed: Vec<placed::Placed>,
    /// The object of each run of segments JBIG2 images share (7.4.7), by the
    /// digest of its bytes.
    jbig2_globals: BTreeMap<[u8; 32], ObjRef>,
    /// Which font resources are composite, and the code each one's glyphs are
    /// drawn by.
    composite: BTreeMap<Vec<u8>, Composite>,
    /// Fonts whose programs are embedded, written at `finish` once the
    /// characters they are asked to draw are known.
    embedded: Vec<Embedded>,
    /// Composite fonts, written at `finish` for the same reason — with the
    /// glyphs rather than the characters deciding the subset.
    cid_fonts: Vec<CidFont>,
    /// The simple fonts text is set in ([`DocumentBuilder::simple_text_font`]),
    /// written at `finish` for the same reason.
    simple_fonts: Vec<SimpleFont>,
    /// The CJK fonts the document names and does not embed
    /// ([`DocumentBuilder::cjk_font`]).
    cjk_fonts: Vec<cjk::RegisteredCjk>,
    /// Glyphs drawn by [`DocumentBuilder::glyph_run`], into a content stream
    /// this builder does not own. Merged with every page's own record at
    /// `finish`; see that method for why the record is the document's.
    drawn: BTreeMap<FontNumber, BTreeMap<u16, String>>,
    /// The glyphs of each composite or colour font a run decided stand for no
    /// text ([`DocumentBuilder::decide_glyph_text`]): `/ToUnicode` maps none
    /// of them, whatever a later drawing gives one.
    silent: BTreeMap<FontNumber, BTreeSet<u16>>,
    /// The codes the operators a caller wrote itself showed in each font
    /// ([`shown`]): every page's [`PageBuilder::raw`] content, read as the
    /// page is pushed; every form's and tiling pattern's content, read as it
    /// is added; and the procedure of every colour glyph a run drew, read at
    /// `finish`. Joined there to what the builder's own calls drew.
    shown: BTreeMap<FontNumber, BTreeSet<u32>>,
    /// Where such content showed text before selecting a font of its own,
    /// the characters that text is in UTF-16: a form, pattern or glyph
    /// procedure is drawn in whatever font is current where it is drawn,
    /// which may be any, so every embedded font keeps every glyph its codes
    /// reach, and a CJK font the document names states these characters'
    /// widths.
    shown_inherited: Option<BTreeSet<u32>>,
    /// Colour faces, written as Type 3 fonts at `finish`, once the glyphs
    /// their runs drew and the codes those took are known.
    colour_fonts: Vec<ColourFont>,
    subset_fonts: bool,
    /// Fonts written whole because a subset could not be built, gathered at
    /// `finish` and handed back by `finish_reporting`.
    embedded_whole: Vec<EmbeddedWhole>,
    info: Dict,
    outline: Vec<OutlineEntry>,
    /// Named destinations (12.3.2.3): each name, the zero-based page it
    /// resolves to and the view. Written at `finish` as the catalog's
    /// `/Names /Dests` tree, because a page index resolves to a reference only
    /// once every page exists.
    ///
    /// A `BTreeMap`, so the tree's entries are in one order however they were
    /// registered — which is also the byte order 7.9.6 sorts keys in.
    destinations: BTreeMap<Vec<u8>, (u32, DestKind)>,
    /// The page that each [`Target::Place`] is on, and the view.
    places: BTreeMap<Scoped, (u32, DestKind)>,
    /// Each registered `/Separation` space by resource name: its colorant
    /// and the space's own object, for a `/DeviceN`'s `/Colorants` to name.
    separations: BTreeMap<Vec<u8>, (Vec<u8>, ObjRef)>,
    /// Every colorant a `/Separation` array has been written for, with the
    /// alternate and tint transform the first one gave it. Never forgotten
    /// when a resource name is reused, because a page begun before still
    /// names the earlier array and it is still in the file — which is what
    /// ISO 19005-2 6.2.4.4 holds every later array of that name to.
    inks: BTreeMap<Vec<u8>, (DeviceSpace, Function)>,
    /// Optional content groups (8.11.2.1), in the order they were added —
    /// the order `/OCGs` and `/Order` list them in — and whether the default
    /// configuration shows each.
    layers: Vec<(ObjRef, bool)>,
    /// What else is said of them.
    layering: layers::Layering,
    /// The version the header declares when no profile decides it. Fixed at
    /// construction, because text strings are encoded for it as they arrive
    /// (see [`DocumentBuilder::with_version`]).
    version: (u8, u8),
    /// The ISO 19005 profile this document is written under, if any.
    profile: Option<ArchivalProfile>,
    /// Every call that profile refused, in the order they were made.
    refusals: Vec<ArchivalRefusal>,
    /// Which builder this is, for the handles it gives out to carry.
    serial: BuilderSerial,
    /// The scope of the keys and orders that are given from here on
    /// ([`DocumentBuilder::scope`]).
    numbers: Numbers,
    /// Structure elements the last pushed page left open, which the next page
    /// begun reopens, and how many refused opens were outstanding with them.
    /// See [`PageBuilder::open_tag`].
    carried: Vec<CarriedTag>,
    carried_refused: usize,
    /// The next key an element carried over a page break takes.
    next_carry: u64,
    /// What was said of the structure between two pages, by how many pages there
    /// were: of a document that goes to no sink yet, whose elements are written
    /// at `finish`. See [`DocumentBuilder::end_elements`].
    said: BTreeMap<usize, Vec<structure::Said>>,
    /// The catalog's `/Lang`. See [`DocumentBuilder::set_language`].
    language: Option<String>,
    /// The structure tree root's `/RoleMap` (14.7.3), custom type to the type
    /// it stands for. See [`DocumentBuilder::map_role`].
    role_map: BTreeMap<Vec<u8>, Vec<u8>>,
    /// Structure namespaces (ISO 32000-2 14.7.4), in the order they were
    /// registered, which is the order `/Namespaces` lists them in. See
    /// [`DocumentBuilder::add_namespace`].
    namespaces: Vec<StructNamespace>,
    /// The catalog's `/AF`. See [`DocumentBuilder::associate_file`].
    associated: Vec<NewAssociatedFile>,
    /// The structure tree root's `/AF`. See
    /// [`DocumentBuilder::associate_file_with_structure`].
    structure_associated: Vec<NewAssociatedFile>,
    /// The catalog's `/Extensions` (7.12), empty until something is declared.
    /// See [`DocumentBuilder::declare_extension`].
    extensions: Dict,
    /// Where the document goes as it is built, where it does
    /// ([`DocumentBuilder::stream_to`]): it has none of [`Self::pages`] then,
    /// and of [`Self::objects`] those since the last page.
    stream: Option<Box<stream::Stream>>,
}

impl Default for DocumentBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl DocumentBuilder {
    /// The table a [`Name`] of this builder is a number of, which a projection
    /// of the facade spells names by.
    #[doc(hidden)]
    pub fn name_table(&self) -> Arc<NameTable> {
        Arc::clone(&self.names)
    }

    /// An empty document.
    #[must_use]
    pub fn new() -> DocumentBuilder {
        DocumentBuilder {
            names: Arc::new(NameTable::new()),
            objects: ObjectSet::new(),
            // 1 and 2 are reserved for the catalog and the page tree.
            next: 3,
            pages: Vec::new(),
            resources: ResourceSet::default(),
            groups: BTreeSet::new(),
            placed: Vec::new(),
            jbig2_globals: BTreeMap::new(),
            composite: BTreeMap::new(),
            embedded: Vec::new(),
            cid_fonts: Vec::new(),
            simple_fonts: Vec::new(),
            cjk_fonts: Vec::new(),
            drawn: BTreeMap::new(),
            silent: BTreeMap::new(),
            shown: BTreeMap::new(),
            shown_inherited: None,
            colour_fonts: Vec::new(),
            subset_fonts: true,
            embedded_whole: Vec::new(),
            info: Dict::new(),
            outline: Vec::new(),
            destinations: BTreeMap::new(),
            places: BTreeMap::new(),
            separations: BTreeMap::new(),
            inks: BTreeMap::new(),
            layers: Vec::new(),
            layering: layers::Layering::default(),
            version: WriteOptions::default().version,
            profile: None,
            refusals: Vec::new(),
            serial: BuilderSerial::next(),
            numbers: Numbers::default(),
            carried: Vec::new(),
            carried_refused: 0,
            next_carry: 0,
            said: BTreeMap::new(),
            language: None,
            role_map: BTreeMap::new(),
            namespaces: Vec::new(),
            associated: Vec::new(),
            structure_associated: Vec::new(),
            extensions: Dict::new(),
            stream: None,
        }
    }

    /// Maps a structure type of the caller's own to the type it stands for,
    /// in the structure tree root's `/RoleMap` (14.7.3).
    ///
    /// This is what lets a producer keep its own vocabulary — an EPUB's
    /// `section` or `em` — and still say what each name *is* to a reader that
    /// knows only the standard set: the element is written as `/S /section`
    /// and read as a `/Sect`. A mapping may go through another custom type,
    /// and ISO 14289-1 7.1 asks only that it end at a standard one.
    ///
    /// Returns false, mapping nothing, when the mapping would be one a reader
    /// cannot use:
    ///
    /// - `custom` is itself one of [`STANDARD_STRUCTURE_TYPES`] — ISO 14289-1
    ///   7.1: *"Standard tags defined in ISO 32000-1:2008, 14.8.4, shall not
    ///   be remapped"*, and a `/P` that means something else is a paragraph
    ///   to every reader that skips the map;
    /// - either name is empty, or the two are the same name;
    /// - `custom` is already mapped to something else — the first statement
    ///   stands, and mapping it again to the same type is accepted;
    /// - the mapping would close a loop, which a reader can only cut
    ///   somewhere arbitrary (this crate's reports `RoleMapLoop`);
    /// - [`crate::limits::MAX_DICT_ENTRIES`] types are mapped already — the
    ///   most entries of one dictionary this crate's parser keeps, so a
    ///   `/RoleMap` past it would be written and partly dropped on read, and
    ///   an element of a dropped type would read as non-standard in a
    ///   document claiming `/Marked true`.
    ///
    /// Written only when the document has a structure tree to hold it.
    ///
    /// A book that has its own words for its parts, and a reader that has not:
    ///
    /// ```
    /// # use tinker_pdf_cos::DocumentBuilder;
    /// let mut builder = DocumentBuilder::new();
    /// assert!(builder.map_role(b"chapter", b"Sect") && builder.map_role(b"prologue", b"chapter"));
    /// assert!(!builder.map_role(b"chapter", b"Part"), "it is a section already");
    /// assert!(!builder.map_role(b"P", b"Sect"), "a paragraph is one to everybody");
    /// builder.add_page(200.0, 100.0, |page| {
    ///     page.tagged(b"prologue", |page| page.tagged(b"P", |page| page.raw(b"20 40 90 9 re f")));
    /// });
    /// # let file = builder.finish();
    /// # let holds = |text: &str| file.windows(text.len()).any(|part| part == text.as_bytes());
    /// # assert!(holds("/RoleMap <</chapter /Sect/prologue /chapter>>"));
    /// ```
    pub fn map_role(&mut self, custom: &[u8], standard: &[u8]) -> bool {
        if custom.is_empty()
            || standard.is_empty()
            || custom == standard
            || is_standard_structure_type(custom)
        {
            return false;
        }
        if let Some(existing) = self.role_map.get(custom) {
            return existing == standard;
        }
        if self.role_map.len() >= crate::limits::MAX_DICT_ENTRIES {
            return false;
        }
        // Follow the target's own mappings: a chain that comes back to
        // `custom` is a loop. Bounded by the map's size, since an acyclic
        // chain visits each entry once.
        let mut at = standard;
        for _ in 0..=self.role_map.len() {
            if at == custom {
                return false;
            }
            match self.role_map.get(at) {
                Some(next) => at = next,
                None => break,
            }
        }
        self.role_map.insert(custom.to_vec(), standard.to_vec());
        true
    }

    /// Registers a structure namespace (ISO 32000-2 14.7.4), named by `uri`,
    /// for [`Tag::namespace`] to put elements in.
    ///
    /// A namespace says which vocabulary an element's type is from, so that
    /// a producer's `section` and another's are not the same word by
    /// accident, and gives that vocabulary its own role map
    /// ([`DocumentBuilder::map_role_in`]). [`PDF_1_7_NAMESPACE`],
    /// [`PDF_2_0_NAMESPACE`] and [`MATHML_NAMESPACE`] are the namespaces ISO
    /// 32000-2 names; any other URI is a namespace of the caller's own.
    ///
    /// Written as a namespace dictionary (Table 356) listed in the structure
    /// tree root's `/Namespaces` (Table 354), whether or not an element ends
    /// up in it — the errata make every `/NS` an entry of that array, and a
    /// namespace registered and unused costs one small object.
    ///
    /// The same URI twice is one namespace, and the second call hands back
    /// the first's handle. Returns `None`, registering nothing, when:
    ///
    /// - the document declares a version before 2.0 — `/NS` and
    ///   `/Namespaces` are PDF 2.0 keys, and a 1.7 reader is owed nothing it
    ///   can read (see [`DocumentBuilder::with_version`]);
    /// - `uri` is empty, which Table 356's required `/NS` cannot be;
    /// - as many namespaces are registered as [`crate::limits::MAX_ARRAY_LEN`],
    ///   the most `/Namespaces` entries this crate's reader keeps.
    ///
    /// Elements of HTML's kinds, which the document says are HTML's:
    ///
    /// ```
    /// # use tinker_pdf_cos::{DocumentBuilder, Tag};
    /// let html = "http://www.w3.org/1999/xhtml";
    /// let mut builder = DocumentBuilder::with_version(2, 0);
    /// let of_html = builder.add_namespace(html).ok_or("no namespaces")?;
    /// assert_eq!(builder.add_namespace(html), Some(of_html));
    /// builder.add_page(200.0, 100.0, |page| {
    ///     let section = Tag::new(b"section").namespace(of_html);
    ///     page.tagged_with(&section, |page| page.raw(b"20 40 90 9 re f"));
    /// });
    /// assert_eq!(DocumentBuilder::new().add_namespace(html), None); // Of PDF 1.7.
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn add_namespace(&mut self, uri: &str) -> Option<NamespaceId> {
        if self.declared_version() < (2, 0) || uri.is_empty() {
            return None;
        }
        let index = match self.namespaces.iter().position(|ns| ns.uri == uri) {
            Some(at) => at,
            None => {
                if self.namespaces.len() >= crate::limits::MAX_ARRAY_LEN {
                    return None;
                }
                self.namespaces.push(StructNamespace {
                    uri: uri.to_owned(),
                    role_map: BTreeMap::new(),
                });
                self.namespaces.len() - 1
            }
        };
        Some(NamespaceId {
            builder: self.serial,
            index: u32::try_from(index).ok()?,
        })
    }

    /// Declares a developer extension in the catalog's `/Extensions` (7.12):
    /// that the document uses something its version of the standard does not
    /// define, by the prefix, version and level its developer registered.
    ///
    /// Returns whether the document declares it: true, adding nothing, where
    /// it already did. A second extension under a prefix makes the prefix's
    /// value an array in a document declaring 2.0 or later; below 2.0 a
    /// prefix holds one, so the first stands and this returns false. False
    /// too, declaring nothing, for an extension stating no base version or
    /// level, one whose base version is later than the version the document
    /// declares ([`DocumentBuilder::with_version`]), and a prefix that is
    /// empty or `Type`.
    ///
    /// `/URL` and `/ExtensionRevision` are PDF 2.0 entries, written only in a
    /// document declaring it.
    ///
    /// Two extensions of one developer's, for which PDF 2.0 has room:
    ///
    /// ```
    /// # use tinker_pdf_cos::{extensions, CosDocument, DeveloperExtension, DocumentBuilder};
    /// let seals = DeveloperExtension::new("ACME", (2, 0), 1);
    /// let mut builder = DocumentBuilder::with_version(2, 0);
    /// builder.add_page(200.0, 100.0, |_| {});
    /// assert!(builder.declare_extension(&seals));
    /// assert!(builder.declare_extension(&DeveloperExtension::new("ACME", (2, 0), 2)));
    /// assert_eq!(extensions(&CosDocument::open(builder.finish())?).len(), 2);
    ///
    /// assert!(!DocumentBuilder::new().declare_extension(&seals), "it extends PDF 2.0");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn declare_extension(&mut self, extension: &DeveloperExtension) -> bool {
        let version = self.declared_version();
        crate::extensions::declare(
            &mut self.extensions,
            extension,
            version,
            &self.names,
            // Nothing this builder holds here is a reference: every entry is
            // one it wrote, and 7.12.1 makes each a direct object.
            &|object| std::sync::Arc::new(object.clone()),
        )
    }

    /// Associates `file` with the document as a whole: the catalog's `/AF`
    /// (ISO 32000-2 14.13.1 as the approved errata quote it — *"an AF entry
    /// that shall be an array of file specification dictionaries … that
    /// contain an AFRelationship entry"*). Each call adds one, in order.
    ///
    /// Associated files are a PDF 2.0 feature that ISO 19005-3 carried on 1.7
    /// first, and the Arlington model gives `/AF` both origins. So returns
    /// false, adding nothing, when:
    ///
    /// - the document declares a version before 2.0 and is not written under
    ///   ISO 19005-3 ([`ArchivalPart::Three`]);
    /// - it is written under any other part, which records
    ///   [`ArchivalRefusal::AssociatedFile`];
    /// - [`NewAssociatedFile::is_writable`] refuses the file.
    ///
    /// The text that a document was made of, for whoever has to change it:
    ///
    /// ```
    /// # use tinker_pdf_cos::{DocumentBuilder, FileRelationship, NewAssociatedFile};
    /// let source = || {
    ///     let kind = FileRelationship::Source;
    ///     NewAssociatedFile::new("rules.md", "text/markdown", kind, b"# Harbour rules\n".to_vec())
    /// };
    /// let mut builder = DocumentBuilder::with_version(2, 0);
    /// builder.add_page(200.0, 100.0, |_| {});
    /// assert!(builder.associate_file(source()));
    /// # let file = builder.finish();
    /// # assert!(file.windows(23).any(|part| part == b"/AFRelationship /Source"));
    ///
    /// assert!(!DocumentBuilder::new().associate_file(source()), "PDF 1.7 has no such files");
    /// ```
    pub fn associate_file(&mut self, file: NewAssociatedFile) -> bool {
        if !self.associated_files_allowed() {
            if self.profile.is_some() {
                self.refuse(ArchivalRefusal::AssociatedFile);
            }
            return false;
        }
        if !file.is_writable() {
            return false;
        }
        self.associated.push(file);
        true
    }

    /// Associates `file` with the document's logical structure as a whole:
    /// the structure tree root's `/AF` (ISO 32000-2 14.13; the Arlington
    /// model lists `StructTreeRoot` among `/AF`'s holders). Each call adds
    /// one, in order.
    ///
    /// **Written only with the tree.** A document whose pages tag nothing has
    /// no structure tree root, and writing one to hold these would claim a
    /// logical structure the document does not have — `/MarkInfo /Marked
    /// true` comes with the root — so the files are then not written at all.
    /// Tag something, or associate the file with the document
    /// ([`DocumentBuilder::associate_file`]).
    ///
    /// Returns false, adding nothing, where
    /// [`DocumentBuilder::associate_file`] would, for the same reasons.
    ///
    /// What the tags of a document mean, in the words of whoever chose them:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     CosDocument, DocumentBuilder, DocumentEditor, FileRelationship, NewAssociatedFile,
    /// # };
    /// let kind = FileRelationship::Schema;
    /// let words =
    ///     NewAssociatedFile::new("tags.txt", "text/plain", kind, b"note: beside it".to_vec());
    /// let mut builder = DocumentBuilder::with_version(2, 0);
    /// assert!(builder.associate_file_with_structure(words));
    /// builder.add_page(200.0, 100.0, |page| {
    ///     page.tagged(b"P", |page| page.raw(b"20 40 90 9 re f"));
    /// });
    /// let editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// assert!(editor.object_at("/Root/StructTreeRoot/AF/0").is_ok());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn associate_file_with_structure(&mut self, file: NewAssociatedFile) -> bool {
        if !self.associated_files_allowed() {
            if self.profile.is_some() {
                self.refuse(ArchivalRefusal::AssociatedFile);
            }
            return false;
        }
        if !file.is_writable() || self.structure_associated.len() >= crate::limits::MAX_ARRAY_LEN {
            return false;
        }
        self.structure_associated.push(file);
        true
    }

    /// Whether something may have all of `files`; the refusal of a profile that
    /// has none is recorded.
    fn admits_files(&mut self, files: &[NewAssociatedFile]) -> bool {
        if files.is_empty() {
            return true;
        }
        let is_allowed = self.associated_files_allowed();
        if !is_allowed && self.profile.is_some() {
            self.refuse(ArchivalRefusal::AssociatedFile);
        }
        is_allowed
            && files.len() <= crate::limits::MAX_ARRAY_LEN
            && files.iter().all(NewAssociatedFile::is_writable)
    }

    /// Whether this document may carry associated files: one declaring 2.0
    /// or later with no profile, or one under ISO 19005-3.
    fn associated_files_allowed(&self) -> bool {
        match &self.profile {
            None => self.declared_version() >= (2, 0),
            Some(profile) => profile.part == ArchivalPart::Three,
        }
    }

    /// Writes one associated file — its embedded file stream, then its file
    /// specification — and returns the specification, for an `/AF` array.
    fn write_associated_file(&mut self, file: &NewAssociatedFile) -> ObjRef {
        let version = self.declared_version();
        let mut params = Dict::new();
        params.insert(
            self.names.intern(b"Size"),
            Object::Int(i64::try_from(file.data.len()).unwrap_or(i64::MAX)),
        );
        params.insert(
            self.names.intern(b"CheckSum"),
            Object::String(PdfString::hex(
                tinker_pdf_crypto::md5::md5(&file.data).to_vec(),
            )),
        );
        let mut stream = Dict::new();
        stream.insert(Name::TYPE, Object::Name(self.names.intern(b"EmbeddedFile")));
        stream.insert(
            self.names.intern(b"Subtype"),
            Object::Name(self.names.intern(file.mime_type.as_bytes())),
        );
        stream.insert(self.names.intern(b"Params"), Object::Dict(params));
        let stream_ref = self.allocate();
        self.objects.insert_stream(
            stream_ref.num,
            StreamData {
                dict: stream,
                data: file.data.clone(),
            },
        );

        let mut ef = Dict::new();
        ef.insert(self.names.intern(b"F"), Object::Ref(stream_ref));
        ef.insert(self.names.intern(b"UF"), Object::Ref(stream_ref));
        let mut spec = Dict::new();
        spec.insert(Name::TYPE, Object::Name(self.names.intern(b"Filespec")));
        spec.insert(
            self.names.intern(b"F"),
            Object::String(PdfString::literal(byte_file_name(&file.filename))),
        );
        spec.insert(
            self.names.intern(b"UF"),
            Object::String(encode_text_string(&file.filename, version)),
        );
        if let Some(description) = &file.description {
            spec.insert(
                self.names.intern(b"Desc"),
                Object::String(encode_text_string(description, version)),
            );
        }
        spec.insert(self.names.intern(b"EF"), Object::Dict(ef));
        spec.insert(
            self.names.intern(b"AFRelationship"),
            Object::Name(self.names.intern(file.relationship.name())),
        );
        if let Some(encryption) = &file.encryption {
            let payload = encryption.dictionary(|name| self.names.intern(name));
            spec.insert(self.names.intern(b"EP"), Object::Dict(payload));
        }
        let spec_ref = self.allocate();
        self.objects.insert(spec_ref.num, Object::Dict(spec));
        spec_ref
    }

    /// Writes `files` and returns the `/AF` array naming them.
    fn write_associated_files(&mut self, files: &[NewAssociatedFile]) -> Object {
        Object::Array(
            files
                .iter()
                .map(|file| Object::Ref(self.write_associated_file(file)))
                .collect(),
        )
    }

    /// The index of a namespace this builder registered.
    fn own_namespace(&self, namespace: NamespaceId) -> Option<usize> {
        let index = namespace.index as usize;
        (namespace.builder == self.serial && index < self.namespaces.len()).then_some(index)
    }

    /// Maps the type `custom` of `namespace` to the type `target` of
    /// `target_namespace`, in `namespace`'s `/RoleMapNS` (ISO 32000-2 Table
    /// 356) — the namespaced form of [`DocumentBuilder::map_role`], written as
    /// the `[/target ns]` pair the errata's 14.8.6.2 EXAMPLE 1 shows.
    ///
    /// Returns false, mapping nothing, when the mapping is one a reader
    /// cannot use or a conforming document may not contain:
    ///
    /// - either handle is from another builder, or either name is empty;
    /// - the two namespaces are one — *"Within a given explicitly provided
    ///   namespace, structure types shall not be role mapped to other
    ///   structure types in the same namespace"*, as veraPDF's published rule
    ///   8.2.4-3 quotes ISO 14289-2;
    /// - `namespace` is a standard structure namespace and `target_namespace`
    ///   is not — veraPDF's rule 8.2.4-4 permits mapping a standard type only
    ///   *"to another standard namespace"*;
    /// - `target_namespace` is [`PDF_1_7_NAMESPACE`] and `target` is not one
    ///   of the [`STANDARD_STRUCTURE_TYPES`] that namespace defines;
    /// - `custom` is already mapped in `namespace` to something else — the
    ///   first statement stands, and the same mapping again is accepted;
    /// - the mapping would close a loop through any namespace's map;
    /// - `namespace`'s map holds [`crate::limits::MAX_DICT_ENTRIES`] types
    ///   already, the most entries of one dictionary this crate's parser
    ///   keeps — [`DocumentBuilder::map_role`]'s reason.
    ///
    /// Two words of a vocabulary of the caller's own, each as what PDF 2.0 has for it:
    ///
    /// ```
    /// # use tinker_pdf_cos::{DocumentBuilder, Tag, PDF_2_0_NAMESPACE};
    /// let mut builder = DocumentBuilder::with_version(2, 0);
    /// let own = builder.add_namespace("https://example.org/books").ok_or("no namespaces")?;
    /// let standard = builder.add_namespace(PDF_2_0_NAMESPACE).ok_or("no namespaces")?;
    /// for (word, kind) in [(&b"epigraph"[..], &b"BlockQuote"[..]), (b"endnote", b"FENote")] {
    ///     assert!(builder.map_role_in(own, word, kind, standard));
    /// }
    /// assert!(!builder.map_role_in(own, b"motto", b"epigraph", own), "within one vocabulary");
    /// builder.add_page(200.0, 100.0, |page| {
    ///     let epigraph = Tag::new(b"epigraph").namespace(own);
    ///     page.tagged_with(&epigraph, |page| page.raw(b"20 40 90 9 re f"));
    /// });
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn map_role_in(
        &mut self,
        namespace: NamespaceId,
        custom: &[u8],
        target: &[u8],
        target_namespace: NamespaceId,
    ) -> bool {
        let (Some(from), Some(to)) = (
            self.own_namespace(namespace),
            self.own_namespace(target_namespace),
        ) else {
            return false;
        };
        if custom.is_empty() || target.is_empty() || from == to {
            return false;
        }
        let standard = |at: usize| is_standard_namespace(&self.namespaces[at].uri);
        if standard(from) && !standard(to) {
            return false;
        }
        if self.namespaces[to].uri == PDF_1_7_NAMESPACE && !is_standard_structure_type(target) {
            return false;
        }
        let Ok(to_index) = u32::try_from(to) else {
            return false;
        };
        if let Some(existing) = self.namespaces[from].role_map.get(custom) {
            return existing.0 == target && existing.1 == to_index;
        }
        if self.namespaces[from].role_map.len() >= crate::limits::MAX_DICT_ENTRIES {
            return false;
        }
        // Follow the target's own mappings, across namespaces: one that comes
        // back to `custom` in `namespace` is a loop. Bounded by the number of
        // entries in every map, since an acyclic chain visits each once.
        let entries: usize = self.namespaces.iter().map(|ns| ns.role_map.len()).sum();
        let mut at = (target, to);
        for _ in 0..=entries {
            if at.0 == custom && at.1 == from {
                return false;
            }
            match self.namespaces[at.1].role_map.get(at.0) {
                Some((next, ns)) => at = (next.as_slice(), *ns as usize),
                None => break,
            }
        }
        self.namespaces[from]
            .role_map
            .insert(custom.to_vec(), (target.to_vec(), to_index));
        true
    }

    /// The document's natural language, written as the catalog's `/Lang`
    /// (14.9.2.3 in ISO 32000-1's numbering): the language of every piece of
    /// text that no structure element or marked-content sequence states one
    /// for.
    ///
    /// A language tag, or the empty string for a language that is not known —
    /// see [`is_language_tag`]. It is the caller's statement and is written as
    /// given. Under an [`ArchivalProfile`] that states its own language, the
    /// profile's is written instead, since that is the one its level A claim
    /// was checked against.
    pub fn set_language(&mut self, language: &str) {
        self.language = Some(language.to_owned());
    }

    /// An empty document whose header declares PDF `major.minor` (7.5.2).
    ///
    /// [`DocumentBuilder::new`] declares the writer's default, 1.7. The
    /// version is fixed here rather than settable later because it decides how
    /// text is encoded (7.9.2.2): a document declaring 2.0 or later may carry
    /// a text string as UTF-8, and one declaring less may not, so an `/Info`
    /// entry set before a change of version would be encoded for the wrong
    /// one.
    ///
    /// Declaring a version is not conforming to it. Nothing this builder
    /// writes is refused by 2.0, but 2.0 deprecates some of it — `/Info`
    /// beyond the two dates (14.3.3), an unembedded standard font (9.6.2.2)
    /// — and those are still written when asked for.
    ///
    /// An [`ArchivalProfile`] decides the version itself, because each part
    /// of ISO 19005 names one; [`DocumentBuilder::archival`] ignores this.
    ///
    /// A title in Japanese, which PDF 2.0 has in UTF-8:
    ///
    /// ```
    /// # use tinker_pdf_cos::{metadata, CosDocument, DocumentBuilder};
    /// let mut builder = DocumentBuilder::with_version(2, 0);
    /// builder.set_info(b"Title", "港の規則");
    /// builder.add_page(200.0, 100.0, |_| {});
    /// let doc = CosDocument::open(builder.finish())?;
    /// assert_eq!(doc.header_version().as_deref(), Some("2.0"));
    /// assert_eq!(metadata(&doc).title.as_deref(), Some("港の規則"));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn with_version(major: u8, minor: u8) -> DocumentBuilder {
        DocumentBuilder {
            version: (major, minor),
            ..DocumentBuilder::new()
        }
    }

    /// The version the header will declare: the profile's part's, or the one
    /// this builder was made with.
    fn declared_version(&self) -> (u8, u8) {
        self.profile
            .as_ref()
            .map_or(self.version, |profile| profile.part.version())
    }

    fn allocate(&mut self) -> ObjRef {
        let r = ObjRef::new(self.next, 0);
        self.next = self.next.saturating_add(1);
        r
    }

    /// Registers one of the standard 14 fonts under a resource name.
    ///
    /// A standard font needs no `/Widths` and no embedded program, which is
    /// what makes it the right choice for a fixture: the reader supplies the
    /// metrics.
    ///
    /// Its codes are `/WinAnsiEncoding`'s, and those of Symbol and
    /// ZapfDingbats the font's own (Annex D.5, D.6): no other encoding names
    /// their glyphs, so the dictionary states none (Table 109).
    ///
    /// **Refused under an [`ArchivalProfile`]**, which is the whole of what
    /// ISO 19005 6.3.4 says about the standard 14: it has no list of them.
    /// Returns whether the font was registered, so a profiled caller finds out
    /// at this call rather than at validation; [`Self::refusals`] says why.
    pub fn add_base_font(&mut self, resource: &[u8], base_font: &[u8]) -> bool {
        if self.refuses_unembedded_font(resource) {
            return false;
        }
        let font = self.base_font(base_font);
        self.name_font(resource, font, None);
        true
    }

    /// [`DocumentBuilder::add_base_font`]'s font, which no name stands for yet.
    fn base_font(&mut self, base_font: &[u8]) -> ObjRef {
        let r = self.allocate();
        let mut dict = Dict::new();
        dict.insert(Name::TYPE, Object::Name(self.names.intern(b"Font")));
        dict.insert(
            self.names.intern(b"Subtype"),
            Object::Name(self.names.intern(b"Type1")),
        );
        dict.insert(
            self.names.intern(b"BaseFont"),
            Object::Name(self.names.intern(base_font)),
        );
        let own = std::str::from_utf8(base_font)
            .ok()
            .and_then(Standard14::built_in_encoding_of);
        if own.is_none() {
            dict.insert(
                self.names.intern(b"Encoding"),
                Object::Name(self.names.intern(b"WinAnsiEncoding")),
            );
        }
        self.objects.insert(r.num, Object::Dict(dict));
        r
    }

    /// Has `resource` stand for `font` from here on, whatever font it stood
    /// for: for a composite font, with the code each of its glyphs is drawn by.
    fn name_font(&mut self, resource: &[u8], font: ObjRef, composite: Option<Codes>) {
        let names = (&mut self.resources, &mut self.composite);
        name_font(names, resource, font, composite);
    }

    /// A name that stands for `font`, which was registered as `resource`: that
    /// one, while it does, and otherwise one of the builder's own choice, given
    /// now ([`DocumentBuilder::text_font_name`]).
    fn name_of_font(&mut self, resource: &[u8], font: ObjRef, composite: Option<Codes>) -> Vec<u8> {
        if self.resources.font(resource) == Some(font.num) {
            return resource.to_vec();
        }
        let name = self.text_font_name();
        self.name_font(&name, font, composite);
        name
    }

    /// Registers one of the standard 14 under an `/Encoding` the caller wrote
    /// (9.6.6.1, Table 114).
    ///
    /// `names` are glyph names, one per code, starting at `first_code`; a
    /// `/Differences` array is written from them and a `/Widths` array from
    /// `widths`, in the thousandths of an em 9.6.2.1 measures in.
    ///
    /// **Why a caller wants this at all**: a simple font maps one byte to one
    /// glyph, and `WinAnsiEncoding` reaches 224 characters. A producer with
    /// text outside that set has three options — embed a font, write a
    /// composite one, or name the glyphs it wants — and only the third is
    /// available before there is a font program to embed. The Adobe Glyph
    /// List's algorithmic `uniXXXX` form names any character in the basic
    /// multilingual plane, and 9.10.2's second step resolves a code through
    /// `/Differences` to a name and the name to a character, which is what
    /// makes the **text** of such a run extractable even where the standard
    /// face has no **glyph** for it.
    ///
    /// That asymmetry is the point and it is not hidden: the page shows the
    /// notdef the face actually has, and the caller is expected to say so.
    ///
    /// Returns false, registering nothing, when `names` and `widths` are
    /// different lengths, when either is empty, or when the last code would be
    /// past 255 — each of which would write a font dictionary whose arrays
    /// disagree with each other.
    ///
    /// Three letters of Greek in a font that everybody has, which are read as what they are:
    ///
    /// ```
    /// # use tinker_pdf_cos::{font, pages, CosDocument, DocumentBuilder};
    /// let mut builder = DocumentBuilder::new();
    /// let names = ["alpha", "beta", "gamma"];
    /// assert!(builder.add_named_font(b"Greek", b"Times-Roman", 1, &names, &[523, 549, 411]));
    /// assert!(!builder.add_named_font(b"Short", b"Times-Roman", 1, &names, &[523]));
    /// builder.add_page(200.0, 100.0, |page| {
    ///     page.encoded_text(b"Greek", 12.0, 20.0, 40.0, (0.0, 0.0), &[1, 2, 3], "αβγ");
    /// });
    /// let doc = CosDocument::open(builder.finish())?;
    /// let page = pages::at(&doc, 0).ok_or("no page")?;
    /// let resources = page.resources.as_deref().ok_or("no resources")?;
    /// let fonts = font::from_resources(&doc, resources);
    /// let greek = fonts.get(&doc.intern(b"Greek")).ok_or("no font")?;
    /// let text: String = greek.decode(&[1, 2, 3]).into_iter().map(|code| code.text).collect();
    /// assert_eq!(text, "αβγ");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn add_named_font(
        &mut self,
        resource: &[u8],
        base_font: &[u8],
        first_code: u8,
        names: &[&str],
        widths: &[u16],
    ) -> bool {
        // A named encoding over one of the standard 14 is still one of the
        // standard 14, and still has no embedded program.
        if self.refuses_unembedded_font(resource) {
            return false;
        }
        if names.is_empty() || names.len() != widths.len() {
            return false;
        }
        let Ok(count) = u8::try_from(names.len() - 1) else {
            return false;
        };
        let Some(last_code) = first_code.checked_add(count) else {
            return false;
        };

        let r = self.allocate();
        let mut dict = Dict::new();
        dict.insert(Name::TYPE, Object::Name(self.names.intern(b"Font")));
        dict.insert(
            self.names.intern(b"Subtype"),
            Object::Name(self.names.intern(b"Type1")),
        );
        dict.insert(
            self.names.intern(b"BaseFont"),
            Object::Name(self.names.intern(base_font)),
        );

        let mut differences = Vec::with_capacity(names.len() + 1);
        differences.push(Object::Int(i64::from(first_code)));
        for name in names {
            differences.push(Object::Name(self.names.intern(name.as_bytes())));
        }
        let mut encoding = Dict::new();
        encoding.insert(Name::TYPE, Object::Name(self.names.intern(b"Encoding")));
        encoding.insert(
            self.names.intern(b"Differences"),
            Object::Array(differences),
        );
        dict.insert(self.names.intern(b"Encoding"), Object::Dict(encoding));

        dict.insert(
            self.names.intern(b"FirstChar"),
            Object::Int(i64::from(first_code)),
        );
        dict.insert(
            self.names.intern(b"LastChar"),
            Object::Int(i64::from(last_code)),
        );
        dict.insert(
            self.names.intern(b"Widths"),
            Object::Array(widths.iter().map(|w| Object::Int(i64::from(*w))).collect()),
        );

        self.objects.insert(r.num, Object::Dict(dict));
        self.name_font(resource, r, None);
        true
    }

    /// Registers a simple font, embedding its program (9.6, 9.9): a TrueType
    /// font over `glyf` outlines, and a Type 1 font over CFF ones, bare or in
    /// an OpenType wrapper (Table 126).
    ///
    /// A document using only the standard 14 relies on the reader having them;
    /// one that embeds its font carries everything it needs, which is the
    /// difference between a file that renders the same everywhere and one that
    /// renders the same where the fonts happen to match.
    ///
    /// Its codes are `WinAnsiEncoding`'s. A Type 1 font's reader finds a glyph
    /// by the name the program's charset gives it (9.6.5.2), so a code whose
    /// glyph goes by another name than the encoding has for it is given that
    /// name in `/Differences`, and the font then says in `/ToUnicode` what its
    /// codes read as.
    ///
    /// Widths are the font program's own, scaled into the thousandths PDF
    /// measures in, so they agree with the outlines a renderer will draw — a
    /// `/Widths` array that disagrees with the glyphs is how text ends up
    /// overlapping itself.
    ///
    /// Returns false when the bytes are no program this can read, rather than
    /// writing a font dictionary pointing at nothing.
    ///
    /// The program is cut down to what the document draws, unless
    /// [`DocumentBuilder::set_subset_fonts`] says otherwise.
    ///
    /// A variable face is embedded as it is, and every reader draws it at its
    /// default instance, except one whose outlines are only in `CFF2`, which
    /// no `/FontFile` stream carries (9.9 Table 126 names `glyf` and `CFF `
    /// outlines): that face is embedded as its default instance, written with
    /// a `CFF ` table. [`DocumentBuilder::add_embedded_font_at`] embeds
    /// another instance.
    ///
    /// A page that looks the same wherever it is read:
    ///
    /// ```
    /// # use tinker_pdf_cos::{font, pages, CosDocument, DocumentBuilder};
    /// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
    /// # let program = std::fs::read(path)?;
    /// let mut builder = DocumentBuilder::new();
    /// assert!(builder.add_embedded_font(b"F", b"TwoColours", &program));
    /// assert!(!builder.add_embedded_font(b"G", b"Nothing", b"no font at all"));
    /// builder.add_page(200.0, 100.0, |page| page.text(b"F", 12.0, 20.0, 40.0, "A A"));
    /// let doc = CosDocument::open(builder.finish())?;
    /// let page = pages::at(&doc, 0).ok_or("no page")?;
    /// let fonts = font::from_resources(&doc, page.resources.as_deref().ok_or("no resources")?);
    /// let font = fonts.get(&doc.intern(b"F")).ok_or("no font")?;
    /// assert!(font.program().is_some());
    /// assert_eq!(font.width_of(u32::from(b'A')), (800.0, true));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn add_embedded_font(&mut self, resource: &[u8], base_font: &[u8], program: &[u8]) -> bool {
        match without_instance(program) {
            Some(program) => self.register_embedded_font(resource, base_font, program),
            None => false,
        }
    }

    /// Registers a TrueType or CFF font at one instance of a variable face,
    /// embedding the instance (9.6.6, 9.9).
    ///
    /// [`DocumentBuilder::add_embedded_font`] for the face's static instance
    /// at `instance` — a named instance, or user coordinates by axis tag —
    /// which `tinker_pdf_font::instantiate` writes with no variation table,
    /// its outlines, metrics and `OS/2`, `hhea` and `post` values those of the
    /// instance and `CFF2` outlines written as `CFF `. That instance is what
    /// the document embeds, and subsets, and what `/Widths` measures, so a
    /// reader draws the instance whether or not it reads variations at all. A
    /// face that does not vary is its own instance; a bare CFF program is one
    /// at any user coordinates and has no named instance.
    ///
    /// Returns false, registering nothing, where `add_embedded_font` does, for
    /// a named instance the face does not have, and for a face the instancer
    /// refuses.
    ///
    /// A font at a weight, which one that has no weights is at any, and by a name that it has not:
    ///
    /// ```
    /// # use tinker_pdf_cos::DocumentBuilder;
    /// use tinker_pdf_font::variation::{Instance, UserCoordinate};
    ///
    /// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
    /// # let program = std::fs::read(path)?;
    /// let bold = Instance::User(vec![UserCoordinate { tag: *b"wght", value: 700.0 }]);
    /// let mut builder = DocumentBuilder::new();
    /// assert!(builder.add_embedded_font_at(b"Bold", b"TwoColours-Bold", &program, &bold));
    /// assert!(builder.add_cid_font_at(b"Wide", b"TwoColours-Bold", &program, &bold));
    ///
    /// let third = Instance::Named(2);
    /// assert!(!builder.add_embedded_font_at(b"Third", b"TwoColours-Third", &program, &third));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn add_embedded_font_at(
        &mut self,
        resource: &[u8],
        base_font: &[u8],
        program: &[u8],
        instance: &Instance,
    ) -> bool {
        match at_instance(program, instance) {
            Some(program) => self.register_embedded_font(resource, base_font, program),
            None => false,
        }
    }

    /// [`DocumentBuilder::add_embedded_font`] over the program to embed.
    fn register_embedded_font(
        &mut self,
        resource: &[u8],
        base_font: &[u8],
        program: Vec<u8>,
    ) -> bool {
        let Some(font) = self.embed_font(resource, base_font, program) else {
            return false;
        };
        self.name_font(resource, font, None);
        true
    }

    /// The simple font [`DocumentBuilder::register_embedded_font`] registers,
    /// which no name stands for yet: `resource` is what a report calls it.
    fn embed_font(
        &mut self,
        resource: &[u8],
        base_font: &[u8],
        program: Vec<u8>,
    ) -> Option<ObjRef> {
        FontProgram::parse(&program)?;

        // Object numbers are reserved now, so page resources can name the
        // font; nothing is written until `finish`, because the subset depends
        // on what the document ends up drawing and that is not known yet.
        let file_ref = self.allocate();
        let descriptor_ref = self.allocate();
        let font_ref = self.allocate();

        self.embedded.push(Embedded {
            resource: resource.to_vec(),
            base_font: base_font.to_vec(),
            program,
            file_ref,
            descriptor_ref,
            font_ref,
        });
        Some(font_ref)
    }

    /// Registers a **composite** font, embedding its program (9.7).
    ///
    /// A Type0 font with `/Encoding /Identity-H`, which makes the two-byte code
    /// in a string the CID. Over a TrueType program the descendant is a
    /// CIDFontType2 with `/CIDToGIDMap /Identity`, which makes the CID the
    /// glyph index; over a CFF — bare, or the `CFF ` table of an OpenType
    /// face — it is a CIDFontType0, which reads the CID as the glyph index
    /// when the program is not CID-keyed and through its charset when it is
    /// (9.7.4.2), and then the code each glyph is written as is the CID its
    /// charset gives it. Either way [`PageBuilder::glyphs`] addresses a glyph
    /// by its index and the font says which code that is. That is the whole
    /// difference from [`DocumentBuilder::add_embedded_font`], and it is not a
    /// convenience: a simple font with `/WinAnsiEncoding` has no way to name a
    /// glyph the font's `cmap` does not reach from a character, and no way at
    /// all to distinguish two glyphs that stand for one character.
    ///
    /// `/W` comes from the font program's own `hmtx` and `/ToUnicode` from the
    /// text the caller says each glyph stands for. They are written at
    /// `finish`, because both depend on which glyphs the document ends up
    /// drawing.
    ///
    /// Returns false when the bytes are not a font this can read, for
    /// [`DocumentBuilder::add_embedded_font`]'s reason, and for a CID-keyed
    /// CFF whose charset is not one-to-one: a glyph whose CID another glyph
    /// also claims is one no code reaches.
    ///
    /// A variable face is embedded as `add_embedded_font` embeds it: as it
    /// is, or as its default instance where its outlines are only in `CFF2`.
    /// [`DocumentBuilder::add_cid_font_at`] embeds another instance.
    ///
    /// The second form of a letter, which no character leads to:
    ///
    /// ```
    /// # use tinker_pdf_cos::{DocumentBuilder, Glyph};
    /// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
    /// # let program = std::fs::read(path)?;
    /// let mut builder = DocumentBuilder::new();
    /// assert!(builder.add_cid_font(b"F", b"TwoColours", &program));
    /// let forms = [Glyph { id: 1, text: "A" }, Glyph { id: 2, text: "A" }];
    /// builder.add_page(200.0, 100.0, |page| {
    ///     assert!(page.glyphs(b"F", 12.0, 20.0, 40.0, &forms));
    /// });
    /// # let file = builder.finish();
    /// # assert!(file.windows(10).any(|part| part == b"<00010002>"));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn add_cid_font(&mut self, resource: &[u8], base_font: &[u8], program: &[u8]) -> bool {
        match without_instance(program) {
            Some(program) => self.register_cid_font(resource, base_font, program.into(), false),
            None => false,
        }
    }

    /// Registers a composite font at one instance of a variable face,
    /// embedding the instance (9.7).
    ///
    /// [`DocumentBuilder::add_cid_font`] for the face's static instance at
    /// `instance`, as [`DocumentBuilder::add_embedded_font_at`] makes it:
    /// `/W` measures the instance's advances, [`PageBuilder::glyphs`] and
    /// [`DocumentBuilder::glyph_run`] place glyphs by them, and the program
    /// embedded and subset is the instance. A `CFF2` face's instance is a
    /// CID-keyed CFF where the face has more than one Font DICT or `post`
    /// names no glyphs, each glyph's CID its index, and name-keyed otherwise,
    /// so either way a code is the glyph's index.
    ///
    /// Returns false, registering nothing, where `add_cid_font` does, for a
    /// named instance the face does not have, and for a face the instancer
    /// refuses.
    pub fn add_cid_font_at(
        &mut self,
        resource: &[u8],
        base_font: &[u8],
        program: &[u8],
        instance: &Instance,
    ) -> bool {
        match at_instance(program, instance) {
            Some(program) => self.register_cid_font(resource, base_font, program.into(), false),
            None => false,
        }
    }

    /// The composite font this document sets text in `program` with,
    /// registered the first time and found again after: the resource name to
    /// hand [`DocumentBuilder::glyph_run`] and
    /// [`DocumentBuilder::draw_on`]. It draws every glyph the program has;
    /// [`DocumentBuilder::simple_text_font`] is the smaller one to ask for
    /// first, which draws those a glyph name reaches.
    ///
    /// [`DocumentBuilder::add_cid_font`] for a caller that sets text wherever
    /// its document needs some and keeps no list of what it registered: every
    /// run in one program is drawn in one font, embedded once and subset to
    /// what the document draws, and a run in a program nothing has drawn in
    /// registers it. A program is one by its bytes, found at once where the
    /// caller hands the same `Arc` over, and a font `add_cid_font` registered
    /// over it is found as well. The name is this builder's own choice,
    /// `Text.` and a number, passing over the names already taken. The font's
    /// descriptor states the program's own figures (9.8.1 Table 120), and its
    /// `/W` each advance to a thousandth of a thousandth of an em, so a run
    /// at its shaper's positions is few strings and fewer corrections.
    ///
    /// `None`, registering nothing, for a program `add_cid_font` refuses and
    /// for one whose outlines are only in `CFF2`, which no document embeds: a
    /// caller hands an instance of it instead.
    ///
    /// A line that is set on a page begun before its font was asked for:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{DocumentBuilder, Glyph, PlacedGlyph};
    /// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
    /// # let program: Arc<[u8]> = std::fs::read(path)?.into();
    /// let mut builder = DocumentBuilder::new();
    /// let mut page = builder.begin_page(200.0, 100.0);
    /// let font = builder.text_font(b"TwoColours", &program).ok_or("no font of a document's")?;
    /// assert_eq!(builder.text_font(b"TwoColours", &program), Some(font.clone()));
    ///
    /// let line = [PlacedGlyph { glyph: Glyph { id: 1, text: "A" }, x: 0.0, rise: 0.0 }];
    /// let mut content = Vec::new();
    /// builder.glyph_run(&mut content, &font, 12.0, [1.0, 0.0, 0.0, 1.0, 20.0, 40.0], &line);
    /// assert!(builder.draw_on(&mut page, &content));
    /// builder.push_page(page);
    /// assert!(!builder.draw_on(&mut DocumentBuilder::new().begin_page(200.0, 100.0), &content));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn text_font(&mut self, base_font: &[u8], program: &Arc<[u8]>) -> Option<Vec<u8>> {
        let held = self
            .cid_fonts
            .iter()
            .position(|font| Arc::ptr_eq(&font.program, program))
            .or_else(|| {
                self.cid_fonts
                    .iter()
                    .position(|font| font.program == *program)
            });
        if let Some(at) = held {
            let font = self.cid_fonts.get(at)?;
            let (resource, codes) = (font.resource.clone(), font.codes.clone());
            let resource = self.name_of_font(&resource, font.font_ref, Some(codes));
            self.cid_fonts.get_mut(at)?.resource.clone_from(&resource);
            return Some(resource);
        }
        let resource = self.text_font_name();
        self.register_cid_font(&resource, base_font, Arc::clone(program), true)
            .then_some(resource)
    }

    /// The resource name the next font text calls share takes: `Text.` and
    /// the first number from the count of those registered that no font has.
    fn text_font_name(&self) -> Vec<u8> {
        let composite = self.cid_fonts.iter().filter(|font| font.text).count();
        let mut number = composite + self.simple_font_count() + self.cjk_fonts.len();
        loop {
            let name = format!("Text.{number}").into_bytes();
            if !holds(&self.resources.fonts, &name) {
                return name;
            }
            number += 1;
        }
    }

    /// Appends `operators` — a content stream assembled against this
    /// document, [`DocumentBuilder::glyph_run`]'s runs among it — to a page
    /// already begun, as [`PageBuilder::raw`] does, and gives the page every
    /// resource registered since it was begun, which the operators may name.
    ///
    /// A page names what its document held when it was begun
    /// ([`DocumentBuilder::begin_page`]), so a call that registers what it
    /// draws with, as one that sets text does, draws through this. A name the
    /// page already has keeps what it names there.
    ///
    /// Returns false, appending nothing, for a page of another builder,
    /// whose names mean nothing here.
    pub fn draw_on(&self, page: &mut PageBuilder, operators: &[u8]) -> bool {
        if page.builder != self.serial {
            return false;
        }
        page.resources.lend(&self.resources);
        if page.composite.len() != self.composite.len() {
            for (name, codes) in &self.composite {
                if !page.composite.contains_key(name) {
                    page.composite.insert(name.clone(), codes.clone());
                }
            }
        }
        page.raw(operators);
        true
    }

    /// [`DocumentBuilder::add_cid_font`] over the program to embed, `text`
    /// where [`DocumentBuilder::text_font`] asks.
    fn register_cid_font(
        &mut self,
        resource: &[u8],
        base_font: &[u8],
        program: Arc<[u8]>,
        text: bool,
    ) -> bool {
        let Some((font, codes)) = self.embed_cid_font(resource, base_font, program, text) else {
            return false;
        };
        self.name_font(resource, font, Some(codes));
        true
    }

    /// The composite font [`DocumentBuilder::register_cid_font`] registers,
    /// which no name stands for yet, and the codes that draw its glyphs:
    /// `resource` is what a report calls it.
    fn embed_cid_font(
        &mut self,
        resource: &[u8],
        base_font: &[u8],
        program: Arc<[u8]>,
        text: bool,
    ) -> Option<(ObjRef, Codes)> {
        // The codes are worked out now, from the charset, so that a page —
        // which never sees the program — writes the CID a glyph answers to
        // rather than its index.
        let codes = FontProgram::parse(&program)?.codes()?;

        let file_ref = self.allocate();
        let descriptor_ref = self.allocate();
        let descendant_ref = self.allocate();
        let font_ref = self.allocate();
        let to_unicode_ref = self.allocate();

        self.cid_fonts.push(CidFont {
            resource: resource.to_vec(),
            base_font: base_font.to_vec(),
            program,
            codes: codes.clone(),
            file_ref,
            descriptor_ref,
            descendant_ref,
            font_ref,
            to_unicode_ref,
            text,
        });
        Some((font_ref, codes))
    }

    /// The text `/ToUnicode` gives glyph `id` of `font`, a registered
    /// composite or colour font, decided where nothing has decided it yet
    /// (9.10.3): the first non-empty text a run drew the glyph with — through
    /// [`DocumentBuilder::glyph_run`] or [`DocumentBuilder::colour_glyph_run`]
    /// — or the empty text where a run decided it stands for none. A glyph
    /// still undecided takes `text`, the text the caller is about to draw it
    /// with, empty or not, and keeps it whatever a later run draws it with:
    /// an empty text is a decision too, so a glyph a run draws as part of
    /// another glyph's character keeps reading as nothing.
    ///
    /// So a caller that asks before it draws knows what a reader of the
    /// finished document reads for every glyph it draws, as no other glyph a
    /// later run draws can change it: a glyph drawn in two clusters for two
    /// texts reads as the first (`docs/design/shaping.md`, *A cluster that
    /// reads otherwise*). A simple font text is set in
    /// ([`DocumentBuilder::simple_text_font`]) gives a glyph a code for each
    /// text it stands for, so there it is `text`, and the glyph's own
    /// character for a `text` of nothing, where the font holds the two. A CJK
    /// font the document names ([`DocumentBuilder::cjk_font`]) shows a glyph
    /// by a character's code, so there it is that character: `text`, where
    /// the font draws it by the glyph, or the glyph's own.
    /// `None`, deciding nothing, for a glyph and text it does not hold, and
    /// for a resource that is none of these fonts of this document.
    ///
    /// A glyph that is drawn for one letter and later for another, and is read as the first:
    ///
    /// ```
    /// # use tinker_pdf_cos::{DocumentBuilder, Glyph};
    /// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
    /// # let program = std::fs::read(path)?;
    /// let mut builder = DocumentBuilder::new();
    /// builder.add_cid_font(b"F", b"TwoColours", &program);
    /// assert_eq!(builder.decide_glyph_text(b"F", 1, "A").as_deref(), Some("A"));
    /// assert_eq!(builder.decide_glyph_text(b"F", 1, "Α").as_deref(), Some("A")); // Alpha.
    ///
    /// let alpha = [Glyph { id: 1, text: "Α" }];
    /// let read = builder.glyph_readings(b"F", &alpha).ok_or("no such font")?;
    /// assert_ne!(read[0].text, alpha[0].text, "this one has to be stated");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn decide_glyph_text(&mut self, font: &[u8], id: u16, text: &str) -> Option<String> {
        if let Some(cjk) = self.cjk(font) {
            return cjk.text_of(&Glyph { id, text });
        }
        if let Some(simple) = self.simple_font(font) {
            let glyph = Glyph { id, text };
            simple.code_of(&glyph)?;
            return simple.text_of(&glyph).map(str::to_owned);
        }
        // Where the font's texts are kept: with a colour face, and otherwise
        // with what the document's runs drew.
        let (number, colour) = match self.composite.get(font) {
            Some(composite) => (composite.font, None),
            None => {
                let at = self.colour_font(font)?;
                (self.colour_fonts.get(at)?.number(), Some(at))
            }
        };
        let decided = match colour {
            None => self.drawn.get(&number).and_then(|glyphs| glyphs.get(&id)),
            Some(at) => self.colour_fonts.get(at).and_then(|f| f.texts.get(&id)),
        };
        if let Some(decided) = decided.filter(|decided| !decided.is_empty()) {
            return Some(decided.clone());
        }
        if self
            .silent
            .get(&number)
            .is_some_and(|silent| silent.contains(&id))
        {
            return Some(String::new());
        }
        if text.is_empty() {
            self.silent.entry(number).or_default().insert(id);
        } else if let Some(at) = colour {
            let face = self.colour_fonts.get_mut(at)?;
            face.texts.insert(id, text.to_owned());
        } else {
            let glyphs = self.drawn.entry(number).or_default();
            glyphs.insert(id, text.to_owned());
        }
        Some(text.to_owned())
    }

    /// How a reader of the finished document reads each of `glyphs`, drawn in
    /// `font`, a composite font, a simple one text is set in
    /// ([`DocumentBuilder::simple_text_font`]) or a CJK font the document
    /// names ([`DocumentBuilder::cjk_font`]): the code
    /// [`DocumentBuilder::glyph_run`] shows it by, the text the document's
    /// runs have decided the code gives
    /// ([`DocumentBuilder::decide_glyph_text`]) — empty where none has — and
    /// the width stated for it. What a caller that reads its own content back,
    /// as one that states a line's text where a reader would order it
    /// otherwise does, reads it with. `None` for a resource that is no such
    /// font of this document, and for a glyph and text a simple or a named
    /// font has no code for.
    #[must_use]
    pub fn glyph_readings(&self, font: &[u8], glyphs: &[Glyph<'_>]) -> Option<Vec<GlyphReading>> {
        if let Some(cjk) = self.cjk(font) {
            return glyphs
                .iter()
                .map(|glyph| {
                    let (code, width) = cjk.shown(glyph)?;
                    Some(GlyphReading {
                        code: code.bytes().to_vec(),
                        text: cjk.text_of(glyph)?,
                        width,
                    })
                })
                .collect();
        }
        if let Some(simple) = self.simple_font(font) {
            return glyphs
                .iter()
                .map(|glyph| {
                    let (code, width) = simple.shown(glyph)?;
                    Some(GlyphReading {
                        code: code.bytes().to_vec(),
                        text: simple.text_of(glyph)?.to_owned(),
                        width,
                    })
                })
                .collect();
        }
        let Composite { font: held, codes } = self.composite.get(font)?;
        let (program, text) = self.composite_program(*held);
        let kind = program.as_deref().and_then(FontProgram::parse);
        let drawn = self.drawn.get(held);
        Some(
            glyphs
                .iter()
                .map(|glyph| {
                    let code = codes.code(glyph.id);
                    GlyphReading {
                        code: Code::two(code).bytes().to_vec(),
                        text: drawn
                            .and_then(|drawn| drawn.get(&glyph.id))
                            .cloned()
                            .unwrap_or_default(),
                        width: stated_width(kind.as_ref(), code, text),
                    }
                })
                .collect(),
        )
    }

    /// The composite font `font`'s program, and whether the font is one text
    /// is set in ([`DocumentBuilder::text_font`]).
    fn composite_program(&self, font: FontNumber) -> (Option<Arc<[u8]>>, bool) {
        self.cid_fonts
            .iter()
            .find(|held| held.font_ref.num == font)
            .map_or((None, false), |held| {
                (Some(Arc::clone(&held.program)), held.text)
            })
    }

    /// Writes `content`, whole operators of a content stream, into `out`
    /// inside a marked-content sequence stating `text` as what they draw,
    /// `/Span <</ActualText …>> BDC … EMC` (14.9.4), the text a text string of
    /// the version this document declares: a reader reads `text` in place of
    /// the glyphs. [`PageBuilder::begin_stated`] for a stream a caller
    /// assembles; a stretch inside one run of glyphs is stated by
    /// [`DocumentBuilder::glyph_run_stated`].
    ///
    /// A price whose pence are set below the line, and that is read as one number:
    ///
    /// ```
    /// # use tinker_pdf_cos::DocumentBuilder;
    /// let mut builder = DocumentBuilder::new();
    /// builder.add_base_font(b"F", b"Helvetica");
    /// let mut content = b"0 0 200 5 re f\n".to_vec();
    /// let price = b"BT /F 12 Tf 20 40 Td (1) Tj 8 TL T* (50) Tj ET";
    /// builder.write_stated(&mut content, "1.50", price);
    /// assert!(String::from_utf8(content.clone())?.contains("/ActualText (1.50)"));
    /// builder.add_page(200.0, 100.0, |page| page.raw(&content));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn write_stated(&self, out: &mut Vec<u8>, text: &str, content: &[u8]) {
        open_stated(out, text, self.declared_version());
        out.extend_from_slice(content);
        if content
            .last()
            .is_some_and(|byte| !byte.is_ascii_whitespace())
        {
            out.push(b'\n');
        }
        out.extend_from_slice(b"EMC\n");
    }

    /// Writes one composite-font text run into a content stream the caller is
    /// assembling itself, and records its glyphs (gap 30, milestone 7).
    ///
    /// # Why this is not [`PageBuilder::glyphs`]
    ///
    /// Two differences, and each of them is the reason the other is not
    /// enough.
    ///
    /// **The caller has the positions.** `glyphs` shows a string and lets the
    /// font's advances place everything after the first glyph, which is what a
    /// caller *writing* text wants. A caller reading a document that states
    /// each glyph's own position has the numbers already, and letting the
    /// advances decide would move them. So the placement is the caller's and
    /// the **adjustments are worked out here**, from the same `hmtx` `/W` is
    /// written from — which is the property worth having: the numbers in the
    /// `TJ` array and the numbers in `/W` cannot disagree, because one is
    /// computed from the other.
    ///
    /// **The stream is not a page's.** A caller that assembles a content
    /// stream before the page exists — one part's markup shown on four
    /// thousand pages is painted once — cannot reach a [`PageBuilder`] at all,
    /// and the `/W` and `/ToUnicode` a run owes are the **document's** rather
    /// than any one page's. So the record goes here, and merges with every
    /// page's under the same first-non-empty-text-wins rule.
    ///
    /// One call rather than a write and a note, deliberately: a caller that
    /// could write the operators without recording the glyphs would produce a
    /// run that draws and has no `/ToUnicode`, and a run that draws and cannot
    /// be extracted is exactly the half-answer this builder exists to make
    /// impossible.
    ///
    /// `font` is a composite font; a simple one text is set in, which draws
    /// the glyphs [`DocumentBuilder::simple_text_font`] gave it by; or a CJK
    /// font the document names, whose glyphs are CIDs
    /// ([`DocumentBuilder::cjk_font`]). In any font text calls share the codes
    /// that follow each other are one string, and the pen is corrected only
    /// where it is a twentieth of a thousandth of an em or more from where the
    /// next glyph goes.
    ///
    /// Returns false, having written nothing, when `font` is none of these,
    /// when a simple or a named font has no code for a glyph with its text,
    /// when there are no glyphs, or when the size, the matrix or a placement
    /// is not a number a content stream can carry.
    pub fn glyph_run(
        &mut self,
        out: &mut Vec<u8>,
        font: &[u8],
        size: f64,
        matrix: [f64; 6],
        glyphs: &[PlacedGlyph<'_>],
    ) -> bool {
        self.glyph_run_stated(out, font, size, matrix, glyphs, &[])
    }

    /// [`DocumentBuilder::glyph_run`], the glyphs each of `stated` holds drawn
    /// inside `/Span <</ActualText …>> BDC … EMC` in the run's own text
    /// object (14.9.4), its text a text string of the version this document
    /// declares: what a reader reads for them in place of their
    /// `/ToUnicode` texts. The run stays one text object, so a reader that
    /// asks a glyph after a text object's end to continue where the last one
    /// stopped reads the run as one line, however far a mark that opens a
    /// span is drawn from its letter's pen. With no spans this is
    /// `glyph_run`, byte for byte.
    ///
    /// Returns false, having written nothing, where `glyph_run` does, and
    /// where a span is empty, reaches past the run, or begins before the one
    /// before it ends.
    ///
    /// Two letters whose order on the page is not the one that they are read in:
    ///
    /// ```
    /// # use tinker_pdf_cos::{DocumentBuilder, Glyph, PlacedGlyph, StatedGlyphs};
    /// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
    /// # let program = std::fs::read(path)?;
    /// let mut builder = DocumentBuilder::new();
    /// builder.add_cid_font(b"F", b"TwoColours", &program);
    /// let place = |id, text, x| PlacedGlyph { glyph: Glyph { id, text }, x, rise: 0.0 };
    /// let line = [place(1, "A", 0.0), place(4, " ", 9.6)];
    /// let whole = StatedGlyphs { glyphs: 0..2, text: " A" };
    /// let past_the_end = StatedGlyphs { glyphs: 1..3, text: "?" };
    ///
    /// let at = [1.0, 0.0, 0.0, 1.0, 20.0, 40.0];
    /// let mut content = Vec::new();
    /// assert!(!builder.glyph_run_stated(&mut content, b"F", 12.0, at, &line, &[past_the_end]));
    /// assert!(content.is_empty());
    /// assert!(builder.glyph_run_stated(&mut content, b"F", 12.0, at, &line, &[whole]));
    /// assert!(content.starts_with(b"BT"));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn glyph_run_stated(
        &mut self,
        out: &mut Vec<u8>,
        font: &[u8],
        size: f64,
        matrix: [f64; 6],
        glyphs: &[PlacedGlyph<'_>],
        stated: &[StatedGlyphs<'_>],
    ) -> bool {
        if glyphs.is_empty() || !stated_in_order(stated, glyphs.len()) {
            return false;
        }
        if !size.is_finite() || size <= 0.0 || !matrix.iter().all(|v| v.is_finite()) {
            return false;
        }
        if !glyphs.iter().all(|g| g.x.is_finite() && g.rise.is_finite()) {
            return false;
        }
        let version = self.declared_version();
        // A font text is set in, where every pen correction is a number too.
        let write = |codes: &[(Code, f64)], out: &mut Vec<u8>| {
            let run = TextRun {
                font,
                size,
                matrix,
                glyphs,
                codes,
                stated,
                version,
            };
            run.write(out);
        };
        let correctable = || {
            glyphs
                .iter()
                .all(|placed| (placed.x * 20_000.0 / size).is_finite())
        };
        // The fonts whose codes say what each glyph is drawn for.
        let by_text = if let Some(simple) = self.simple_font(font) {
            Some(shown_by(glyphs, |glyph| simple.shown(glyph)))
        } else {
            self.cjk(font)
                .map(|cjk| shown_by(glyphs, |glyph| cjk.shown(glyph)))
        };
        if let Some(codes) = by_text {
            let Some(codes) = codes.filter(|_| correctable()) else {
                return false;
            };
            self.record_cjk(font, glyphs);
            write(&codes, out);
            return true;
        }
        let Some(Composite { font: held, codes }) = self.composite.get(font).cloned() else {
            return false;
        };
        let (program, text) = self.composite_program(held);
        if text && !correctable() {
            return false;
        }

        // The advances the reader will use, which are `/W`'s and not `hmtx`'s
        // raw numbers: `width_array` rounds to a whole thousandth, so a pen
        // model built on the unrounded figure would drift a glyph at a time
        // away from where the reader puts it.
        let kind = program.as_deref().and_then(FontProgram::parse);
        let advance = |code: u16| stated_width(kind.as_ref(), code, text);

        // The first non-empty text a glyph is drawn with stands, but for a
        // glyph a run decided stands for none
        // ([`DocumentBuilder::decide_glyph_text`]).
        let silent = self.silent.get(&held);
        let mapping = self.drawn.entry(held).or_default();
        for placed in glyphs {
            let text = mapping.entry(placed.glyph.id).or_default();
            if text.is_empty()
                && !placed.glyph.text.is_empty()
                && !silent.is_some_and(|silent| silent.contains(&placed.glyph.id))
            {
                *text = placed.glyph.text.to_string();
            }
        }

        if text {
            let codes: Vec<(Code, f64)> = glyphs
                .iter()
                .map(|placed| {
                    let code = codes.code(placed.glyph.id);
                    (Code::two(code), advance(code))
                })
                .collect();
            write(&codes, out);
            return true;
        }

        begin_text(out, font, size, matrix);

        // The pen, in unscaled text space, and the rise the text state is
        // currently in. A run is one `TJ` array until a glyph asks to sit off
        // the baseline: `Ts` is a text-state parameter and cannot go inside
        // one, and it is the only spelling of a vertical offset that leaves
        // the pen where it was.
        let mut spans = stated.iter().peekable();
        let mut pen = 0.0f64;
        let mut rise = 0.0f64;
        let mut open = false;
        for (place, placed) in glyphs.iter().enumerate() {
            begin_stated_glyphs(out, &mut open, &mut spans, place, version);
            if placed.rise != rise {
                close_array(out, &mut open);
                rise = placed.rise;
                out.extend_from_slice(format!("{} Ts\n", number(rise)).as_bytes());
            }
            if !open {
                out.push(b'[');
                open = true;
            }
            // 9.4.3: a number in a `TJ` array moves the pen **backwards** by
            // that many thousandths of a text space unit, scaled by the font
            // size. So the number that puts the next glyph at `x` is the gap
            // between where the pen is and where the caller put it, negated.
            let adjust = (pen - placed.x) * 1000.0 / size;
            if number(adjust) != "0" {
                // A `>` already ends the hex string before it, so the space is
                // not needed to parse — it is there so a content stream reads
                // as a sequence and a diff against the source document can be
                // followed, which is the property gap 30's geometry section
                // asks not to be thrown away.
                if out.last() == Some(&b'>') {
                    out.push(b' ');
                }
                out.extend_from_slice(number(adjust).as_bytes());
                out.push(b' ');
            }
            let code = codes.code(placed.glyph.id);
            out.extend_from_slice(format!("<{code:04X}>").as_bytes());
            pen = placed.x + advance(code) / 1000.0 * size;
            end_stated_glyphs(out, &mut open, &mut spans, place);
        }
        close_array(out, &mut open);
        if rise != 0.0 {
            // `Ts` outlives `ET` — it is graphics state, not text-object state
            // — so a run that left one set would tilt whatever a caller drew
            // next off the baseline.
            out.extend_from_slice(b"0 Ts\n");
        }
        out.extend_from_slice(b"ET\n");
        true
    }

    /// Registers a **colour face**, whose glyphs are procedures the caller
    /// draws, written as Type 3 fonts (9.6.4;
    /// `docs/design/colour-fonts.md`, *The PDF object*).
    ///
    /// `units_per_em` is the face's `head` figure, the units every
    /// [`ColourGlyph`] is stated in, and `name` the `/FontName` its font
    /// descriptors carry. The glyphs are added with
    /// [`DocumentBuilder::add_colour_glyph`] and drawn with
    /// [`DocumentBuilder::colour_glyph_run`], which gives each glyph a code
    /// the first time a run draws it: a simple font has single-byte codes, so
    /// a face whose runs draw more glyphs than one font holds spills into
    /// another, registered under a name of its own as the run that needs it
    /// is written.
    ///
    /// Every font is `/FontMatrix [0.001 0 0 0.001 0 0]`, which a file states
    /// exactly, and each glyph's form maps the face's units into it by its
    /// `/Matrix`: `1/unitsPerEm` as a six-decimal real is not the number for
    /// an em of 2048, and the error would scale every glyph and every advance.
    ///
    /// Returns false, registering nothing, for an empty resource or name, an
    /// em of no units, and a resource name a font is already registered
    /// under.
    ///
    /// A flag of two colours as a sign that a line of text has in it, added when it is met first:
    ///
    /// ```
    /// # use tinker_pdf_cos::{ColourGlyph, DocumentBuilder, Glyph, PlacedGlyph};
    /// let mut builder = DocumentBuilder::new();
    /// assert!(builder.add_colour_font(b"Flags", b"Flags", 1000));
    /// let mut line = Vec::new();
    /// for (id, text, x) in [(5, "🏴", 0.0), (5, "🏴", 30.0)] {
    ///     if !builder.has_colour_glyph(b"Flags", id) {
    ///         let content = b"0 0 0.6 rg 0 0 900 350 re f 1 0.8 0 rg 0 350 900 350 re f";
    ///         let bbox = [0.0, 0.0, 900.0, 700.0];
    ///         let flag = ColourGlyph { id, advance: 1000.0, bbox, content };
    ///         assert!(builder.add_colour_glyph(b"Flags", &flag));
    ///     }
    ///     line.push(PlacedGlyph { glyph: Glyph { id, text }, x, rise: 0.0 });
    /// }
    /// let mut content = Vec::new();
    /// let at = [1.0, 0.0, 0.0, 1.0, 20.0, 40.0];
    /// assert!(builder.colour_glyph_run(&mut content, b"Flags", 24.0, at, &line));
    /// builder.add_page(200.0, 100.0, |page| page.raw(&content));
    /// ```
    pub fn add_colour_font(&mut self, resource: &[u8], name: &[u8], units_per_em: u16) -> bool {
        if resource.is_empty()
            || name.is_empty()
            || units_per_em == 0
            || holds(&self.resources.fonts, resource)
        {
            return false;
        }
        let font_ref = self.allocate();
        self.colour_fonts.push(ColourFont {
            resource: resource.to_vec(),
            name: name.to_vec(),
            units_per_em,
            glyphs: BTreeMap::new(),
            parts: vec![ColourPart {
                resource: resource.to_vec(),
                font_ref,
                glyphs: Vec::new(),
            }],
            codes: BTreeMap::new(),
            texts: BTreeMap::new(),
        });
        self.name_font(resource, font_ref, None);
        true
    }

    /// Where the colour face `font` stands for is held.
    fn colour_font(&self, font: &[u8]) -> Option<usize> {
        if self.colour_fonts.is_empty() {
            return None;
        }
        let number = self.resources.font(font)?;
        self.colour_fonts
            .iter()
            .position(|face| face.number() == number)
    }

    /// Adds one glyph's procedure to the colour face registered under `font`.
    ///
    /// The procedure is `wx 0 d0` — 9.6.4's Table 111, a glyph that "specifies
    /// both its shape and its colour" — and then the glyph's form, an
    /// isolated, non-knockout transparency group (11.6.6) holding
    /// [`ColourGlyph::content`] under the document's resources as they are
    /// now, less the other glyphs' forms, which it never draws, so the text's
    /// alpha, blend mode and soft mask apply to the glyph
    /// as one object. Under an [`ArchivalProfile`] that forbids transparency
    /// the form carries no `/Group`, which draws the same picture wherever
    /// the text's alpha is one; content needing transparency cannot be
    /// registered there in the first place. A glyph a run draws twice is one
    /// procedure and one form.
    ///
    /// Returns false, adding nothing, when `font` is no colour face, when the
    /// glyph has a procedure already, when the advance is not a number, and
    /// when the content is not empty and its box encloses no area.
    pub fn add_colour_glyph(&mut self, font: &[u8], glyph: &ColourGlyph<'_>) -> bool {
        let resources = self.resources.dict(&self.names);
        let at = self.colour_font(font);
        let Some(face) = at.and_then(|at| self.colour_fonts.get_mut(at)) else {
            return false;
        };
        if face.glyphs.contains_key(&glyph.id) || !glyph.advance.is_finite() {
            return false;
        }
        let bbox = if glyph.content.is_empty() {
            None
        } else if is_box(&glyph.bbox) {
            Some(glyph.bbox)
        } else {
            return false;
        };
        let width =
            crate::write::written_real(glyph.advance * 1000.0 / f64::from(face.units_per_em));
        face.glyphs.insert(
            glyph.id,
            ColourProcedure {
                width,
                bbox,
                content: glyph.content.to_vec(),
                resources,
                form: None,
            },
        );
        true
    }

    /// Whether the colour face registered under `font` has a procedure for
    /// glyph `id`.
    #[must_use]
    pub fn has_colour_glyph(&self, font: &[u8], id: u16) -> bool {
        self.colour_font(font)
            .and_then(|at| self.colour_fonts.get(at))
            .is_some_and(|face| face.glyphs.contains_key(&id))
    }

    /// Writes one run of a colour face's glyphs into a content stream the
    /// caller is assembling, as [`DocumentBuilder::glyph_run`] writes a
    /// composite font's: each glyph at the caller's position, the `TJ`
    /// adjustment between where the pen is and where the caller put it worked
    /// out from the advance `/Widths` states, a rise as `Ts`, and each
    /// glyph's text recorded for `/ToUnicode`, the first non-empty text a
    /// glyph is drawn with standing.
    ///
    /// A glyph's code is given the first time a run draws it, in the face's
    /// last Type 3 font while that has a code left, and otherwise in a new
    /// font registered now under a name of its own — the face's name and the
    /// font's place after a full stop — so a run whose glyphs lie in several
    /// fonts selects each with `Tf` as it reaches it, and a page begun after
    /// this call names every font it needs. A glyph's form is named then too,
    /// the face's name and `.g` and the glyph's id, in its font's
    /// `/Resources`, where 9.6.5's Table 121 has a reader, this engine among
    /// them, look for a procedure's names.
    ///
    /// Returns false, having written nothing, when `font` is no colour face,
    /// when there are no glyphs, when a glyph has no procedure, or when the
    /// size, the matrix or a placement is not a number a content stream can
    /// carry.
    pub fn colour_glyph_run(
        &mut self,
        out: &mut Vec<u8>,
        font: &[u8],
        size: f64,
        matrix: [f64; 6],
        glyphs: &[PlacedGlyph<'_>],
    ) -> bool {
        self.colour_glyph_run_stated(out, font, size, matrix, glyphs, &[])
    }

    /// [`DocumentBuilder::colour_glyph_run`], the glyphs each of `stated`
    /// holds drawn inside `/Span <</ActualText …>> BDC … EMC` in the run's
    /// own text object, as [`DocumentBuilder::glyph_run_stated`] draws a
    /// composite font's. With no spans this is `colour_glyph_run`, byte for
    /// byte.
    ///
    /// Returns false, having written nothing, where `colour_glyph_run` does,
    /// and where a span is empty, reaches past the run, or begins before the
    /// one before it ends.
    ///
    /// A sign that is made of two glyphs, a face and what it wears, and reads as one:
    ///
    /// ```
    /// # use tinker_pdf_cos::{ColourGlyph, DocumentBuilder, Glyph, PlacedGlyph, StatedGlyphs};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_colour_font(b"Signs", b"Signs", 1000);
    /// # for id in [1, 2] {
    /// #     let (bbox, content) = ([0.0, 0.0, 900.0, 900.0], b"1 0.8 0 rg 0 0 900 900 re f");
    /// #     builder
    /// #         .add_colour_glyph(b"Signs", &ColourGlyph { id, advance: 1000.0, bbox, content });
    /// # }
    /// let part = |id, rise| PlacedGlyph { glyph: Glyph { id, text: "" }, x: 0.0, rise };
    /// let parts = [part(1, 0.0), part(2, 6.0)];
    /// let sailor = StatedGlyphs { glyphs: 0..2, text: "🧑‍✈️" };
    /// let mut content = Vec::new();
    /// let at = [1.0, 0.0, 0.0, 1.0, 20.0, 40.0];
    /// assert!(builder.colour_glyph_run_stated(
    ///     &mut content,
    ///     b"Signs",
    ///     24.0,
    ///     at,
    ///     &parts,
    ///     &[sailor],
    /// ));
    /// assert!(content.windows(11).any(|part| part == b"/ActualText"));
    /// ```
    pub fn colour_glyph_run_stated(
        &mut self,
        out: &mut Vec<u8>,
        font: &[u8],
        size: f64,
        matrix: [f64; 6],
        glyphs: &[PlacedGlyph<'_>],
        stated: &[StatedGlyphs<'_>],
    ) -> bool {
        let Some(at) = self.colour_font(font) else {
            return false;
        };
        if glyphs.is_empty() || !size.is_finite() || size <= 0.0 || !all_finite(&matrix) {
            return false;
        }
        if !stated_in_order(stated, glyphs.len()) {
            return false;
        }
        if !glyphs.iter().all(|g| g.x.is_finite() && g.rise.is_finite()) {
            return false;
        }
        if !glyphs
            .iter()
            .all(|g| self.colour_fonts[at].glyphs.contains_key(&g.glyph.id))
        {
            return false;
        }

        // The codes, in the order the glyphs are first drawn.
        for placed in glyphs {
            let id = placed.glyph.id;
            if self.colour_fonts[at].codes.contains_key(&id) {
                continue;
            }
            let full = self.colour_fonts[at]
                .parts
                .last()
                .is_none_or(|part| part.glyphs.len() >= COLOUR_CODES);
            if full {
                let place = self.colour_fonts[at].parts.len();
                let resource = self.spilled_font_name(font, place);
                let font_ref = self.allocate();
                self.name_font(&resource, font_ref, None);
                self.colour_fonts[at].parts.push(ColourPart {
                    resource,
                    font_ref,
                    glyphs: Vec::new(),
                });
            }
            let face = &mut self.colour_fonts[at];
            let part = face.parts.len() - 1;
            let Some(code) = colour_code(face.parts[part].glyphs.len()) else {
                continue;
            };
            face.parts[part].glyphs.push(id);
            face.codes.insert(id, (part, code));
            // A glyph that draws something has its form named now, under a
            // name of the document's own, which its font's `/Resources` give
            // it at `finish`: Table 121 has a reader look for a procedure's
            // names there (9.6.5).
            if face.glyphs.get(&id).is_some_and(|p| p.bbox.is_some()) {
                let mut name = face.resource.clone();
                name.extend_from_slice(format!(".g{id}").as_bytes());
                let form_ref = self.allocate();
                if let Some(procedure) = self.colour_fonts[at].glyphs.get_mut(&id) {
                    procedure.form = Some((name, form_ref));
                }
            }
        }

        let silent = self.silent.get(&self.colour_fonts[at].number());
        let face = &mut self.colour_fonts[at];
        for placed in glyphs {
            let text = face.texts.entry(placed.glyph.id).or_default();
            if text.is_empty()
                && !placed.glyph.text.is_empty()
                && !silent.is_some_and(|silent| silent.contains(&placed.glyph.id))
            {
                *text = placed.glyph.text.to_string();
            }
        }

        let version = self.declared_version();
        let face = &self.colour_fonts[at];
        out.extend_from_slice(b"BT ");
        let mut spans = stated.iter().peekable();
        let mut current: Option<usize> = None;
        let mut pen = 0.0f64;
        let mut rise = 0.0f64;
        let mut open = false;
        for (place, placed) in glyphs.iter().enumerate() {
            begin_stated_glyphs(out, &mut open, &mut spans, place, version);
            'glyph: {
                let id = placed.glyph.id;
                let (Some(&(part, code)), Some(procedure)) =
                    (face.codes.get(&id), face.glyphs.get(&id))
                else {
                    break 'glyph;
                };
                if current != Some(part) {
                    close_array(out, &mut open);
                    let Some(selected) = face.parts.get(part) else {
                        break 'glyph;
                    };
                    crate::write::write_name(out, &selected.resource);
                    out.extend_from_slice(format!(" {} Tf", number(size)).as_bytes());
                    if current.is_none() {
                        for value in matrix {
                            out.push(b' ');
                            out.extend_from_slice(number(value).as_bytes());
                        }
                        out.extend_from_slice(b" Tm");
                    }
                    out.push(b'\n');
                    current = Some(part);
                }
                if placed.rise != rise {
                    close_array(out, &mut open);
                    rise = placed.rise;
                    out.extend_from_slice(format!("{} Ts\n", number(rise)).as_bytes());
                }
                if !open {
                    out.push(b'[');
                    open = true;
                }
                // 9.4.3, as `glyph_run` reads it: the number that puts this
                // glyph at `x` is the gap between the pen and `x`, negated, in
                // thousandths of the font size.
                let adjust = (pen - placed.x) * 1000.0 / size;
                if number(adjust) != "0" {
                    if out.last() == Some(&b'>') {
                        out.push(b' ');
                    }
                    out.extend_from_slice(number(adjust).as_bytes());
                    out.push(b' ');
                }
                out.extend_from_slice(format!("<{code:02X}>").as_bytes());
                // 9.4.4: the displacement is the `/Widths` entry through the
                // 0.001 of `/FontMatrix`, times the size.
                pen = placed.x + procedure.width / 1000.0 * size;
            }
            end_stated_glyphs(out, &mut open, &mut spans, place);
        }
        close_array(out, &mut open);
        if rise != 0.0 {
            out.extend_from_slice(b"0 Ts\n");
        }
        out.extend_from_slice(b"ET\n");
        true
    }

    /// The resource name the colour face `base`'s font at `place` takes: the
    /// face's name, a full stop and the place, lengthened while a font is
    /// already registered under it.
    fn spilled_font_name(&self, base: &[u8], place: usize) -> Vec<u8> {
        let mut name = base.to_vec();
        name.extend_from_slice(format!(".{place}").as_bytes());
        while holds(&self.resources.fonts, &name) {
            name.extend_from_slice(format!(".{place}").as_bytes());
        }
        name
    }

    /// Registers a graphics state under a resource name (Table 58).
    ///
    /// Everything is checked before anything is written, which is
    /// [`DocumentBuilder::add_image`]'s posture and is worth restating for the
    /// one entry that can fail late: an `/SMask` names a form, and a mask over
    /// a form that is not a transparency group is one 11.6.5.2 forbids.
    ///
    /// Returns false for an alpha outside 11.6.4.4's range, a non-finite
    /// backdrop component, an `/SMask` naming a form that is not registered
    /// or carries no `/Group`, or a `/TR` that is no function of one value
    /// giving one.
    ///
    /// Two states, and one whose mask is a form that nobody has registered:
    ///
    /// ```
    /// # use tinker_pdf_cos::{BlendMode, DocumentBuilder, ExtGState, MaskKind, StateMask};
    /// let mut builder = DocumentBuilder::new();
    /// let faint = ExtGState { fill_alpha: Some(0.3), ..ExtGState::default() };
    /// let shade = ExtGState { blend_mode: Some(BlendMode::Multiply), ..ExtGState::default() };
    /// assert!(
    ///     builder.add_ext_gstate(b"Faint", &faint) && builder.add_ext_gstate(b"Shade", &shade)
    /// );
    ///
    /// let kind = MaskKind::Alpha;
    /// let mask = StateMask::Group { kind, form: b"Stencil", backdrop: None, transfer: None };
    /// let through = ExtGState { soft_mask: Some(mask), ..ExtGState::default() };
    /// assert!(!builder.add_ext_gstate(b"Through", &through));
    /// ```
    pub fn add_ext_gstate(&mut self, resource: &[u8], state: &ExtGState<'_>) -> bool {
        if state.fill_alpha.is_some_and(|v| !is_alpha(v))
            || state.stroke_alpha.is_some_and(|v| !is_alpha(v))
        {
            return false;
        }
        // ISO 19005-1 6.4: a part 1 document has no transparency, so every
        // parameter that introduces some is refused here rather than found by
        // the validator afterwards.
        if self.forbids_transparency() {
            let forbidden = if state.fill_alpha.is_some_and(|v| v < 1.0) {
                Some("ca")
            } else if state.stroke_alpha.is_some_and(|v| v < 1.0) {
                Some("CA")
            } else if state
                .blend_mode
                .is_some_and(|mode| mode != BlendMode::Normal)
            {
                Some("BM")
            } else if matches!(state.soft_mask, Some(StateMask::Group { .. })) {
                Some("SMask")
            } else {
                None
            };
            if let Some(feature) = forbidden {
                self.refuse(ArchivalRefusal::Transparency { feature });
                return false;
            }
        }

        let mut mask_ref = None;
        if let Some(StateMask::Group {
            form,
            backdrop,
            transfer,
            ..
        }) = &state.soft_mask
        {
            if !self.groups.contains(*form) {
                return false;
            }
            // The last form of the name, which is the one a page draws by it.
            let Some((_, reference)) = self
                .resources
                .forms
                .iter()
                .rfind(|(name, _)| name.as_slice() == *form)
            else {
                return false;
            };
            if let Some(values) = backdrop {
                if values.is_empty() || !all_finite(values) {
                    return false;
                }
            }
            // 11.6.5.2: a function of the one value the group gives, giving
            // one back.
            if transfer.is_some_and(|function| !function.is_valid(1, 1)) {
                return false;
            }
            mask_ref = Some(*reference);
        }

        let mut dict = Dict::new();
        dict.insert(Name::TYPE, Object::Name(self.names.intern(b"ExtGState")));
        if let Some(alpha) = state.fill_alpha {
            dict.insert(self.names.intern(b"ca"), Object::Real(alpha));
        }
        if let Some(alpha) = state.stroke_alpha {
            dict.insert(self.names.intern(b"CA"), Object::Real(alpha));
        }
        if let Some(mode) = state.blend_mode {
            dict.insert(
                self.names.intern(b"BM"),
                Object::Name(self.names.intern(mode.pdf_name())),
            );
        }
        match (&state.soft_mask, mask_ref) {
            (Some(StateMask::None), _) => {
                dict.insert(
                    self.names.intern(b"SMask"),
                    Object::Name(self.names.intern(b"None")),
                );
            }
            (
                Some(StateMask::Group {
                    kind,
                    backdrop,
                    transfer,
                    ..
                }),
                Some(reference),
            ) => {
                let mut mask = Dict::new();
                mask.insert(Name::TYPE, Object::Name(self.names.intern(b"Mask")));
                mask.insert(
                    self.names.intern(b"S"),
                    Object::Name(self.names.intern(kind.pdf_name())),
                );
                mask.insert(self.names.intern(b"G"), Object::Ref(reference));
                if let Some(values) = backdrop {
                    mask.insert(
                        self.names.intern(b"BC"),
                        Object::Array(values.iter().map(|v| Object::Real(*v)).collect()),
                    );
                }
                if let Some(function) = transfer {
                    let function_ref = self.write_function(function);
                    mask.insert(self.names.intern(b"TR"), Object::Ref(function_ref));
                }
                dict.insert(self.names.intern(b"SMask"), Object::Dict(mask));
            }
            _ => {}
        }

        let reference = self.allocate();
        self.objects.insert(reference.num, Object::Dict(dict));
        self.resources
            .ext_gstates
            .push((resource.to_vec(), reference));
        true
    }

    /// Registers a form XObject under a resource name (8.10).
    ///
    /// The form's `/Resources` is the document's registered resources **at the
    /// moment this is called**, which is the rule
    /// [`DocumentBuilder::add_page`] already follows. One consequence is worth
    /// having in writing: a form cannot name itself, because it is not
    /// registered until this returns — so a form referring to a form is a
    /// chain that can only point backwards, and a cycle is unreachable by
    /// construction rather than caught by a depth cap.
    ///
    /// Returns false for a degenerate `/BBox` or a non-finite `/Matrix`.
    ///
    /// A badge that draws with a font and an image of the document's, which it can name since both
    /// were there before it:
    ///
    /// ```
    /// # use tinker_pdf_cos::{DocumentBuilder, FormXObject, ImageData};
    /// let mut builder = DocumentBuilder::new();
    /// builder.add_base_font(b"F", b"Helvetica");
    /// builder.add_image(b"Logo", &ImageData::Gray8 { width: 1, height: 1, data: &[90] });
    /// let badge = FormXObject {
    ///     bbox: [0.0, 0.0, 80.0, 30.0],
    ///     matrix: None,
    ///     group: None,
    ///     content: b"q 20 0 0 20 5 5 cm /Logo Do Q BT /F 10 Tf 30 12 Td (Pilot) Tj ET",
    /// };
    /// assert!(builder.add_form(b"Badge", &badge));
    /// builder.add_page(200.0, 100.0, |page| assert!(page.form(b"Badge")));
    /// let flat = FormXObject { bbox: [0.0, 0.0, 80.0, 0.0], ..badge };
    /// assert!(!builder.add_form(b"Flat", &flat));
    /// ```
    pub fn add_form(&mut self, resource: &[u8], form: &FormXObject<'_>) -> bool {
        self.add_form_with_files(resource, form, &[])
    }

    /// [`DocumentBuilder::add_form`], with `files` associated with the form:
    /// its `/AF` (ISO 32000-2 14.13; the Arlington model lists the form
    /// XObject among `/AF`'s holders), each written once, in order. No files
    /// is `add_form` exactly.
    ///
    /// Refuses everything `add_form` refuses, and — registering nothing,
    /// because a form registered without the files the caller asked for is
    /// not the form they asked for — files in a document that may not carry
    /// associated files, for [`DocumentBuilder::associate_file`]'s reasons
    /// (under a profile that refuses them, recorded as
    /// [`ArchivalRefusal::AssociatedFile`]), a file
    /// [`NewAssociatedFile::is_writable`] refuses, or more files than
    /// [`crate::limits::MAX_ARRAY_LEN`].
    ///
    /// A chart that is drawn on more than one page, with its figures once:
    ///
    /// ```
    /// # use tinker_pdf_cos::{DocumentBuilder, FileRelationship, FormXObject, NewAssociatedFile};
    /// let content = b"0 0 20 42 re 30 0 20 45 re f";
    /// let chart =
    ///     FormXObject { bbox: [0.0, 0.0, 50.0, 50.0], matrix: None, group: None, content };
    /// let kind = FileRelationship::Data;
    /// let figures = NewAssociatedFile::new("tides.csv", "text/csv", kind, b"42,45".to_vec());
    /// let mut builder = DocumentBuilder::with_version(2, 0);
    /// assert!(builder.add_form_with_files(b"Chart", &chart, &[figures.clone()]));
    /// for _ in 0..2 {
    ///     builder.add_page(200.0, 100.0, |page| assert!(page.form(b"Chart")));
    /// }
    /// # let file = builder.finish();
    /// # assert_eq!(file.windows(20).filter(|part| part == b"/Type /EmbeddedFile/").count(), 1);
    /// let mut older = DocumentBuilder::new();
    /// assert!(!older.add_form_with_files(b"Chart", &chart, &[figures]), "PDF 1.7 has none");
    /// ```
    pub fn add_form_with_files(
        &mut self,
        resource: &[u8],
        form: &FormXObject<'_>,
        files: &[NewAssociatedFile],
    ) -> bool {
        if !is_box(&form.bbox) || !self.admits_files(files) {
            return false;
        }
        // ISO 19005-1 6.4: a transparency group is transparency, and part 1
        // has none. The form itself is unobjectionable, so only the `/Group`
        // is refused — and the whole call with it, because a form registered
        // without the group the caller asked for is not the form they asked
        // for.
        if form.group.is_some() && self.forbids_transparency() {
            self.refuse(ArchivalRefusal::Transparency { feature: "Group" });
            return false;
        }
        if let Some(matrix) = form.matrix {
            if !all_finite(&matrix) {
                return false;
            }
        }

        let mut dict = Dict::new();
        dict.insert(Name::TYPE, Object::Name(self.names.intern(b"XObject")));
        dict.insert(
            self.names.intern(b"Subtype"),
            Object::Name(self.names.intern(b"Form")),
        );
        dict.insert(
            self.names.intern(b"BBox"),
            Object::Array(form.bbox.iter().map(|v| Object::Real(*v)).collect()),
        );
        if let Some(matrix) = form.matrix {
            dict.insert(
                self.names.intern(b"Matrix"),
                Object::Array(matrix.iter().map(|v| Object::Real(*v)).collect()),
            );
        }
        if let Some(group) = form.group {
            let mut entry = Dict::new();
            entry.insert(self.names.intern(b"S"), {
                let name = self.names.intern(b"Transparency");
                Object::Name(name)
            });
            entry.insert(
                self.names.intern(b"CS"),
                Object::Name(self.names.intern(group.color_space.pdf_name())),
            );
            // 11.6.6 defaults both to false, so each is written only when it
            // is true — an explicit `/I false` says the same thing as the
            // absence and makes two spellings of one group.
            if group.isolated {
                entry.insert(self.names.intern(b"I"), Object::Bool(true));
            }
            if group.knockout {
                entry.insert(self.names.intern(b"K"), Object::Bool(true));
            }
            dict.insert(self.names.intern(b"Group"), Object::Dict(entry));
        }
        let resources = self.resources.dict(&self.names);
        dict.insert(Name::RESOURCES, Object::Dict(resources));
        // ISO 32000-2 14.13: the files associated with the form, written
        // before it and only when there are some.
        if !files.is_empty() {
            let af = self.write_associated_files(files);
            dict.insert(self.names.intern(b"AF"), af);
        }

        let reference = self.allocate();
        self.objects.insert_stream(
            reference.num,
            StreamData {
                dict,
                data: form.content.to_vec(),
            },
        );
        self.note_shown_whole(form.content);
        self.resources.placed.remove(resource);
        self.resources.turned.remove(resource);
        self.resources.forms.push((resource.to_vec(), reference));
        if form.group.is_some() {
            self.groups.insert(resource.to_vec());
        } else {
            self.groups.remove(resource);
        }
        true
    }

    /// Registers a shading under a resource name (8.7.4.5).
    ///
    /// Returns false for a degenerate geometry — an axis of no length, a
    /// negative radius, a function-based domain with no area — or a
    /// `/Function` that does not produce one number per colour component from
    /// the inputs its type hands it: one for the gradients, two for a
    /// function-based shading.
    ///
    /// A ground that grows darker to its right, and a function that has too few colours for it:
    ///
    /// ```
    /// # use tinker_pdf_cos::{DeviceSpace, DocumentBuilder, Function, Shading};
    /// let ground = |c0: Vec<f64>, c1: Vec<f64>| Shading::Axial {
    ///     color_space: DeviceSpace::Rgb,
    ///     coords: [0.0, 0.0, 200.0, 0.0],
    ///     function: Function::Exponential { domain: [0.0, 1.0], c0, c1, n: 1.0 },
    ///     extend: (true, true),
    /// };
    /// let mut builder = DocumentBuilder::new();
    /// assert!(builder.add_shading(b"Sand", &ground(vec![1.0, 0.95, 0.8], vec![0.8, 0.7, 0.5])));
    /// assert!(!builder.add_shading(b"Grey", &ground(vec![1.0], vec![0.5])));
    /// ```
    pub fn add_shading(&mut self, resource: &[u8], shading: &Shading) -> bool {
        let Some(reference) = self.write_shading(shading) else {
            return false;
        };
        self.resources.shadings.push((resource.to_vec(), reference));
        true
    }

    /// Registers a **shading pattern** under a resource name (8.7.4.5.5).
    ///
    /// The pattern goes into `/Pattern`, not `/Shading`: 8.7.3.2 makes it a
    /// colour, reached through `set_fill_pattern` / `set_stroke_pattern`, where
    /// [`DocumentBuilder::add_shading`]'s resource is reached through
    /// `PageBuilder::shading`'s `sh`. The two are not interchangeable and a
    /// caller naming one where the other belongs gets a `false` rather than a
    /// dangling name.
    ///
    /// Returns false for the geometries [`DocumentBuilder::add_shading`]
    /// refuses, or a non-finite `/Matrix`.
    ///
    /// A line whose colour changes on its way, which is no clip that a shading could fill:
    ///
    /// ```
    /// # use tinker_pdf_cos::{DeviceSpace, DocumentBuilder, Function, Shading, ShadingPattern};
    /// # let function = Function::Exponential {
    /// #     domain: [0.0, 1.0],
    /// #     c0: vec![0.1, 0.6, 0.2],
    /// #     c1: vec![0.9, 0.2, 0.1],
    /// #     n: 1.0,
    /// # };
    /// # let (color_space, coords) = (DeviceSpace::Rgb, [20.0, 0.0, 180.0, 0.0]);
    /// let steep = Shading::Axial { color_space, coords, function, extend: (true, true) };
    /// let mut builder = DocumentBuilder::new();
    /// let pattern = ShadingPattern { shading: steep, matrix: None };
    /// assert!(builder.add_shading_pattern(b"Steep", &pattern));
    /// builder.add_page(200.0, 100.0, |page| {
    ///     assert!(page.set_stroke_pattern(b"Steep"));
    ///     page.raw(b"4 w 20 20 m 80 90 120 10 180 80 c S");
    /// });
    /// ```
    pub fn add_shading_pattern(&mut self, resource: &[u8], pattern: &ShadingPattern) -> bool {
        if let Some(matrix) = pattern.matrix {
            if !all_finite(&matrix) {
                return false;
            }
        }
        // The shading is validated and written first, so a refused geometry
        // leaves no pattern dictionary pointing at nothing — `add_image`'s
        // posture, for `add_ext_gstate`'s reason.
        let Some(shading_ref) = self.write_shading(&pattern.shading) else {
            return false;
        };

        let mut dict = Dict::new();
        dict.insert(Name::TYPE, Object::Name(self.names.intern(b"Pattern")));
        dict.insert(self.names.intern(b"PatternType"), Object::Int(2));
        dict.insert(self.names.intern(b"Shading"), Object::Ref(shading_ref));
        if let Some(matrix) = pattern.matrix {
            dict.insert(
                self.names.intern(b"Matrix"),
                Object::Array(matrix.iter().map(|v| Object::Real(*v)).collect()),
            );
        }

        let reference = self.allocate();
        self.objects.insert(reference.num, Object::Dict(dict));
        self.resources.patterns.push((resource.to_vec(), reference));
        true
    }

    /// Validates a shading and writes it as an indirect object.
    ///
    /// One body for the two doors — `/Shading` resource and `/PatternType 2`
    /// — because 8.7.4.5's dictionary is the same dictionary either way, and
    /// two copies of the geometry checks would be two places for a degenerate
    /// axis to stop being refused.
    fn write_shading(&mut self, shading: &Shading) -> Option<ObjRef> {
        // The geometry: `/Coords` and `/Extend` for the two gradients, or the
        // function-based type's `/Domain`, with the inputs its function takes.
        enum Geometry {
            Gradient(Vec<f64>, (bool, bool)),
            Domain([f64; 4]),
        }
        let (kind, space, geometry, function) = match shading {
            Shading::Axial {
                color_space,
                coords,
                function,
                extend,
            } => {
                // A zero-length axis has no direction to blend along, so
                // 8.7.4.5.3's parameter is undefined everywhere and the area
                // paints in whatever the reader falls back to.
                if !all_finite(coords) || (coords[0] == coords[2] && coords[1] == coords[3]) {
                    return None;
                }
                (
                    2i64,
                    *color_space,
                    Geometry::Gradient(coords.to_vec(), *extend),
                    function,
                )
            }
            Shading::Radial {
                color_space,
                coords,
                function,
                extend,
            } => {
                if !all_finite(coords) || coords[2] < 0.0 || coords[5] < 0.0 {
                    return None;
                }
                // Two circles of zero radius in the same place are a point,
                // and 8.7.4.5.4 has nothing to blend between.
                if coords[2] == 0.0 && coords[5] == 0.0 {
                    return None;
                }
                (
                    3i64,
                    *color_space,
                    Geometry::Gradient(coords.to_vec(), *extend),
                    function,
                )
            }
            Shading::FunctionBased {
                color_space,
                domain,
                function,
            } => {
                // 8.7.4.5.2: `[x0 x1 y0 y1]`, the rectangle the function is
                // painted over. One with no area paints nothing, so it is
                // refused rather than written.
                if !all_finite(domain) || domain[1] <= domain[0] || domain[3] <= domain[2] {
                    return None;
                }
                (1i64, *color_space, Geometry::Domain(*domain), function)
            }
        };

        let inputs = match geometry {
            Geometry::Gradient(..) => 1,
            Geometry::Domain(_) => 2,
        };
        if !function.is_valid(inputs, space.components() as usize) {
            return None;
        }

        let function_ref = self.write_function(function);
        let mut dict = Dict::new();
        dict.insert(self.names.intern(b"ShadingType"), Object::Int(kind));
        dict.insert(
            self.names.intern(b"ColorSpace"),
            Object::Name(self.names.intern(space.pdf_name())),
        );
        match geometry {
            Geometry::Gradient(coords, extend) => {
                dict.insert(
                    self.names.intern(b"Coords"),
                    Object::Array(coords.iter().map(|v| Object::Real(*v)).collect()),
                );
                dict.insert(
                    self.names.intern(b"Extend"),
                    Object::Array(vec![Object::Bool(extend.0), Object::Bool(extend.1)]),
                );
            }
            Geometry::Domain(domain) => {
                dict.insert(
                    self.names.intern(b"Domain"),
                    Object::Array(domain.iter().map(|v| Object::Real(*v)).collect()),
                );
            }
        }
        dict.insert(self.names.intern(b"Function"), Object::Ref(function_ref));

        let reference = self.allocate();
        self.objects.insert(reference.num, Object::Dict(dict));
        Some(reference)
    }

    /// Registers a tiling pattern under a resource name (8.7.3).
    ///
    /// The cell's `/Resources` follow [`DocumentBuilder::add_form`]'s rule and
    /// for the same reasons.
    ///
    /// Returns false for a degenerate `/BBox`, a zero or non-finite step, or a
    /// non-finite `/Matrix`.
    ///
    /// Squared paper, a square of five units again and again:
    ///
    /// ```
    /// # use tinker_pdf_cos::{DocumentBuilder, TilingPattern, TilingType};
    /// let square = TilingPattern {
    ///     bbox: [0.0, 0.0, 5.0, 5.0],
    ///     x_step: 5.0,
    ///     y_step: 5.0,
    ///     matrix: None,
    ///     tiling_type: TilingType::ConstantSpacing,
    ///     content: b"0.7 0.8 0.9 RG 0.25 w 0 0 5 5 re S",
    /// };
    /// let mut builder = DocumentBuilder::new();
    /// assert!(builder.add_tiling_pattern(b"Squared", &square));
    /// builder.add_page(200.0, 100.0, |page| {
    ///     page.set_fill_pattern(b"Squared");
    ///     page.raw(b"0 0 200 100 re f");
    /// });
    /// ```
    pub fn add_tiling_pattern(&mut self, resource: &[u8], pattern: &TilingPattern<'_>) -> bool {
        if !is_box(&pattern.bbox) {
            return false;
        }
        // 8.7.3.1: the steps are the spacing between cells. Zero puts every
        // cell in one place, which tiles nothing and takes as long as the clip
        // is large to decide it.
        if !pattern.x_step.is_finite()
            || !pattern.y_step.is_finite()
            || pattern.x_step == 0.0
            || pattern.y_step == 0.0
        {
            return false;
        }
        if let Some(matrix) = pattern.matrix {
            if !all_finite(&matrix) {
                return false;
            }
        }

        let mut dict = Dict::new();
        dict.insert(Name::TYPE, Object::Name(self.names.intern(b"Pattern")));
        dict.insert(self.names.intern(b"PatternType"), Object::Int(1));
        dict.insert(self.names.intern(b"PaintType"), Object::Int(1));
        dict.insert(
            self.names.intern(b"TilingType"),
            Object::Int(match pattern.tiling_type {
                TilingType::ConstantSpacing => 1,
                TilingType::NoDistortion => 2,
                TilingType::FasterTiling => 3,
            }),
        );
        dict.insert(
            self.names.intern(b"BBox"),
            Object::Array(pattern.bbox.iter().map(|v| Object::Real(*v)).collect()),
        );
        dict.insert(self.names.intern(b"XStep"), Object::Real(pattern.x_step));
        dict.insert(self.names.intern(b"YStep"), Object::Real(pattern.y_step));
        if let Some(matrix) = pattern.matrix {
            dict.insert(
                self.names.intern(b"Matrix"),
                Object::Array(matrix.iter().map(|v| Object::Real(*v)).collect()),
            );
        }
        let resources = self.resources.dict(&self.names);
        dict.insert(Name::RESOURCES, Object::Dict(resources));

        let reference = self.allocate();
        self.objects.insert_stream(
            reference.num,
            StreamData {
                dict,
                data: pattern.content.to_vec(),
            },
        );
        self.note_shown_whole(pattern.content);
        self.resources.patterns.push((resource.to_vec(), reference));
        true
    }

    /// Registers an `/ICCBased` colour space under a resource name (8.6.5.5).
    ///
    /// The profile goes into the file **verbatim**, as the stream the space
    /// points at, and the reader does the colour management. That is what
    /// makes an ICC-tagged colour a translation rather than a conversion:
    /// nothing here evaluates a profile, so nothing here can be wrong about
    /// one.
    ///
    /// `components` is 8.6.5.5's `/N`, and Table 66 permits **only 1, 3 or 4**
    /// — a profile with any other channel count has no `/ICCBased` spelling at
    /// all, and this returns `false` rather than writing a space no reader may
    /// accept. It is the caller's job to name that narrowing; a silent
    /// substitution here would be a colour the file did not ask for.
    ///
    /// `/Alternate` is deliberately absent. 8.6.5.5 defaults it by `/N` to
    /// `DeviceGray`, `DeviceRGB` or `DeviceCMYK`, which is exactly what a
    /// caller with no better information would have written — and writing the
    /// default out would say it twice and invite the two to disagree.
    ///
    /// Returns false for an empty profile, which is not a profile, and for a
    /// component count Table 66 does not allow.
    ///
    /// The colours of one scanner, for a page and for the image that came from it:
    ///
    /// ```
    /// # use tinker_pdf_cos::{CompressedImage, DocumentBuilder, ImageColorSpace, ImageData};
    /// # let profile = b"an ICC profile";
    /// let mut builder = DocumentBuilder::new();
    /// assert!(builder.add_icc_color_space(b"Scanner", profile, 3));
    /// assert!(!builder.add_icc_color_space(b"Two", profile, 2), "one, three or four");
    ///
    /// let scan = CompressedImage {
    ///     width: 1,
    ///     height: 1,
    ///     bits_per_component: 8,
    ///     color_space: ImageColorSpace::Icc { resource: b"Scanner", components: 3 },
    ///     filter: None,
    ///     data: &[200, 180, 140],
    ///     color_key_mask: None,
    ///     soft_mask: None,
    /// };
    /// assert!(builder.add_image(b"Scan", &ImageData::Compressed(scan)));
    /// ```
    pub fn add_icc_color_space(&mut self, resource: &[u8], profile: &[u8], components: u8) -> bool {
        if profile.is_empty() || !matches!(components, 1 | 3 | 4) {
            return false;
        }
        let mut dict = Dict::new();
        dict.insert(self.names.intern(b"N"), Object::Int(i64::from(components)));
        let stream = self.allocate();
        self.objects.insert_stream(
            stream.num,
            StreamData {
                dict,
                data: profile.to_vec(),
            },
        );

        // 8.6.5.5's space is the two-element array `[/ICCBased stream]`, and it
        // is written as an indirect object so one profile serves every page
        // that names it rather than being copied into each `/Resources`.
        let space = self.allocate();
        self.objects.insert(
            space.num,
            Object::Array(vec![
                Object::Name(self.names.intern(b"ICCBased")),
                Object::Ref(stream),
            ]),
        );
        self.resources.color_spaces.push((resource.to_vec(), space));
        self.resources
            .icc_channels
            .insert(resource.to_vec(), components);
        // The name now means this space; a tint or CIE space registered
        // under it earlier no longer does.
        self.resources.tints.remove(resource);
        self.resources.cie.remove(resource);
        self.separations.remove(resource);
        true
    }

    /// Registers a CIE-based colour space — `/CalGray`, `/CalRGB` or `/Lab`
    /// (8.6.5.2–8.6.5.4) — under a resource name.
    ///
    /// The space is `[/CalGray dict]`, `[/CalRGB dict]` or `[/Lab dict]`,
    /// written as an indirect array so one space serves every page and image
    /// that names it, as [`DocumentBuilder::add_icc_color_space`]'s does. The
    /// dictionary carries `/WhitePoint` always and each other parameter only
    /// where it differs from Tables 63–65's default. A page names it with
    /// [`PageBuilder::set_fill_cie`] and [`PageBuilder::set_stroke_cie`], and
    /// an image with [`ImageColorSpace::Cie`].
    ///
    /// A CIE-based space is device-independent, so no [`ArchivalProfile`]
    /// refuses one: 6.2.3.3's question is about device colour.
    ///
    /// Returns false, registering nothing, for parameters
    /// [`CieSpace::is_valid`] refuses.
    ///
    /// Greys that are as dark on every screen, and a white that is none:
    ///
    /// ```
    /// # use tinker_pdf_cos::{CieSpace, DocumentBuilder};
    /// let gray = |white| CieSpace::CalGray { white, black: [0.0; 3], gamma: 2.2 };
    /// let mut builder = DocumentBuilder::new();
    /// assert!(builder.add_cie_color_space(b"Grey", &gray([0.9505, 1.0, 1.089])));
    /// assert!(!builder.add_cie_color_space(b"Dim", &gray([0.9505, 0.5, 1.089])));
    /// builder.add_page(200.0, 100.0, |page| {
    ///     assert!(page.set_fill_cie(b"Grey", &[0.5]));
    ///     page.raw(b"20 20 160 60 re f");
    /// });
    /// ```
    pub fn add_cie_color_space(&mut self, resource: &[u8], space: &CieSpace) -> bool {
        if !space.is_valid() {
            return false;
        }
        let numbers =
            |values: &[f64]| Object::Array(values.iter().map(|v| Object::Real(*v)).collect());
        let mut dict = Dict::new();
        let (family, white, black): (&[u8], &[f64; 3], &[f64; 3]) = match space {
            CieSpace::CalGray { white, black, .. } => (b"CalGray", white, black),
            CieSpace::CalRgb { white, black, .. } => (b"CalRGB", white, black),
            CieSpace::Lab { white, black, .. } => (b"Lab", white, black),
        };
        dict.insert(self.names.intern(b"WhitePoint"), numbers(white));
        if black.iter().any(|v| *v != 0.0) {
            dict.insert(self.names.intern(b"BlackPoint"), numbers(black));
        }
        match space {
            CieSpace::CalGray { gamma, .. } => {
                if *gamma != 1.0 {
                    dict.insert(self.names.intern(b"Gamma"), Object::Real(*gamma));
                }
            }
            CieSpace::CalRgb { gamma, matrix, .. } => {
                if *gamma != [1.0; 3] {
                    dict.insert(self.names.intern(b"Gamma"), numbers(gamma));
                }
                if *matrix != [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0] {
                    dict.insert(self.names.intern(b"Matrix"), numbers(matrix));
                }
            }
            CieSpace::Lab { range, .. } => {
                if *range != [-100.0, 100.0, -100.0, 100.0] {
                    dict.insert(self.names.intern(b"Range"), numbers(range));
                }
            }
        }
        let reference = self.allocate();
        self.objects.insert(
            reference.num,
            Object::Array(vec![
                Object::Name(self.names.intern(family)),
                Object::Dict(dict),
            ]),
        );
        self.resources
            .color_spaces
            .push((resource.to_vec(), reference));
        self.resources.cie.insert(resource.to_vec(), *space);
        // The name now means this space and nothing registered before it.
        self.resources.icc_channels.remove(resource);
        self.resources.tints.remove(resource);
        self.separations.remove(resource);
        true
    }

    /// Registers a `/Separation` colour space under a resource name
    /// (8.6.6.4): one colorant, `colorant`, whose tint is turned into a colour
    /// in `alternate` by `tint`.
    ///
    /// The space is `[/Separation /colorant /Alternate tint]`, written as an
    /// indirect array so one space serves every page and every image that
    /// names it; the tint transform is written as its own object. A
    /// [`Function::Exponential`] from `[0 1]` is the ordinary transform — at
    /// tint 0 its `c0` (no ink), at tint 1 its `c1` (the ink at full
    /// strength) — and any one-input function is accepted.
    ///
    /// `/All` and `/None` are 8.6.6.4's two special colorant names and are
    /// written like any other: marking every separation, and marking none.
    ///
    /// **Refused under an [`ArchivalProfile`]** whose destination profile does
    /// not admit `alternate`: the alternate is what a reader without the ink
    /// paints, which makes it a device colour in 6.2.3.3's sense. Under parts
    /// 2 to 4 it is refused too when a `/Separation` for the same colorant was
    /// written before with another alternate or another transform, with
    /// [`ArchivalRefusal::InconsistentSeparation`]: ISO 19005-2 6.2.4.4 makes
    /// every `/Separation` array of one name in a file agree on both,
    /// compared as the objects written — so the same ramp spelled the same
    /// way is admitted under any resource name, and re-registering a name with
    /// a different one is not, since a page begun before still draws with the
    /// first.
    ///
    /// Returns false, registering nothing, for an empty colorant name, a
    /// transform that is not a function of one input producing one value per
    /// `alternate` component, or the archival refusals above.
    ///
    /// An ink that a press has a plate of its own for, and that is a dark red where there is none:
    ///
    /// ```
    /// # use tinker_pdf_cos::{DeviceSpace, DocumentBuilder, Function};
    /// let red = |full: Vec<f64>| Function::Exponential {
    ///     domain: [0.0, 1.0],
    ///     c0: vec![0.0; full.len()],
    ///     c1: full,
    ///     n: 1.0,
    /// };
    /// let mut builder = DocumentBuilder::new();
    /// let mut add = |name: &[u8], tint: &Function| {
    ///     builder.add_separation_color_space(name, b"House Red", DeviceSpace::Cmyk, tint)
    /// };
    /// assert!(add(b"Red", &red(vec![0.0, 1.0, 0.8, 0.2])));
    /// assert!(!add(b"Pink", &red(vec![0.0, 1.0, 0.8])), "the black is missing");
    /// ```
    pub fn add_separation_color_space(
        &mut self,
        resource: &[u8],
        colorant: &[u8],
        alternate: DeviceSpace,
        tint: &Function,
    ) -> bool {
        if colorant.is_empty() || !tint.is_valid(1, alternate.components() as usize) {
            return false;
        }
        if !DocumentBuilder::admits_device_space(self.profile.as_ref(), alternate) {
            self.refuse(ArchivalRefusal::DeviceColour { space: alternate });
            return false;
        }
        // 6.2.4.4 compares the PDF objects. Two `Function` values that are
        // equal are written as the same object, and two that differ are not
        // (`write_function` is a pure function of the value).
        let disagrees = self
            .inks
            .get(colorant)
            .is_some_and(|(space, transform)| *space != alternate || transform != tint);
        if disagrees && self.binds_spot_rules() {
            self.refuse(ArchivalRefusal::InconsistentSeparation {
                colorant: colorant.to_vec(),
            });
            return false;
        }
        self.inks
            .entry(colorant.to_vec())
            .or_insert_with(|| (alternate, tint.clone()));
        let function = self.write_function(tint);
        let space = self.allocate();
        self.objects.insert(
            space.num,
            Object::Array(vec![
                Object::Name(self.names.intern(b"Separation")),
                Object::Name(self.names.intern(colorant)),
                Object::Name(self.names.intern(alternate.pdf_name())),
                Object::Ref(function),
            ]),
        );
        self.register_tint_space(resource, space, 1);
        self.separations
            .insert(resource.to_vec(), (colorant.to_vec(), space));
        true
    }

    /// Registers a `/DeviceN` colour space under a resource name (8.6.6.5):
    /// `colorants.len()` colorants, whose tints `tint` turns into a colour in
    /// `alternate`.
    ///
    /// The space is `[/DeviceN [/c1 … /cn] /Alternate tint attributes?]`,
    /// written as an indirect array. `tint` takes one input per colorant, in
    /// the order `colorants` names them, and produces one value per
    /// `alternate` component — which only [`Function::Calculator`] can, of the
    /// types this writer emits. `attributes`, when given, writes Table 71's
    /// `/Colorants` dictionary from `/Separation` spaces registered earlier
    /// with [`DocumentBuilder::add_separation_color_space`], each under its
    /// own colorant name, so a reader that renders one ink alone knows what
    /// that ink looks like.
    ///
    /// Refused under an [`ArchivalProfile`] on
    /// [`DocumentBuilder::add_separation_color_space`]'s terms, and under
    /// parts 2 to 4 also when a spot colour the space names has no entry in
    /// `attributes`' `/Colorants`, with
    /// [`ArchivalRefusal::UndescribedColorant`] (ISO 19005-2 6.2.4.4). A spot
    /// colour is any colorant but `/None` and DeviceCMYK's four process
    /// colorants, `/Cyan`, `/Magenta`, `/Yellow` and `/Black`, so a space of
    /// spot inks needs `attributes`, and one of process inks does not.
    ///
    /// Returns false, registering nothing, for no colorants or more than 32
    /// (Annex C's limit, and so what a reader is entitled to stop at), an
    /// empty colorant name, `/All` (8.6.6.5 reserves it for `/Separation`), a
    /// name given twice
    /// (8.6.6.5 allows only `/None` to repeat), a transform that does not map
    /// `colorants.len()` inputs to the alternate's components, an attribute
    /// naming a resource that is not a registered `/Separation`, or the
    /// archival refusal.
    ///
    /// Black on gold, two inks that are laid over one another, and what each looks like alone:
    ///
    /// ```
    /// # use tinker_pdf_cos::{
    /// #     CalculatorOp, DeviceNAttributes, DeviceSpace, DocumentBuilder, Function,
    /// # };
    /// let mut builder = DocumentBuilder::new();
    /// let gold =
    ///     Function::Exponential { domain: [0.0, 1.0], c0: vec![0.0], c1: vec![0.4], n: 1.0 };
    /// builder.add_separation_color_space(b"Gold", b"Gold 871", DeviceSpace::Gray, &gold);
    ///
    /// // How dark both are: `{ exch 0.4 mul add }`, of the gold and the black.
    /// let program = vec![
    ///     CalculatorOp::Operator("exch"),
    ///     CalculatorOp::Number(0.4),
    ///     CalculatorOp::Operator("mul"),
    ///     CalculatorOp::Operator("add"),
    /// ];
    /// let domain = vec![[0.0, 1.0]; 2];
    /// let both = Function::Calculator { domain, range: vec![[0.0, 1.0]], program };
    /// let (inks, space) = ([&b"Gold 871"[..], b"Black"], DeviceSpace::Gray);
    /// let known = DeviceNAttributes { colorants: &[b"Gold"] };
    /// assert!(builder.add_device_n_color_space(b"Label", &inks, space, &both, Some(&known)));
    /// assert!(builder.add_device_n_color_space_with(b"Same", &inks, space, &both, &[b"Gold"]));
    /// builder.add_page(200.0, 100.0, |page| assert!(page.set_fill_tint(b"Label", &[1.0, 0.2])));
    /// ```
    pub fn add_device_n_color_space(
        &mut self,
        resource: &[u8],
        colorants: &[&[u8]],
        alternate: DeviceSpace,
        tint: &Function,
        attributes: Option<&DeviceNAttributes<'_>>,
    ) -> bool {
        if colorants.is_empty() || colorants.len() > MAX_DEVICE_N_COLORANTS {
            return false;
        }
        let mut seen = BTreeSet::new();
        for colorant in colorants {
            if colorant.is_empty()
                || *colorant == b"All"
                || (*colorant != b"None" && !seen.insert(*colorant))
            {
                return false;
            }
        }
        if !tint.is_valid(colorants.len(), alternate.components() as usize) {
            return false;
        }
        let mut described = Vec::new();
        if let Some(attributes) = attributes {
            for named in attributes.colorants {
                let Some((colorant, space)) = self.separations.get(*named) else {
                    return false;
                };
                described.push((colorant.clone(), *space));
            }
        }
        if !DocumentBuilder::admits_device_space(self.profile.as_ref(), alternate) {
            self.refuse(ArchivalRefusal::DeviceColour { space: alternate });
            return false;
        }
        if self.binds_spot_rules() {
            let undescribed = colorants.iter().find(|colorant| {
                **colorant != b"None"
                    && !PROCESS_COLORANTS.contains(*colorant)
                    && !described.iter().any(|(name, _)| name == *colorant)
            });
            if let Some(colorant) = undescribed {
                self.refuse(ArchivalRefusal::UndescribedColorant {
                    colorant: colorant.to_vec(),
                });
                return false;
            }
        }

        let function = self.write_function(tint);
        let mut space = vec![
            Object::Name(self.names.intern(b"DeviceN")),
            Object::Array(
                colorants
                    .iter()
                    .map(|colorant| Object::Name(self.names.intern(colorant)))
                    .collect(),
            ),
            Object::Name(self.names.intern(alternate.pdf_name())),
            Object::Ref(function),
        ];
        if attributes.is_some() {
            let mut table = Dict::new();
            for (colorant, reference) in described {
                table.insert(self.names.intern(&colorant), Object::Ref(reference));
            }
            let mut dict = Dict::new();
            dict.insert(self.names.intern(b"Colorants"), Object::Dict(table));
            space.push(Object::Dict(dict));
        }
        let reference = self.allocate();
        self.objects.insert(reference.num, Object::Array(space));
        self.register_tint_space(resource, reference, colorants.len());
        self.separations.remove(resource);
        true
    }

    /// [`DocumentBuilder::add_device_n_color_space`] with the names its
    /// [`DeviceNAttributes::colorants`] would hold beside it, none of them for
    /// a space without attributes: for a caller that has them as a list of its
    /// own, as every language over the C ABI does
    /// (`docs/design/bindings-write.md`, *Values a host builds*).
    pub fn add_device_n_color_space_with(
        &mut self,
        resource: &[u8],
        colorants: &[&[u8]],
        alternate: DeviceSpace,
        tint: &Function,
        separations: &[&[u8]],
    ) -> bool {
        let attributes = DeviceNAttributes {
            colorants: separations,
        };
        let attributes = (!separations.is_empty()).then_some(&attributes);
        self.add_device_n_color_space(resource, colorants, alternate, tint, attributes)
    }

    /// Puts a `/Separation` or `/DeviceN` space into `/ColorSpace` under
    /// `resource`, with how many tints it takes.
    fn register_tint_space(&mut self, resource: &[u8], space: ObjRef, components: usize) {
        self.resources.color_spaces.push((resource.to_vec(), space));
        self.resources.tints.insert(resource.to_vec(), components);
        self.resources.icc_channels.remove(resource);
        self.resources.cie.remove(resource);
    }

    /// The indirect colour space registered under `resource`, the latest
    /// registration winning as it does in `/Resources`.
    fn color_space_ref(&self, resource: &[u8]) -> Option<ObjRef> {
        self.resources
            .color_spaces
            .iter()
            .rev()
            .find(|(name, _)| name == resource)
            .map(|(_, reference)| *reference)
    }

    /// Writes a function as an indirect object, returning its reference.
    ///
    /// Indirect rather than inline so a sub-function is one object rather than
    /// a dictionary nested inside a dictionary, which is what makes the
    /// stitching case readable in a dump. Only called once the function has
    /// been validated, so the recursion here is bounded by
    /// [`MAX_FUNCTION_DEPTH`] rather than by the caller.
    fn write_function(&mut self, function: &Function) -> ObjRef {
        let mut dict = Dict::new();
        match function {
            Function::Exponential { domain, c0, c1, n } => {
                dict.insert(self.names.intern(b"FunctionType"), Object::Int(2));
                dict.insert(
                    self.names.intern(b"Domain"),
                    Object::Array(domain.iter().map(|v| Object::Real(*v)).collect()),
                );
                dict.insert(
                    self.names.intern(b"C0"),
                    Object::Array(c0.iter().map(|v| Object::Real(*v)).collect()),
                );
                dict.insert(
                    self.names.intern(b"C1"),
                    Object::Array(c1.iter().map(|v| Object::Real(*v)).collect()),
                );
                dict.insert(self.names.intern(b"N"), Object::Real(*n));
            }
            Function::Stitching {
                domain,
                functions,
                bounds,
                encode,
            } => {
                let refs: Vec<ObjRef> = functions.iter().map(|f| self.write_function(f)).collect();
                dict.insert(self.names.intern(b"FunctionType"), Object::Int(3));
                dict.insert(
                    self.names.intern(b"Domain"),
                    Object::Array(domain.iter().map(|v| Object::Real(*v)).collect()),
                );
                dict.insert(
                    self.names.intern(b"Functions"),
                    Object::Array(refs.iter().map(|r| Object::Ref(*r)).collect()),
                );
                dict.insert(
                    self.names.intern(b"Bounds"),
                    Object::Array(bounds.iter().map(|v| Object::Real(*v)).collect()),
                );
                dict.insert(
                    self.names.intern(b"Encode"),
                    Object::Array(
                        encode
                            .iter()
                            .flat_map(|pair| [Object::Real(pair[0]), Object::Real(pair[1])])
                            .collect(),
                    ),
                );
            }
            Function::Sampled {
                domain,
                range,
                size,
                samples,
            } => {
                // 7.10.2: a type 0 function is a **stream**, its samples the
                // stream's data.
                let pairs = |values: &[[f64; 2]]| {
                    Object::Array(
                        values
                            .iter()
                            .flat_map(|pair| [Object::Real(pair[0]), Object::Real(pair[1])])
                            .collect(),
                    )
                };
                dict.insert(self.names.intern(b"FunctionType"), Object::Int(0));
                dict.insert(self.names.intern(b"Domain"), pairs(domain));
                dict.insert(self.names.intern(b"Range"), pairs(range));
                dict.insert(
                    self.names.intern(b"Size"),
                    Object::Array(size.iter().map(|n| Object::Int(i64::from(*n))).collect()),
                );
                dict.insert(self.names.intern(b"BitsPerSample"), Object::Int(16));
                let data: Vec<u8> = samples.iter().flat_map(|s| s.to_be_bytes()).collect();
                let reference = self.allocate();
                self.objects
                    .insert_stream(reference.num, StreamData { dict, data });
                return reference;
            }
            Function::Calculator {
                domain,
                range,
                program,
            } => {
                // 7.10.5: a type 4 function is a **stream**, its program the
                // stream's data.
                let pairs = |values: &[[f64; 2]]| {
                    Object::Array(
                        values
                            .iter()
                            .flat_map(|pair| [Object::Real(pair[0]), Object::Real(pair[1])])
                            .collect(),
                    )
                };
                dict.insert(self.names.intern(b"FunctionType"), Object::Int(4));
                dict.insert(self.names.intern(b"Domain"), pairs(domain));
                dict.insert(self.names.intern(b"Range"), pairs(range));
                let mut data = Vec::new();
                calculator_text(program, &mut data);
                let reference = self.allocate();
                self.objects
                    .insert_stream(reference.num, StreamData { dict, data });
                return reference;
            }
        }

        let reference = self.allocate();
        self.objects.insert(reference.num, Object::Dict(dict));
        reference
    }

    /// Whether embedded fonts are cut down to the glyphs the document draws.
    ///
    /// On by default: a whole CJK face to set a line of Latin text is tens of
    /// megabytes, and subsetting is what makes embedding practical at all.
    /// Turn it off for a file that will be edited afterwards by something
    /// needing the other glyphs, which is the one case where the full face
    /// earns its size.
    ///
    /// A form that somebody else fills in later, in letters that are not on it yet:
    ///
    /// ```
    /// # use tinker_pdf_cos::{font, pages, CosDocument, DocumentBuilder};
    /// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
    /// # let program = std::fs::read(path)?;
    /// let mut form = DocumentBuilder::new();
    /// form.set_subset_fonts(false);
    /// form.add_embedded_font(b"F", b"TwoColours", &program);
    /// form.add_page(200.0, 100.0, |page| page.text(b"F", 12.0, 20.0, 40.0, " "));
    /// let (file, whole) = form.finish_reporting();
    /// assert!(whole.is_empty(), "it was asked for");
    ///
    /// let doc = CosDocument::open(file)?;
    /// let page = pages::at(&doc, 0).ok_or("no page")?;
    /// let fonts = font::from_resources(&doc, page.resources.as_deref().ok_or("no resources")?);
    /// let font = fonts.get(&doc.intern(b"F")).and_then(|font| font.program()).ok_or("no font")?;
    /// assert_eq!(doc.stream_decoded(font.stream)?, program);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn set_subset_fonts(&mut self, subset: bool) {
        self.subset_fonts = subset;
    }

    /// Joins what the operators a caller wrote showed
    /// ([`DocumentBuilder::note_shown`]) to what the builder's own calls drew,
    /// in the encoding each font is written with. A simple embedded font's
    /// codes are the characters `WinAnsiEncoding` gives them, which its
    /// subset is cut by. A composite font's are `/Identity-H` CIDs, each the
    /// glyph its program gives it — `.notdef` for one the program does not
    /// carry — which its subset keeps and `/W` measures, with no text for
    /// `/ToUnicode`, since the operators state none. A CJK font's the document
    /// names are the characters themselves, whose widths it states. Content
    /// that showed text in the font it is drawn in gives every embedded font
    /// every code, and every CJK font its characters.
    fn join_shown(
        &mut self,
        used: &mut BTreeMap<FontNumber, BTreeSet<char>>,
        drawn: &mut BTreeMap<FontNumber, BTreeMap<u16, String>>,
    ) {
        let shown = std::mem::take(&mut self.shown);
        let inherited = self.shown_inherited.take();
        let every = inherited.is_some();
        self.join_shown_cjk(&shown, &inherited.unwrap_or_default());
        for font in &self.embedded {
            let codes = shown.get(&font.font_ref.num);
            if codes.is_none() && !every {
                continue;
            }
            let characters = used.entry(font.font_ref.num).or_default();
            if every {
                characters.extend((0..=u8::MAX).map(win_ansi_char));
            } else if let Some(codes) = codes {
                let bytes = codes.iter().filter_map(|&code| u8::try_from(code).ok());
                characters.extend(bytes.map(win_ansi_char));
            }
        }
        for font in &self.cid_fonts {
            let codes = shown.get(&font.font_ref.num);
            if codes.is_none() && !every {
                continue;
            }
            let Some(kind) = FontProgram::parse(&font.program) else {
                continue;
            };
            let count = u16::try_from(kind.glyph_count()).unwrap_or(u16::MAX);
            let glyphs = drawn.entry(font.font_ref.num).or_default();
            if every {
                for glyph in 0..count {
                    glyphs.entry(glyph).or_default();
                }
            } else if let Some(codes) = codes {
                for code in codes.iter().filter_map(|&code| u16::try_from(code).ok()) {
                    // 9.7.6.3: a CID with no glyph is drawn as CID 0's.
                    let glyph = kind.glyph_for_code(code);
                    glyphs
                        .entry(if glyph < count { glyph } else { 0 })
                        .or_default();
                }
            }
        }
    }

    /// Writes the font dictionaries, cutting each program down to the
    /// characters the pages drew with it.
    fn write_embedded_fonts(&mut self, used: &BTreeMap<FontNumber, BTreeSet<char>>) {
        let embedded = std::mem::take(&mut self.embedded);
        let empty = BTreeSet::new();

        for font in embedded {
            self.flush();
            let characters = used.get(&font.font_ref.num).unwrap_or(&empty);
            let text: String = characters.iter().copied().collect();

            // A subset that cannot be built is not a reason to fail the
            // document: the whole face is larger and correct, which is the
            // right way round (ruling 2). What ruling 10 does not licence is
            // silence, so the refusal is recorded with the resource it is
            // about — until August 2026 the only observable difference was the
            // missing `ABCDEF+` tag.
            let (program, subsetted) = if self.subset_fonts {
                let glyphs = tinker_pdf_font::glyphs_for(&font.program, &text);
                if !text.is_empty() && glyphs.is_empty() {
                    // The document drew text with this font and the font
                    // claims none of it: a missing or unreadable `cmap`, most
                    // likely, or a symbolic font addressed some other way.
                    // Subsetting on that evidence would keep `.notdef` alone
                    // and every letter would come out blank — which reads as
                    // a rendering bug rather than a subsetting one, and so
                    // gets found far too late.
                    self.embedded_whole.push(EmbeddedWhole {
                        resource: font.resource.clone(),
                        base_font: font.base_font.clone(),
                        bytes: font.program.len(),
                        reason: SubsetRefusal::NoGlyphResolved,
                    });
                    (font.program.clone(), false)
                } else {
                    match subset_smaller_than(&font.program, &glyphs) {
                        Ok(reduced) => (reduced, true),
                        Err(reason) => {
                            self.embedded_whole.push(EmbeddedWhole {
                                resource: font.resource.clone(),
                                base_font: font.base_font.clone(),
                                bytes: font.program.len(),
                                reason,
                            });
                            (font.program.clone(), false)
                        }
                    }
                }
            } else {
                (font.program.clone(), false)
            };

            // 9.6.4: a subset font name carries a six-letter tag and a plus
            // sign, which is how a reader knows the embedded program is not
            // the whole face.
            let base_font = if subsetted {
                let mut tagged = subset_tag(&program);
                tagged.extend_from_slice(&font.base_font);
                tagged
            } else {
                font.base_font.clone()
            };

            self.write_font_objects(&font, &program, &base_font);
        }
    }

    /// A font descriptor (9.8.1 Table 120) stating `figures`, its program the
    /// stream `file` names under the key 9.9 Table 126 gives it, where the
    /// document embeds one.
    fn font_descriptor(
        &self,
        base_font: &[u8],
        figures: &Figures,
        file: Option<(&[u8], ObjRef)>,
    ) -> Dict {
        let mut descriptor = Dict::new();
        descriptor.insert(
            Name::TYPE,
            Object::Name(self.names.intern(b"FontDescriptor")),
        );
        descriptor.insert(
            self.names.intern(b"FontName"),
            Object::Name(self.names.intern(base_font)),
        );
        descriptor.insert(self.names.intern(b"Flags"), Object::Int(figures.flags));
        descriptor.insert(
            self.names.intern(b"FontBBox"),
            Object::Array(figures.bbox.map(Object::Int).to_vec()),
        );
        descriptor.insert(
            self.names.intern(b"ItalicAngle"),
            figures.italic_angle.clone(),
        );
        for (key, value) in [
            (&b"Ascent"[..], figures.ascent),
            (b"Descent", figures.descent),
            (b"CapHeight", figures.cap_height),
            (b"StemV", figures.stem_v),
        ] {
            descriptor.insert(self.names.intern(key), Object::Int(value));
        }
        if let Some((key, file)) = file {
            descriptor.insert(self.names.intern(key), Object::Ref(file));
        }
        descriptor
    }

    /// Writes an embedded font program's stream, `entry` what
    /// [`FontProgram::file_entry`] gives for it.
    fn write_font_file(
        &mut self,
        file: ObjRef,
        entry: (&'static [u8], Option<&'static [u8]>),
        program: Vec<u8>,
    ) {
        let mut dict = Dict::new();
        match entry.1 {
            // 9.9 Table 126: a `/FontFile3` stream states what kind of program
            // it carries, and it is the only thing in the file that does.
            Some(subtype) => {
                dict.insert(
                    self.names.intern(b"Subtype"),
                    Object::Name(self.names.intern(subtype)),
                );
            }
            // /Length1 is the embedded program's length — the subset's, not
            // the original's, since the subset is what the stream contains.
            None => {
                dict.insert(
                    self.names.intern(b"Length1"),
                    Object::Int(program.len() as i64),
                );
            }
        }
        self.objects.insert_stream(
            file.num,
            StreamData {
                dict,
                data: program,
            },
        );
    }

    /// `program` as the font `resource` embeds it, cut down to `glyphs`, and
    /// the name it is embedded under: `base_font`, with the subset's tag
    /// (9.6.4) where it was cut. A program that cannot be cut smaller is
    /// embedded whole and reported (ruling 10).
    fn cut_program(
        &mut self,
        resource: &[u8],
        base_font: &[u8],
        program: &[u8],
        glyphs: &BTreeSet<u16>,
    ) -> (Vec<u8>, Vec<u8>) {
        if self.subset_fonts {
            match subset_smaller_than(program, glyphs) {
                Ok(reduced) => {
                    let mut tagged = subset_tag(&reduced);
                    tagged.extend_from_slice(base_font);
                    return (reduced, tagged);
                }
                Err(reason) => self.embedded_whole.push(EmbeddedWhole {
                    resource: resource.to_vec(),
                    base_font: base_font.to_vec(),
                    bytes: program.len(),
                    reason,
                }),
            }
        }
        (program.to_vec(), base_font.to_vec())
    }

    fn write_font_objects(&mut self, font: &Embedded, program: &[u8], base_font: &[u8]) {
        // Widths come from the *original* program. Subsetting never moves a
        // glyph identifier, so the `hmtx` entry is still the right one, and
        // reading them from the subset would be no different — but reading
        // them from the original says plainly that it does not depend on
        // which glyphs survived.
        let Some(kind) = FontProgram::parse(&font.program) else {
            return;
        };

        // 9.6.6.4: /FirstChar../LastChar with one width each, in glyph space
        // thousandths: that of the glyph the encoding declared below gives the
        // code, whose characters from 0x80 to 0x9F are not Latin-1's.
        const FIRST: u8 = 32;
        const LAST: u8 = 255;
        let mut widths = Vec::with_capacity(usize::from(LAST - FIRST) + 1);
        let mut differences = Vec::new();
        for code in FIRST..=LAST {
            let glyph = kind.glyph_for_char(win_ansi_char(code));
            let width = glyph.and_then(|glyph| kind.width(glyph)).unwrap_or(500.0);
            widths.push(Object::Real(width.round()));
            if let Some(name) = glyph.and_then(|glyph| kind.name_beside(code, glyph)) {
                differences.push((code, name));
            }
        }

        let entry = kind.file_entry(false);
        self.write_font_file(font.file_ref, entry, program.to_vec());

        // 9.8.2 Table 123: bit 6 marks a non-symbolic font, which is what an
        // explicit /Encoding requires; a symbolic one is read through its own
        // cmap and must not carry one.
        let descriptor = self.simple_descriptor(
            &kind,
            base_font,
            &Figures::assumed(NONSYMBOLIC),
            font.file_ref,
        );
        self.objects
            .insert(font.descriptor_ref.num, Object::Dict(descriptor));

        let mut dict = Dict::new();
        dict.insert(Name::TYPE, Object::Name(self.names.intern(b"Font")));
        dict.insert(
            self.names.intern(b"Subtype"),
            Object::Name(self.names.intern(kind.simple_subtype())),
        );
        dict.insert(
            self.names.intern(b"BaseFont"),
            Object::Name(self.names.intern(base_font)),
        );
        self.put_encoding(&mut dict, &differences);
        dict.insert(
            self.names.intern(b"FirstChar"),
            Object::Int(i64::from(FIRST)),
        );
        dict.insert(self.names.intern(b"LastChar"), Object::Int(i64::from(LAST)));
        dict.insert(self.names.intern(b"Widths"), Object::Array(widths));
        dict.insert(
            self.names.intern(b"FontDescriptor"),
            Object::Ref(font.descriptor_ref),
        );
        if !differences.is_empty() {
            let texts: Vec<(u8, String)> = (FIRST..=LAST)
                .map(|code| (code, win_ansi_char(code).to_string()))
                .collect();
            let texts = texts.iter().map(|(code, text)| (*code, text.as_str()));
            self.put_to_unicode(&mut dict, texts);
        }

        self.objects.insert(font.font_ref.num, Object::Dict(dict));
    }

    /// Writes the composite font dictionaries (9.7.6, 9.7.4).
    ///
    /// `drawn` is every glyph every page drew with each composite font,
    /// and the text it stood for. Three independent things come out of it and
    /// they are written from three different places: the **subset** from the
    /// glyph ids, `/W` from the *original* program's `hmtx` for those ids, and
    /// `/ToUnicode` from the text. None of the three can stand in for another.
    ///
    /// A simple font text was set in over the same program draws from the same
    /// stream, so the subset keeps its glyphs too.
    fn write_cid_fonts(&mut self, drawn: &BTreeMap<FontNumber, BTreeMap<u16, String>>) {
        let fonts = std::mem::take(&mut self.cid_fonts);
        let empty = BTreeMap::new();

        for font in fonts {
            self.flush();
            let mapping = drawn.get(&font.font_ref.num).unwrap_or(&empty);

            // 9.7.4.2: glyph 0 is `.notdef` and a font without it is a font a
            // reader cannot fall back through.
            let mut ids: BTreeSet<u16> = crate::sort::set(mapping.keys().copied());
            ids.insert(0);
            // One stream serves both where 9.9 Table 126 gives it one key and
            // one subtype under either, as it does an sfnt.
            let shared = FontProgram::parse(&font.program)
                .filter(|kind| kind.file_entry(true) == kind.file_entry(false))
                .and_then(|_| {
                    self.simple_fonts
                        .iter()
                        .position(|simple| simple.wants(&font.program))
                });
            if let Some(simple) = shared.and_then(|at| self.simple_fonts.get(at)) {
                ids.extend(simple.glyphs());
            }

            let (program, base_font) =
                self.cut_program(&font.resource, &font.base_font, &font.program, &ids);
            if let Some(simple) = shared.and_then(|at| self.simple_fonts.get_mut(at)) {
                simple.set_embedded(font.file_ref, &base_font);
            }

            self.write_cid_font_objects(&font, program, &base_font, mapping);
        }
    }

    fn write_cid_font_objects(
        &mut self,
        font: &CidFont,
        program: Vec<u8>,
        base_font: &[u8],
        mapping: &BTreeMap<u16, String>,
    ) {
        // From the **original** program, for `write_font_objects`'s reason:
        // subsetting never moves a glyph identifier, and reading the metrics
        // from the face rather than from the cut-down copy says plainly that
        // the widths do not depend on which glyphs survived.
        let Some(kind) = FontProgram::parse(&font.program) else {
            return;
        };
        let Some(codes) = kind.codes() else {
            return;
        };
        // `/W` and `/ToUnicode` are functions of the **code**, and `drawn` is
        // keyed by glyph. The two are one number except under a CID-keyed
        // CFF, whose charset maps each glyph to its own CID; there the record
        // is rekeyed here, under the first-non-empty-text rule `drawn` was
        // gathered by, so the merge cannot depend on which number it ran on.
        let mut by_code: BTreeMap<u16, String> = BTreeMap::new();
        for (glyph, text) in mapping {
            let entry = by_code.entry(codes.code(*glyph)).or_default();
            if entry.is_empty() && !text.is_empty() {
                entry.clone_from(text);
            }
        }

        let entry = kind.file_entry(true);
        self.write_font_file(font.file_ref, entry, program);

        // 9.8.2 Table 123 bit 3: symbolic. A composite font under
        // `/Identity-H` has no `/Encoding` a code could be looked up in, so it
        // is symbolic by construction — and bit 6, which the simple-font path
        // sets, is the flag that says the opposite and requires an encoding.
        let figures = if font.text {
            Figures::of(&font.program, SYMBOLIC)
        } else {
            Figures::assumed(SYMBOLIC)
        };
        let descriptor = self.font_descriptor(base_font, &figures, Some((entry.0, font.file_ref)));
        self.objects
            .insert(font.descriptor_ref.num, Object::Dict(descriptor));

        // 9.7.3: the descendant's registry, ordering and supplement. Identity
        // ordering is what `/Identity-H` means on the other side of the pair,
        // and a descendant claiming some other ordering while the encoding
        // says Identity is a font whose two halves disagree.
        let mut system = Dict::new();
        system.insert(
            self.names.intern(b"Registry"),
            Object::String(PdfString::literal(b"Adobe".to_vec())),
        );
        system.insert(
            self.names.intern(b"Ordering"),
            Object::String(PdfString::literal(b"Identity".to_vec())),
        );
        system.insert(self.names.intern(b"Supplement"), Object::Int(0));

        let mut descendant = Dict::new();
        descendant.insert(Name::TYPE, Object::Name(self.names.intern(b"Font")));
        descendant.insert(
            self.names.intern(b"Subtype"),
            Object::Name(self.names.intern(kind.descendant_subtype())),
        );
        descendant.insert(
            self.names.intern(b"BaseFont"),
            Object::Name(self.names.intern(base_font)),
        );
        descendant.insert(self.names.intern(b"CIDSystemInfo"), Object::Dict(system));
        descendant.insert(
            self.names.intern(b"FontDescriptor"),
            Object::Ref(font.descriptor_ref),
        );
        // 9.7.4.3: the width every CID not in `/W` takes. Written explicitly
        // so the absence of a `/W` entry has a stated answer rather than one a
        // reader has to know the default of.
        descendant.insert(self.names.intern(b"DW"), Object::Int(1000));
        if let Some(widths) = width_array(&kind, by_code.keys().copied(), font.text) {
            descendant.insert(self.names.intern(b"W"), Object::Array(widths));
        }
        // 9.7.4.2: `/Identity` makes the CID the glyph index. This is the
        // entry that makes an index addressable, and the reason `subset` may
        // be applied at all — it preserves glyph ids, so the map stays true.
        // Table 117 puts it on a CIDFontType2 and nowhere else; a
        // CIDFontType0 over a CFF that is not CID-keyed already uses the CID
        // as the glyph index, and writing the entry there would be an entry a
        // reader is entitled to ignore or to object to.
        if kind.descendant_subtype() == b"CIDFontType2" {
            descendant.insert(
                self.names.intern(b"CIDToGIDMap"),
                Object::Name(self.names.intern(b"Identity")),
            );
        }
        self.objects
            .insert(font.descendant_ref.num, Object::Dict(descendant));

        let mut dict = Dict::new();
        dict.insert(Name::TYPE, Object::Name(self.names.intern(b"Font")));
        dict.insert(
            self.names.intern(b"Subtype"),
            Object::Name(self.names.intern(b"Type0")),
        );
        dict.insert(
            self.names.intern(b"BaseFont"),
            Object::Name(self.names.intern(base_font)),
        );
        dict.insert(
            self.names.intern(b"Encoding"),
            Object::Name(self.names.intern(b"Identity-H")),
        );
        dict.insert(
            self.names.intern(b"DescendantFonts"),
            Object::Array(vec![Object::Ref(font.descendant_ref)]),
        );
        // No `/ToUnicode` at all when no glyph stood for anything: 9.10.3's
        // CMap grammar has no zero-entry `beginbfchar` section, so the only
        // alternatives are a stream that says something and no stream.
        if let Some(cmap) = to_unicode_cmap(&by_code) {
            self.objects.insert_stream(
                font.to_unicode_ref.num,
                StreamData {
                    dict: Dict::new(),
                    data: cmap,
                },
            );
            dict.insert(
                self.names.intern(b"ToUnicode"),
                Object::Ref(font.to_unicode_ref),
            );
        }
        self.objects.insert(font.font_ref.num, Object::Dict(dict));
    }

    /// Writes each colour face's Type 3 fonts (9.6.4): every font its runs'
    /// codes filled — and a face's first even where no run drew from it, since
    /// a page may name it — with the procedures of the glyphs drawn in it.
    fn write_colour_fonts(&mut self) {
        let faces = std::mem::take(&mut self.colour_fonts);
        for face in &faces {
            for part in &face.parts {
                self.flush();
                self.write_colour_part(face, part);
            }
        }
    }

    /// One of a colour face's Type 3 fonts: `/CharProcs` of the glyphs its
    /// codes were given, `/Encoding` naming them by code, `/Widths` in the
    /// 1000-unit glyph space `/FontMatrix` scales, the forms the procedures
    /// draw as its `/Resources`, a descriptor and `/ToUnicode`.
    fn write_colour_part(&mut self, face: &ColourFont, part: &ColourPart) {
        let scale = 1000.0 / f64::from(face.units_per_em);
        let matrix = (scale != 1.0).then_some([scale, 0.0, 0.0, scale, 0.0, 0.0]);
        let mut char_procs = Dict::new();
        let mut forms = Dict::new();
        let mut differences = Vec::new();
        let mut widths = Vec::new();
        let mut texts: BTreeMap<u16, String> = BTreeMap::new();
        let mut font_box: Option<[f64; 4]> = None;
        let mut first: Option<u8> = None;
        let mut previous: Option<u8> = None;
        for (k, id) in part.glyphs.iter().enumerate() {
            let (Some(code), Some(procedure)) = (colour_code(k), face.glyphs.get(id)) else {
                continue;
            };
            let name = format!("g{id}");
            // 9.6.5.1: a number in `/Differences` starts a run of codes, so a
            // run is restarted wherever a code does not follow the last.
            if previous.and_then(|p| p.checked_add(1)) != Some(code) {
                differences.push(Object::Int(i64::from(code)));
            }
            differences.push(Object::Name(self.names.intern(name.as_bytes())));
            // A code passed over — 32 — has no glyph and a width of 0.
            if let Some(previous) = previous {
                for _ in u16::from(previous) + 1..u16::from(code) {
                    widths.push(Object::Int(0));
                }
            }
            widths.push(Object::Real(procedure.width));
            first.get_or_insert(code);
            previous = Some(code);

            // Table 111: `d0`'s width is the one `/Widths` states, written
            // the same way.
            let mut content = Vec::new();
            crate::write::write_real(&mut content, procedure.width);
            content.extend_from_slice(b" 0 d0\n");
            if let (Some(bbox), Some((form_name, form_ref))) = (procedure.bbox, &procedure.form) {
                self.write_colour_form(procedure, bbox, matrix, *form_ref);
                forms.insert(self.names.intern(form_name), Object::Ref(*form_ref));
                crate::write::write_name(&mut content, form_name);
                content.extend_from_slice(b" Do\n");
                let marks = bbox.map(|v| v * scale);
                font_box = Some(match font_box {
                    None => marks,
                    Some(held) => [
                        held[0].min(marks[0]),
                        held[1].min(marks[1]),
                        held[2].max(marks[2]),
                        held[3].max(marks[3]),
                    ],
                });
            }
            let procedure_ref = self.allocate();
            self.objects.insert_stream(
                procedure_ref.num,
                StreamData {
                    dict: Dict::new(),
                    data: content,
                },
            );
            char_procs.insert(
                self.names.intern(name.as_bytes()),
                Object::Ref(procedure_ref),
            );
            if let Some(text) = face.texts.get(id).filter(|text| !text.is_empty()) {
                texts.insert(u16::from(code), text.clone());
            }
        }
        if widths.is_empty() {
            widths.push(Object::Int(0));
        }

        let widths_ref = self.allocate();
        self.objects.insert(widths_ref.num, Object::Array(widths));

        let mut descriptor = Dict::new();
        descriptor.insert(
            Name::TYPE,
            Object::Name(self.names.intern(b"FontDescriptor")),
        );
        descriptor.insert(
            self.names.intern(b"FontName"),
            Object::Name(self.names.intern(&face.name)),
        );
        // 9.8.2 Table 123 bit 3: symbolic, the glyphs being named by the
        // font's own `/Differences` and no standard encoding.
        descriptor.insert(self.names.intern(b"Flags"), Object::Int(4));
        descriptor.insert(self.names.intern(b"ItalicAngle"), Object::Int(0));
        let descriptor_ref = self.allocate();
        self.objects
            .insert(descriptor_ref.num, Object::Dict(descriptor));

        let mut encoding = Dict::new();
        encoding.insert(Name::TYPE, Object::Name(self.names.intern(b"Encoding")));
        encoding.insert(
            self.names.intern(b"Differences"),
            Object::Array(differences),
        );
        let mut resources = Dict::new();
        if !forms.is_empty() {
            resources.insert(self.names.intern(b"XObject"), Object::Dict(forms));
        }

        let mut dict = Dict::new();
        dict.insert(Name::TYPE, Object::Name(self.names.intern(b"Font")));
        dict.insert(
            self.names.intern(b"Subtype"),
            Object::Name(self.names.intern(b"Type3")),
        );
        // Table 110: the box of every mark the glyphs make, accurate since it
        // is not all zeros — or all zeros where no glyph makes one.
        dict.insert(
            self.names.intern(b"FontBBox"),
            Object::Array(
                font_box
                    .unwrap_or([0.0; 4])
                    .iter()
                    .map(|v| Object::Real(*v))
                    .collect(),
            ),
        );
        dict.insert(
            self.names.intern(b"FontMatrix"),
            Object::Array(
                [0.001, 0.0, 0.0, 0.001, 0.0, 0.0]
                    .iter()
                    .map(|v| Object::Real(*v))
                    .collect(),
            ),
        );
        dict.insert(self.names.intern(b"CharProcs"), Object::Dict(char_procs));
        dict.insert(self.names.intern(b"Encoding"), Object::Dict(encoding));
        dict.insert(
            self.names.intern(b"FirstChar"),
            Object::Int(i64::from(first.unwrap_or(0))),
        );
        dict.insert(
            self.names.intern(b"LastChar"),
            Object::Int(i64::from(previous.unwrap_or(0))),
        );
        dict.insert(self.names.intern(b"Widths"), Object::Ref(widths_ref));
        dict.insert(
            self.names.intern(b"FontDescriptor"),
            Object::Ref(descriptor_ref),
        );
        dict.insert(Name::RESOURCES, Object::Dict(resources));
        // No `/ToUnicode` where no glyph stood for anything, for
        // `write_cid_font_objects`'s reason.
        if let Some(cmap) = to_unicode_cmap_in(&texts, 1) {
            let to_unicode_ref = self.allocate();
            self.objects.insert_stream(
                to_unicode_ref.num,
                StreamData {
                    dict: Dict::new(),
                    data: cmap,
                },
            );
            dict.insert(self.names.intern(b"ToUnicode"), Object::Ref(to_unicode_ref));
        }
        self.objects.insert(part.font_ref.num, Object::Dict(dict));
    }

    /// A colour glyph's form, written as `reference`: its content in font
    /// units under the `/Matrix` that takes them into the font's 1000-unit
    /// glyph space, clipped to its box, as an isolated, non-knockout
    /// transparency group (11.6.6) with no `/CS`, so it blends in the space of
    /// what it is painted into — or, under a profile that forbids
    /// transparency, as a plain form.
    fn write_colour_form(
        &mut self,
        procedure: &ColourProcedure,
        bbox: [f64; 4],
        matrix: Option<[f64; 6]>,
        reference: ObjRef,
    ) {
        let mut dict = Dict::new();
        dict.insert(Name::TYPE, Object::Name(self.names.intern(b"XObject")));
        dict.insert(
            self.names.intern(b"Subtype"),
            Object::Name(self.names.intern(b"Form")),
        );
        dict.insert(
            self.names.intern(b"BBox"),
            Object::Array(bbox.iter().map(|v| Object::Real(*v)).collect()),
        );
        if let Some(matrix) = matrix {
            dict.insert(
                self.names.intern(b"Matrix"),
                Object::Array(matrix.iter().map(|v| Object::Real(*v)).collect()),
            );
        }
        if !self.forbids_transparency() {
            let mut group = Dict::new();
            group.insert(
                self.names.intern(b"S"),
                Object::Name(self.names.intern(b"Transparency")),
            );
            group.insert(self.names.intern(b"I"), Object::Bool(true));
            dict.insert(self.names.intern(b"Group"), Object::Dict(group));
        }
        dict.insert(Name::RESOURCES, Object::Dict(procedure.resources.clone()));
        self.objects.insert_stream(
            reference.num,
            StreamData {
                dict,
                data: procedure.content.clone(),
            },
        );
    }

    /// Registers an image under a resource name.
    ///
    /// Returns false when the data does not describe an image of the size it
    /// claims, rather than writing a stream a reader would choke on.
    ///
    /// A picture file as it is, and one image that every later page can draw:
    ///
    /// ```
    /// # use tinker_pdf_cos::{DocumentBuilder, PictureFile};
    /// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/picture.png");
    /// # let bytes = std::fs::read(path)?;
    /// let picture = PictureFile::read(&bytes)?.picture(0)?;
    /// let mut builder = DocumentBuilder::new();
    /// assert!(builder.add_image(b"Photo", &picture.image()));
    /// for _ in 0..2 {
    ///     builder.add_page(200.0, 100.0, |page| page.image(b"Photo", 20.0, 20.0, 80.0, 60.0));
    /// }
    /// # let file = builder.finish();
    /// # assert_eq!(file.windows(15).filter(|part| part == b"/Subtype /Image").count(), 1);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn add_image(&mut self, resource: &[u8], image: &ImageData<'_>) -> bool {
        self.add_image_with_files(resource, image, &[])
    }

    /// [`DocumentBuilder::add_image`], with `files` associated with the image:
    /// its `/AF` (ISO 32000-2 14.13; the Arlington model lists the image
    /// XObject among `/AF`'s holders), each written once, in order — the
    /// numbers a chart was drawn from, say. No files is `add_image` exactly.
    ///
    /// Refuses what `add_image` refuses, and files where
    /// [`DocumentBuilder::add_form_with_files`] does, registering nothing.
    ///
    /// A photograph with the text that says where it was taken:
    ///
    /// ```
    /// # use tinker_pdf_cos::{DocumentBuilder, FileRelationship, ImageData, NewAssociatedFile};
    /// let kind = FileRelationship::Supplement;
    /// let note = NewAssociatedFile::new("note.txt", "text/plain", kind, b"North quay".to_vec());
    /// let photo = ImageData::Gray8 { width: 2, height: 1, data: &[40, 200] };
    /// let mut builder = DocumentBuilder::with_version(2, 0);
    /// assert!(builder.add_image_with_files(b"Photo", &photo, &[note]));
    /// builder.add_page(200.0, 100.0, |page| page.image(b"Photo", 20.0, 20.0, 120.0, 60.0));
    /// # let file = builder.finish();
    /// # assert!(file.windows(27).any(|part| part == b"/AFRelationship /Supplement"));
    /// ```
    pub fn add_image_with_files(
        &mut self,
        resource: &[u8],
        image: &ImageData<'_>,
        files: &[NewAssociatedFile],
    ) -> bool {
        if !self.admits_files(files) {
            return false;
        }
        let Some(image) = self.embed_image(image, files) else {
            return false;
        };
        self.resources.turned.remove(resource);
        self.resources.images.push((resource.to_vec(), image));
        true
    }

    /// Says where the first row and column go of the image last registered as
    /// `resource`, whose samples are stored otherwise than they are shown: what a
    /// photograph's Exif or a TIFF's tags say of it
    /// ([`tinker_pdf_filters::picture_shown`]).
    ///
    /// The image in the file is not changed, an image XObject having no entry that
    /// says it. [`PageBuilder::image`] draws it upright, in a rectangle that is of
    /// the picture as it is shown, and [`DocumentBuilder::image_matrix`] is how
    /// content written by hand does.
    ///
    /// Returns false, and does nothing, for a name that stands for no image.
    ///
    /// A photograph taken with the camera on its side, in a frame that is higher than it is wide,
    /// as it is placed and as a caller's own operators place it:
    ///
    /// ```
    /// # use tinker_pdf_cos::{DocumentBuilder, ImageData};
    /// use tinker_pdf_filters::ImageOrientation;
    ///
    /// let mut builder = DocumentBuilder::new();
    /// builder.add_image(b"Photo", &ImageData::Gray8 { width: 2, height: 1, data: &[40, 200] });
    /// let upright = builder.image_matrix(b"Photo", 20.0, 10.0, 40.0, 80.0);
    /// assert_eq!(upright, [40.0, 0.0, 0.0, 80.0, 20.0, 10.0]);
    ///
    /// assert!(builder.orient_image(b"Photo", ImageOrientation::RightTop));
    /// assert!(!builder.orient_image(b"Other", ImageOrientation::RightTop), "there is none");
    /// let turned = builder.image_matrix(b"Photo", 20.0, 10.0, 40.0, 80.0);
    /// assert_eq!(turned, [0.0, -80.0, 40.0, 0.0, 20.0, 90.0]);
    /// builder.add_page(80.0, 100.0, |page| page.image(b"Photo", 20.0, 10.0, 40.0, 80.0));
    /// ```
    pub fn orient_image(&mut self, resource: &[u8], orientation: ImageOrientation) -> bool {
        let named =
            |list: &[(Vec<u8>, ObjRef)]| list.iter().rev().any(|(name, _)| name == resource);
        // A form of the name is what the name draws ([`ResourceSet::dict`]).
        if !named(&self.resources.images) || named(&self.resources.forms) {
            return false;
        }
        let turned = &mut self.resources.turned;
        if orientation == ImageOrientation::TopLeft {
            turned.remove(resource);
        } else {
            turned.insert(resource.to_vec(), orientation);
        }
        true
    }

    /// The transform with which `resource` is drawn in the rectangle `w` wide and
    /// `h` high whose lower-left corner is `(x, y)`, as the operands of `cm`: what
    /// [`PageBuilder::image`] writes, for content a caller writes itself, such as a
    /// form's or a tiling pattern's cell.
    #[must_use]
    pub fn image_matrix(&self, resource: &[u8], x: f64, y: f64, w: f64, h: f64) -> [f64; 6] {
        self.resources.placing(resource, [x, y, w, h])
    }

    /// [`DocumentBuilder::add_image_with_files`]'s image, which no name stands
    /// for yet.
    fn embed_image(
        &mut self,
        image: &ImageData<'_>,
        files: &[NewAssociatedFile],
    ) -> Option<ObjRef> {
        // Written before it has a number, which one that is refused would
        // leave with no object under it.
        match self.image_object(image) {
            Ok(written) => written.map(|mut written| {
                if !files.is_empty() {
                    let files = self.write_associated_files(files);
                    written.image.dict.insert(self.names.intern(b"AF"), files);
                }
                self.hold_image(written)
            }),
            Err(refusal) => {
                self.refuse(refusal);
                None
            }
        }
    }

    /// What `image` is in the file, or `None` where what it holds is not an image
    /// of the size it claims.
    ///
    /// # Errors
    ///
    /// What of the document's profile has it refused.
    fn image_object(
        &self,
        image: &ImageData<'_>,
    ) -> Result<Option<image::ImageXObject>, ArchivalRefusal> {
        let registered = |space: ImageColorSpace<'_>| self.registered_space(space);
        let write = |image: &ImageData<'_>| image::image_xobject(&self.names, image, &registered);
        match &self.profile {
            Some(profile) => archival_image::admitted(profile, image, write),
            None => Ok(write(image)),
        }
    }

    /// Gives an image, and what it refers to, a number each.
    fn hold_image(&mut self, written: image::ImageXObject) -> ObjRef {
        let r = self.allocate();
        let StreamData { mut dict, data } = written.image;
        if let Some(mask) = written.mask {
            let reference = self.allocate();
            self.objects.insert_stream(reference.num, mask);
            dict.insert(self.names.intern(b"SMask"), Object::Ref(reference));
        }
        if let Some(segments) = written.globals {
            let globals = self.shared_segments(segments);
            image::name_globals(&self.names, &mut dict, globals);
        }
        self.objects.insert_stream(r.num, StreamData { dict, data });
        r
    }

    /// The object that holds `segments`, of which one document has one however
    /// many of its images name it.
    fn shared_segments(&mut self, segments: Vec<u8>) -> ObjRef {
        let digest = sha256(&segments);
        if let Some(held) = self.jbig2_globals.get(&digest) {
            return *held;
        }
        let reference = self.allocate();
        let stream = StreamData {
            dict: Dict::new(),
            data: segments,
        };
        self.objects.insert_stream(reference.num, stream);
        self.jbig2_globals.insert(digest, reference);
        reference
    }

    /// The object of the colour space an image names by its resource name, when
    /// one with that many components was registered under it.
    fn registered_space(&self, space: ImageColorSpace<'_>) -> Option<ObjRef> {
        let (resource, components, held) = match space {
            ImageColorSpace::Icc {
                resource,
                components,
            } => {
                let held = usize::from(*self.resources.icc_channels.get(resource)?);
                (resource, components, held)
            }
            ImageColorSpace::Tint {
                resource,
                components,
            } => (resource, components, *self.resources.tints.get(resource)?),
            ImageColorSpace::Cie {
                resource,
                components,
            } => {
                let held = self.resources.cie.get(resource)?.components();
                (resource, components, held)
            }
            _ => return None,
        };
        if held != usize::from(components) {
            return None;
        }
        self.color_space_ref(resource)
    }

    /// Stops later pages from inheriting the images registered so far.
    ///
    /// [`DocumentBuilder::add_image`] registers an image on the **document**,
    /// and every page added after it names that image in
    /// `/Resources /XObject` — which is what a caller drawing one logo on
    /// every page wants, and is quadratic for a caller drawing one image on
    /// one page. Gap 29 is the second: a CBZ synthesises one page per archive
    /// entry and no page draws another page's image, so a 200-page archive
    /// would otherwise carry 20 100 resource entries for the 200 it uses, and
    /// a 4 096-page one would carry 8 390 656.
    ///
    /// Nothing already written is touched. The image objects are in the file
    /// and the pages that named them still do; this clears only the list a
    /// *future* [`DocumentBuilder::add_page`] copies. An image cleared before
    /// any page named it is an unreferenced stream, which is the caller's
    /// mistake to avoid rather than this method's to prevent.
    ///
    /// A picture for each page, which has its own and no other's among its resources:
    ///
    /// ```
    /// # use tinker_pdf_cos::{pages, CosDocument, Dict, DocumentBuilder, ImageData, Name};
    /// let mut builder = DocumentBuilder::new();
    /// for shade in [40, 120, 200] {
    ///     builder.clear_image_resources();
    ///     builder.add_image(b"Page", &ImageData::Gray8 { width: 1, height: 1, data: &[shade] });
    ///     builder.add_page(200.0, 100.0, |page| page.image(b"Page", 0.0, 0.0, 200.0, 100.0));
    /// }
    /// let doc = CosDocument::open(builder.finish())?;
    /// for page in pages::collect(&doc) {
    ///     let resources = page.resources.as_deref().ok_or("no resources")?;
    ///     assert_eq!(resources.get_dict(Name::XOBJECT).map(Dict::len), Some(1));
    /// }
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn clear_image_resources(&mut self) {
        self.resources.images.clear();
        self.resources.turned.clear();
    }

    /// Adds a page, drawing it with the given closure.
    ///
    /// A closure rather than a returned reference so the API stays infallible:
    /// there is no borrow to fumble and no case where "the page just pushed"
    /// has to be recovered from an `Option`.
    ///
    /// Exactly [`DocumentBuilder::begin_page`] -> draw ->
    /// [`DocumentBuilder::push_page`], which is what makes the two forms
    /// interchangeable rather than merely similar: there is one page
    /// constructor and one push, and this is a caller of both. The pair exists
    /// because a closure does not cross a foreign-function boundary (ruling
    /// 11, `docs/design/bindings-write.md`); this stays the Rust API because
    /// it is the one that cannot be misordered.
    pub fn add_page(&mut self, width: f64, height: f64, draw: impl FnOnce(&mut PageBuilder)) {
        let mut page = self.begin_page(width, height);
        draw(&mut page);
        self.push_page(page);
    }

    /// Starts a page, owned by the caller until [`DocumentBuilder::push_page`]
    /// takes it.
    ///
    /// **The resource snapshot happens here**, at the same instant
    /// [`DocumentBuilder::add_page`] takes it -- because that method is a
    /// caller of this one. So a font, image, pattern or form registered on the
    /// builder *after* this call is invisible to this page, exactly as it is
    /// invisible to a closure form's page. That is timing inherited rather
    /// than reimplemented, and
    /// `beginning_a_page_snapshots_resources_when_add_page_does` in this
    /// module's tests is what holds the two together if either moves.
    ///
    /// A page is born from a builder or not at all: [`PageBuilder`] has no
    /// public constructor, so there is no way to draw on a page whose
    /// resource names mean nothing.
    ///
    /// Nothing about the builder changes here. A page begun and never pushed
    /// is simply dropped, and the document is what it would have been --
    /// there is no half-added page and no counter to unwind, which is the
    /// property that lets this cross an ABI where the caller may abandon a
    /// handle.
    ///
    /// Two pages that are drawn by turns, and one that comes to nothing:
    ///
    /// ```
    /// # use tinker_pdf_cos::{pages, CosDocument, DocumentBuilder};
    /// let mut builder = DocumentBuilder::new();
    /// let [mut plan, mut legend, draft] = [(); 3].map(|()| builder.begin_page(200.0, 100.0));
    /// for room in 0..4 {
    ///     let x = 20.0 + 40.0 * f64::from(room);
    ///     plan.fill_rect(x, 20.0, 30.0, 60.0, 0.2 * f64::from(room));
    ///     legend.fill_rect(20.0, x / 2.0, 10.0, 10.0, 0.2 * f64::from(room));
    /// }
    /// builder.push_page(legend);
    /// builder.push_page(plan);
    /// drop(draft);
    /// assert_eq!(pages::count(&CosDocument::open(builder.finish())?), 2);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn begin_page(&self, width: f64, height: f64) -> PageBuilder {
        let mut page = PageBuilder {
            width,
            height,
            content: Vec::new(),
            resources: self.resources.clone(),
            composite: self.composite.clone(),
            used: BTreeMap::new(),
            drawn: BTreeMap::new(),
            raw_spans: Vec::new(),
            media_box: None,
            rotation: 0,
            user_unit: 1.0,
            crop_box: None,
            bleed_box: None,
            trim_box: None,
            links: Vec::new(),
            next_mcid: 0,
            tag_roots: Vec::new(),
            tag_stack: Vec::new(),
            opened: None,
            opened_end: 0,
            refused_opens: 0,
            floor: (0, 0),
            archival_space: self.profile.as_ref().map(|p| p.destination_space),
            refusals: Vec::new(),
            optional_depth: 0,
            scopes: Vec::new(),
            scope_floor: 0,
            builder: self.serial,
            numbers: self.numbers,
            page_intents: self.declared_version() >= (2, 0) && self.profile.is_none(),
            output_intents: Vec::new(),
            associated_allowed: self.associated_files_allowed(),
            associated: Vec::new(),
            marked_files: Vec::new(),
            next_marked_file: 0,
            stated: Vec::new(),
            version: self.declared_version(),
        };
        page.reopen(&self.carried, self.carried_refused);
        page
    }

    /// Adds a page the caller has finished drawing.
    ///
    /// Consumes it, so a page reaches a document once. Pages arrive in the
    /// order they are pushed, which is the order they are numbered -- the
    /// same order [`DocumentBuilder::add_page`] gives them, because that
    /// method pushes here.
    ///
    /// A page begun against one builder and pushed to another is not checked
    /// and is a caller error: its resource names were resolved against the
    /// builder it came from, so names the receiving builder does not have will
    /// reach the file unresolved. Nothing panics (ruling 1); the page is
    /// written with the names it was drawn with.
    pub fn push_page(&mut self, mut page: PageBuilder) {
        self.refusals.append(&mut page.refusals);
        // Structure elements still open are closed on this page and carried
        // to the next one begun; see `PageBuilder::open_tag`.
        let (carried, refused) = page.carry_over(&mut self.next_carry);
        self.carried = carried;
        self.carried_refused = refused;
        // What `raw` drew, which no call recorded: the content is whole now.
        if !page.raw_spans.is_empty() {
            let read = shown::Read::Page(&page.raw_spans);
            let found = self.shown_in(&page.content, read, |name| page.resources.font(name));
            self.note_shown(found);
        }
        self.stream_pages(vec![page]);
    }

    /// What `content` shows, which a caller wrote, `named` answering which font
    /// each resource name stands for there.
    fn shown_in(
        &self,
        content: &[u8],
        read: shown::Read<'_>,
        named: impl Fn(&[u8]) -> Option<FontNumber>,
    ) -> shown::Shown {
        shown::shown(content, read, |name| {
            let font = named(name)?;
            let strings = if self.cjk_fonts.iter().any(|held| held.is(font)) {
                shown::Strings::Utf16
            } else if self.cid_fonts.iter().any(|held| held.font_ref.num == font) {
                shown::Strings::Pairs
            } else {
                shown::Strings::Bytes
            };
            Some((font, strings))
        })
    }

    /// Joins what [`shown::shown`] read in content a caller wrote to the
    /// document's record of it.
    fn note_shown(&mut self, found: shown::Shown) {
        for (font, codes) in found.codes {
            self.shown.entry(font).or_default().extend(codes);
        }
        if let Some(characters) = found.inherited {
            self.shown_inherited
                .get_or_insert_default()
                .extend(characters);
        }
    }

    /// What `content`, a form's or tiling pattern's that a caller wrote
    /// whole, shows, read in the fonts registered so far — the ones its
    /// `/Resources` can name.
    fn note_shown_whole(&mut self, content: &[u8]) {
        let found = self.shown_in(content, shown::Read::Whole, |name| {
            self.resources.font(name)
        });
        self.note_shown(found);
    }

    /// Sets an `/Info` field.
    ///
    /// The value is a text string (14.3.3 Table 349), written by
    /// [`crate::text_string::encode_text_string`] for the version this
    /// document declares, so it reads back through
    /// [`crate::outline::metadata`] as the text it was given. It used to be
    /// written as its UTF-8 bytes with no byte-order mark, which every reader
    /// decodes as PDFDocEncoding: "Ä" came back as "Ã—".
    ///
    /// **Under a part 4 [`ArchivalProfile`]** ISO 19005-4 6.1.3 admits a
    /// document information dictionary only where a `/PieceInfo` justifies it,
    /// and admits no entry in it but `/ModDate`; anything else is refused
    /// here. Parts 1 to 3 keep the dictionary and get the matching XMP
    /// properties written for them at `finish`, from the same table, so the
    /// two cannot disagree.
    ///
    /// Returns whether the entry was set.
    pub fn set_info(&mut self, key: &[u8], value: &str) -> bool {
        if self
            .profile
            .as_ref()
            .is_some_and(|profile| profile.part == ArchivalPart::Four)
            && key != b"ModDate"
        {
            self.refuse(ArchivalRefusal::InfoEntry { key: key.to_vec() });
            return false;
        }
        // A date entry the packet could not restate is refused rather than
        // written: 6.7.3 requires the two to agree, and an `/Info` date this
        // crate's own parser cannot read would be an entry with no property
        // to agree with. Refusing it here is the difference between the
        // builder saying no and the validator saying no later.
        if self.profile.is_some()
            && matches!(key, b"CreationDate" | b"ModDate")
            && iso8601(value).is_none()
        {
            self.refuse(ArchivalRefusal::InfoEntry { key: key.to_vec() });
            return false;
        }
        let name = self.names.intern(key);
        let value = encode_text_string(value, self.declared_version());
        self.info.insert(name, Object::String(value));
        true
    }

    /// Whether the document information says something as `key`
    /// ([`DocumentBuilder::set_info`]).
    #[doc(hidden)]
    #[must_use]
    pub fn has_info(&self, key: &[u8]) -> bool {
        self.info.get(self.names.intern(key)).is_some()
    }

    /// Sets the document outline (12.3.3).
    ///
    /// Returns false, **leaving whatever outline was already set standing**,
    /// for a tree this repository's own reader could not read back: one nested
    /// deeper than [`crate::limits::MAX_NEST_DEPTH`], one with a level of more
    /// than [`crate::limits::MAX_TREE_ENTRIES`] siblings, or one carrying a
    /// target or a style that cannot be written. See [`outline_is_writable`]
    /// for why those are the two limits and why neither is new.
    ///
    /// An empty vector is accepted and clears the outline: a document with no
    /// outline is written with no `/Outlines` at all, which is not the same
    /// file as one with an empty outline dictionary.
    pub fn set_outline(&mut self, entries: Vec<OutlineEntry>) -> bool {
        if !outline_is_writable(&entries) {
            return false;
        }
        self.outline = entries;
        true
    }

    /// Registers a named destination (12.3.2.3): `name` resolves to the page
    /// at zero-based `index`, positioned as `view` says.
    ///
    /// Written at `finish` as the catalog's `/Names /Dests` name tree (7.9.6)
    /// through the same tree writer the editor uses, and read back by
    /// [`crate::dest::Resolver::resolve_named`] — while a link or outline entry
    /// naming it with [`Target::Named`] keeps the *name* and never the array it
    /// stands for (ruling 6).
    ///
    /// The page index is judged at `finish`, as [`Target::Page`]'s is: a
    /// destination registered for a page that never arrives is not written,
    /// and whatever names it is dangling — see
    /// [`DocumentBuilder::dangling_destinations`].
    ///
    /// Returns false, registering nothing, for an empty name, a name already
    /// registered (7.9.6 maps each key to one value, and which of two the
    /// caller meant is not this builder's to guess), a view that cannot be
    /// written ([`DestKind::is_writable`]), or a tree already holding
    /// [`crate::limits::MAX_TREE_ENTRIES`] names — past which this repository's
    /// own reader stops walking one.
    pub fn add_named_destination(&mut self, name: &[u8], index: u32, view: DestKind) -> bool {
        if name.is_empty() || !view.is_writable() || self.destinations.contains_key(name) {
            return false;
        }
        if self.destinations.len() >= crate::limits::MAX_TREE_ENTRIES {
            return false;
        }
        self.destinations.insert(name.to_vec(), (index, view));
        self.note_destination(name);
        true
    }

    /// Adds a layer: an optional content group (8.11.2.1) named `name`, shown
    /// by the document's default configuration when `visible` is true and
    /// hidden when it is false.
    ///
    /// The group is written now as `<< /Type /OCG /Name (name) >>`; `finish`
    /// writes the catalog's `/OCProperties` (8.11.4.2) — `/OCGs` listing every
    /// group, and a default configuration `/D` whose `/Order` lists them in the
    /// order they were added, which is the order a layer panel shows, and
    /// whose `/OFF` names the hidden ones. [`Self::set_layer_order`] gives
    /// them another order, [`Self::set_radio_layers`] and
    /// [`Self::lock_layer`] say what a reader's user may turn, and
    /// [`Self::add_layer_configuration`] adds other ways to show them. `/D`
    /// carries a `/Name` too: ISO 19005-2 6.9 requires one of every
    /// configuration, and a reader that shows configurations by name has one
    /// to show.
    ///
    /// Pages begun after this call can draw into the layer with
    /// [`PageBuilder::optional`]; the group lands in their `/Properties` the
    /// way a font lands in `/Font`. `name` is a text string, encoded for the
    /// version this document declares.
    ///
    /// Returns `None`, adding nothing, **under a part 1 [`ArchivalProfile`]**:
    /// ISO 19005-1 6.1.13 forbids `/OCProperties` outright, and
    /// [`Self::refusals`] records [`ArchivalRefusal::OptionalContent`]. Parts
    /// 2 to 4 admit optional content, and a document built under one keeps
    /// its layers.
    pub fn add_layer(&mut self, name: &str, visible: bool) -> Option<LayerId> {
        if self
            .profile
            .as_ref()
            .is_some_and(|profile| profile.part == ArchivalPart::One)
        {
            self.refuse(ArchivalRefusal::OptionalContent);
            return None;
        }
        let id = LayerId {
            builder: self.serial,
            index: u32::try_from(self.layers.len()).ok()?,
            is_membership: false,
        };
        let reference = self.allocate();
        let mut group = Dict::new();
        group.insert(Name::TYPE, Object::Name(self.names.intern(b"OCG")));
        group.insert(
            self.names.intern(b"Name"),
            Object::String(encode_text_string(name, self.declared_version())),
        );
        self.objects.insert(reference.num, Object::Dict(group));
        self.layers.push((reference, visible));
        self.resources.properties.push((id.resource(), reference));
        Some(id)
    }

    /// Every name a link or outline entry uses that `finish` would refuse as
    /// dangling if it were called now: a name never registered with
    /// [`DocumentBuilder::add_named_destination`], or one registered for a
    /// page index past the pages pushed so far.
    ///
    /// Sorted, and each name once. Empty is the answer a finished document
    /// wants; a caller that is still adding pages may see a name here that a
    /// later page resolves, which is why this reports rather than refuses.
    ///
    /// A contents page that says more than there is, asked before it is written:
    ///
    /// ```
    /// # use tinker_pdf_cos::{DestKind, DocumentBuilder, Target};
    /// let mut builder = DocumentBuilder::new();
    /// builder.add_page(200.0, 100.0, |page| {
    ///     for (line, name) in ["tides", "lights"].iter().enumerate() {
    ///         let y = 60.0 - 20.0 * line as f64;
    ///         page.link(20.0, y, 180.0, y + 15.0, &Target::Named(name.as_bytes().to_vec()));
    ///     }
    /// });
    /// assert!(builder.add_named_destination(b"tides", 1, DestKind::Fit));
    /// assert!(!builder.add_named_destination(b"tides", 0, DestKind::Fit), "it is taken");
    /// builder.add_page(200.0, 100.0, |_| {});
    /// assert_eq!(builder.dangling_destinations(), [b"lights".to_vec()]);
    /// ```
    #[must_use]
    pub fn dangling_destinations(&self) -> Vec<Vec<u8>> {
        let pages = self.pages_there();
        let mut used: Vec<&[u8]> = self.linked_names().collect();
        let mut stack: Vec<&[OutlineEntry]> = vec![&self.outline];
        while let Some(level) = stack.pop() {
            for entry in level {
                used.extend(entry.target.as_ref().and_then(Target::name));
                stack.push(&entry.children);
            }
        }
        let dangling: BTreeSet<Vec<u8>> = crate::sort::set(
            used.into_iter()
                .filter(|name| !self.resolves(name, pages))
                .map(<[u8]>::to_vec),
        );
        dangling.into_iter().collect()
    }

    /// The entries of Table 323 a [`Tag`] states, each only when stated —
    /// all but `/ID`, which is the walk's to decide.
    ///
    /// The five 14.9 entries are text strings (7.9.2.2), encoded for the
    /// version the document declares — so UTF-8 in a 2.0 document and
    /// PDFDocEncoding or UTF-16BE below it, as `/Info` is.
    fn write_element_props(&self, element: &mut Dict, props: &ElementProps, namespaces: &[ObjRef]) {
        let version = self.declared_version();
        let ElementProps {
            title,
            lang,
            alt,
            actual_text,
            expansion,
            id: _,
            table,
            list,
            print_field,
            writing_mode,
            namespace,
            namespace_attributes,
            files: _,
            unlinked: _,
        } = props;
        // ISO 32000-2 Table 355: an indirect reference to the namespace's
        // dictionary — which is why a handle this builder did not make, and so
        // has no dictionary here, is not written.
        let owner = namespace
            .and_then(|namespace| self.own_namespace(namespace))
            .and_then(|at| namespaces.get(at));
        if let Some(reference) = owner {
            element.insert(self.names.intern(b"NS"), Object::Ref(*reference));
        }
        // 14.7.6.1: one attribute object in `/A`, or an array of them where
        // the element states several owners' attributes.
        let mut attributes = Vec::new();
        if let Some(table) = table.as_ref().filter(|table| !table.is_empty()) {
            attributes.push(Object::Dict(self.table_attributes(table, version)));
        }
        attributes.extend(list.iter().flat_map(|list| self.list_attributes(list)));
        if let Some(field) = print_field {
            attributes.push(Object::Dict(self.print_field_attributes(field, version)));
        }
        if let Some(mode) = writing_mode {
            attributes.push(Object::Dict(self.layout_attributes(*mode)));
        }
        if let Some(owner) = owner.filter(|_| !namespace_attributes.is_empty()) {
            attributes.push(Object::Dict(self.owned_attributes(
                *owner,
                namespace_attributes,
                version,
            )));
        }
        match <[Object; 1]>::try_from(attributes) {
            Ok([one]) => {
                element.insert(self.names.intern(b"A"), one);
            }
            Err(both) if !both.is_empty() => {
                element.insert(self.names.intern(b"A"), Object::Array(both));
            }
            Err(_) => {}
        }
        for (key, value) in [
            (&b"T"[..], title),
            (b"Lang", lang),
            (b"Alt", alt),
            (b"ActualText", actual_text),
            (b"E", expansion),
        ] {
            if let Some(text) = value {
                element.insert(
                    self.names.intern(key),
                    Object::String(encode_text_string(text, version)),
                );
            }
        }
    }

    /// The attribute objects of a list or an item of one ([`Tag::list`]): one
    /// whose owner is `/List` (14.8.5.5) and one whose owner is `/HTML-4.01`
    /// (14.8.5.2), each only where it states something, written directly in
    /// `/A` as [`DocumentBuilder::table_attributes`]'s is.
    fn list_attributes(&self, list: &ListAttributes) -> Vec<Object> {
        let ListAttributes {
            numbering,
            start,
            value,
        } = list;
        let owned = |owner: &[u8], entries: Vec<(&[u8], Object)>| {
            let mut out = Dict::new();
            out.insert(
                self.names.intern(b"O"),
                Object::Name(self.names.intern(owner)),
            );
            for (key, value) in entries {
                out.insert(self.names.intern(key), value);
            }
            Object::Dict(out)
        };
        let mut out = Vec::new();
        if let Some(numbering) = numbering {
            let name = Object::Name(self.names.intern(numbering.name()));
            out.push(owned(b"List", vec![(b"ListNumbering", name)]));
        }
        let numbers: Vec<(&[u8], Object)> = [(&b"start"[..], start), (b"value", value)]
            .into_iter()
            .filter_map(|(key, number)| Some((key, Object::Int(i64::from((*number)?)))))
            .collect();
        if !numbers.is_empty() {
            out.push(owned(b"HTML-4.01", numbers));
        }
        out
    }

    /// The attribute object of a field that is drawn and is none ([`Tag::print_field`]).
    fn print_field_attributes(&self, field: &PrintField, version: (u8, u8)) -> Dict {
        let is_new = version >= (2, 0);
        let role: &[u8] = match field.role {
            PrintRole::Radio => b"rb",
            PrintRole::Check => b"cb",
            PrintRole::Button => b"pb",
            PrintRole::List if is_new => b"lb",
            PrintRole::Text | PrintRole::List => b"tv",
        };
        let name = |name: &[u8]| Object::Name(self.names.intern(name));
        let mut out = Dict::new();
        out.insert(self.names.intern(b"O"), name(b"PrintField"));
        out.insert(self.names.intern(b"Role"), name(role));
        if let Some(is_on) = field.is_on {
            let key: &[u8] = if is_new { b"Checked" } else { b"checked" };
            let state: &[u8] = if is_on { b"on" } else { b"off" };
            out.insert(self.names.intern(key), name(state));
        }
        if let Some(called) = &field.called {
            let called = Object::String(encode_text_string(called, version));
            out.insert(self.names.intern(b"Desc"), called);
        }
        out
    }

    /// One attribute object whose owner is `/Layout`, stating the element's
    /// `/WritingMode` (ISO 32000-2 §14.8.5.4.2), written directly in `/A` as
    /// [`DocumentBuilder::table_attributes`]'s is.
    fn layout_attributes(&self, mode: LayoutWritingMode) -> Dict {
        let mut owner = Dict::new();
        owner.insert(
            self.names.intern(b"O"),
            Object::Name(self.names.intern(b"Layout")),
        );
        owner.insert(
            self.names.intern(b"WritingMode"),
            Object::Name(self.names.intern(mode.name())),
        );
        owner
    }

    /// One attribute object whose owner is a namespace: `/O /NSO`, and `/NS`
    /// the indirect reference that says which (ISO 32000-2 14.7.6, as the
    /// approved errata state it), then each attribute by its own name.
    fn owned_attributes(
        &self,
        namespace: ObjRef,
        attributes: &[(String, String)],
        version: (u8, u8),
    ) -> Dict {
        let mut owner = Dict::new();
        owner.insert(
            self.names.intern(b"O"),
            Object::Name(self.names.intern(b"NSO")),
        );
        owner.insert(self.names.intern(b"NS"), Object::Ref(namespace));
        for (name, value) in attributes {
            owner.insert(
                self.names.intern(name.as_bytes()),
                Object::String(encode_text_string(value, version)),
            );
        }
        owner
    }

    /// One attribute object whose owner is `/Table` (14.7.6.1, 14.8.5.7).
    ///
    /// Written directly in the element's `/A` rather than as an object of its
    /// own: an attribute object belongs to the one element that names it, and
    /// nothing else refers to it.
    fn table_attributes(&self, table: &TableAttributes, version: (u8, u8)) -> Dict {
        let mut owner = Dict::new();
        owner.insert(
            self.names.intern(b"O"),
            Object::Name(self.names.intern(b"Table")),
        );
        if !table.headers.is_empty() {
            owner.insert(
                self.names.intern(b"Headers"),
                Object::Array(
                    table
                        .headers
                        .iter()
                        .map(|id| Object::String(PdfString::literal(id.clone())))
                        .collect(),
                ),
            );
        }
        if let Some(scope) = table.scope {
            owner.insert(
                self.names.intern(b"Scope"),
                Object::Name(self.names.intern(scope.name())),
            );
        }
        if let Some(summary) = &table.summary {
            owner.insert(
                self.names.intern(b"Summary"),
                Object::String(encode_text_string(summary, version)),
            );
        }
        for (key, span) in [
            (&b"RowSpan"[..], table.row_span),
            (b"ColSpan", table.col_span),
        ] {
            if let Some(span) = span.filter(|span| *span > 0) {
                owner.insert(self.names.intern(key), Object::Int(i64::from(span)));
            }
        }
        owner
    }

    /// The identifiers [`Tag::id`] gave more than one element, which are
    /// written on one of them only (14.7.2: `/IDTree` maps each identifier to
    /// one element).
    ///
    /// The two halves of one element — a keyed element drawn on two pages, or
    /// one carried over a page break — are one element and count once. Asked
    /// of the pages pushed so far, so it is the answer `finish` would act on
    /// if the document ended now.
    ///
    /// Three notes, two of which were given one number:
    ///
    /// ```
    /// # use tinker_pdf_cos::{DocumentBuilder, Tag};
    /// let mut builder = DocumentBuilder::new();
    /// builder.add_page(200.0, 100.0, |page| {
    ///     for (id, x) in [("note-1", 20.0), ("note-2", 80.0), ("note-1", 140.0)] {
    ///         page.tagged_with(&Tag::new(b"Note").id(id.as_bytes()), |page| {
    ///             page.fill_rect(x, 40.0, 40.0, 9.0, 0.5);
    ///         });
    ///     }
    /// });
    /// assert_eq!(builder.duplicate_element_ids(), [b"note-1".to_vec()]);
    /// ```
    #[must_use]
    pub fn duplicate_element_ids(&self) -> Vec<Vec<u8>> {
        self.doubled_ids()
    }

    /// Serializes the document.
    #[must_use]
    pub fn finish(self) -> Vec<u8> {
        self.finish_reporting().0
    }

    /// The same document, and every font whose whole program was embedded
    /// because a subset could not be built (ruling 10).
    ///
    /// The list is the writer's leniency ledger. An empty one says every
    /// embedded face was cut down to what the pages drew; an entry says which
    /// resource was not, how big it is, and why — which is what makes
    /// "it wrote" and "it wrote a small file" distinguishable without
    /// measuring the output and guessing.
    ///
    /// Of a builder whose document is written by parts
    /// ([`DocumentBuilder::stream_by_parts`]) the bytes are those that were not
    /// taken; and of one that a [`StreamedBuilder`] stood for and was replaced
    /// in they are empty: the document goes to its sink, and is ended there.
    #[must_use]
    pub fn finish_reporting(mut self) -> (Vec<u8>, Vec<EmbeddedWhole>) {
        if self.stream.is_some() {
            let rest = self.rest_of_stream();
            return (rest, std::mem::take(&mut self.embedded_whole));
        }
        let pages = std::mem::take(&mut self.pages);
        let mut to = Pages::whole();
        self.number_pages(pages.len(), &mut to);
        for page in &pages {
            to.fonts.take(page);
        }
        self.write_fonts(std::mem::take(&mut to.fonts));
        if pages.iter().any(|page| !page.tag_roots.is_empty()) {
            to.struct_root = Some(self.allocate());
        }
        self.write_pages(pages, &mut to);
        let trailer = self.write_document(to);

        // 6.1.2: each part is defined on a version of PDF and requires the
        // header to say which. An unprofiled document declares the version it
        // was built with, which is the writer's default unless
        // `with_version` said otherwise, so nothing that was byte-stable
        // before this moved.
        let options = WriteOptions {
            version: self.declared_version(),
            ..WriteOptions::default()
        };
        // Every number here is one the builder was given or worked out, and is
        // stated to six decimals.
        self.objects.round_reals();
        let bytes = rewrite(&self.objects, &trailer, &options, &self.names);
        (bytes, std::mem::take(&mut self.embedded_whole))
    }

    /// Writes every font, which nothing is drawn with after, cut down to what
    /// was: what `pages` have of it, and the runs and content of the document's
    /// own.
    fn write_fonts(&mut self, pages: PageFonts) {
        let PageFonts {
            mut used,
            drawn: by_pages,
        } = pages;
        // The runs written into streams this builder does not own go in first,
        // so that first-non-empty-wins is decided by the order the caller drew
        // them in and not by whether a run happened to reach a `PageBuilder`.
        let mut drawn = std::mem::take(&mut self.drawn);
        for (font, glyphs) in by_pages {
            let silent = self.silent.get(&font);
            let into = drawn.entry(font).or_default();
            for (id, text) in glyphs {
                let slot = into.entry(id).or_default();
                if slot.is_empty() && !silent.is_some_and(|silent| silent.contains(&id)) {
                    *slot = text;
                }
            }
        }
        // A colour glyph's procedure reaches the file once a run drew the
        // glyph, so what the procedures of the drawn glyphs show is read now,
        // before the fonts it shows text in are cut.
        let procedures: Vec<shown::Shown> = self
            .colour_fonts
            .iter()
            .flat_map(|face| face.codes.keys().filter_map(|id| face.glyphs.get(id)))
            .map(|procedure| {
                // In the fonts there were when the glyph was added, which its
                // `/Resources` name.
                let fonts = procedure.resources.get(self.names.intern(b"Font"));
                let fonts = fonts.and_then(Object::as_dict);
                self.shown_in(&procedure.content, shown::Read::Whole, |name| {
                    let font = fonts?.get_ref(self.names.intern(name))?;
                    Some(font.num)
                })
            })
            .collect();
        for found in procedures {
            self.note_shown(found);
        }
        self.join_shown(&mut used, &mut drawn);
        self.write_embedded_fonts(&used);
        self.write_cid_fonts(&drawn);
        self.write_simple_fonts();
        self.write_cjk_fonts();
        self.write_colour_fonts();
    }

    /// Writes `pages`, which come after those of `to` that are written, and
    /// notes there what is written after them for them to have a part in.
    fn write_pages(&mut self, mut pages: Vec<PageBuilder>, to: &mut Pages) {
        self.number_pages(pages.len(), to);
        let first = to.written;
        to.written += pages.len();
        // 14.7.4.4: a page with marked content has a key of the `/ParentTree`,
        // and so has a link annotation that is a content item of an element.
        // Those come after the pages', in page and link order. One whose named
        // destination dangles is not written (see `Target`), and has none. In a
        // document that goes to a sink a link has its key as it is written.
        let mut keys = Vec::with_capacity(pages.len());
        for (at, page) in (first..).zip(&mut pages) {
            self.hear_before(at, to);
            keys.push(self.take_structure(at, page, to));
        }
        self.hear_before(to.written, to);
        for (at, page) in (first..).zip(&pages).filter(|_| to.is_whole) {
            for (index, link) in page.links.iter().enumerate() {
                if to.structure.holds((at, index)) && self.leads(link, to) {
                    to.keys.of(Keyed::Link(at, index));
                }
            }
        }

        for ((at, mut page), key) in (first..).zip(pages).zip(keys) {
            let Some(reference) = to.page(at) else {
                continue;
            };
            let parent = to.tree.parent(|| self.allocate());
            let content_ref = self.allocate();
            self.objects.insert_stream(
                content_ref.num,
                StreamData {
                    dict: Dict::new(),
                    data: std::mem::take(&mut page.content),
                },
            );

            let mut resources = page.resources.dict(&self.names);
            // ISO 32000-2 14.13.5, Table 409a: each associated sequence's
            // property list, a direct `<< /MCAF [...] >>` beside the layers in
            // `/Properties`, as the errata's EXAMPLE writes it.
            if !page.marked_files.is_empty() {
                let key = self.names.intern(b"Properties");
                let mut table = match resources.get(key) {
                    Some(Object::Dict(table)) => table.clone(),
                    _ => Dict::new(),
                };
                for (name, files) in &page.marked_files {
                    let af = self.write_associated_files(files);
                    let mut list = Dict::new();
                    list.insert(self.names.intern(b"MCAF"), af);
                    table.insert(self.names.intern(name), Object::Dict(list));
                }
                resources.insert(key, Object::Dict(table));
            }

            let mut dict = Dict::new();
            dict.insert(Name::TYPE, Object::Name(self.names.intern(b"Page")));
            dict.insert(Name::PARENT, Object::Ref(parent));
            let media_box = match page.media_box {
                Some(corners) => corners.map(Object::Real).to_vec(),
                None => vec![
                    Object::Int(0),
                    Object::Int(0),
                    Object::Real(page.width),
                    Object::Real(page.height),
                ],
            };
            dict.insert(Name::MEDIA_BOX, Object::Array(media_box));
            // Written only when the caller stated one, and in 7.7.3.3's own
            // order after the media box, so a page's boxes read down the
            // dictionary the way the specification lists them.
            for (key, rect) in [
                (&b"CropBox"[..], page.crop_box),
                (&b"BleedBox"[..], page.bleed_box),
                (&b"TrimBox"[..], page.trim_box),
            ] {
                let Some(rect) = rect else {
                    continue;
                };
                let name = self.names.intern(key);
                dict.insert(
                    name,
                    Object::Array(rect.iter().map(|v| Object::Real(*v)).collect()),
                );
            }
            if page.rotation != 0 {
                let rotate = self.names.intern(b"Rotate");
                dict.insert(rotate, Object::Int(page.rotation));
            }
            if page.user_unit != 1.0 {
                let unit = self.names.intern(b"UserUnit");
                dict.insert(unit, Object::Real(page.user_unit));
            }
            dict.insert(Name::RESOURCES, Object::Dict(resources));
            dict.insert(Name::CONTENTS, Object::Ref(content_ref));

            // PDF 2.0: the page's own output intents, written only when it
            // has some. A profile is numbered the first time a page names it.
            if !page.output_intents.is_empty() {
                let version = self.declared_version();
                let mut listed = Vec::with_capacity(page.output_intents.len());
                for intent in &page.output_intents {
                    let mut entry = Dict::new();
                    entry.insert(Name::TYPE, Object::Name(self.names.intern(b"OutputIntent")));
                    entry.insert(
                        self.names.intern(b"S"),
                        Object::Name(self.names.intern(&intent.subtype)),
                    );
                    for (key, value) in [
                        (&b"OutputCondition"[..], &intent.output_condition),
                        (b"RegistryName", &intent.registry_name),
                        (b"Info", &intent.info),
                    ] {
                        if let Some(text) = value {
                            entry.insert(
                                self.names.intern(key),
                                Object::String(encode_text_string(text, version)),
                            );
                        }
                    }
                    entry.insert(
                        self.names.intern(b"OutputConditionIdentifier"),
                        Object::String(encode_text_string(
                            &intent.output_condition_identifier,
                            version,
                        )),
                    );
                    if let Some((bytes, space)) = &intent.destination_profile {
                        let components = space.components();
                        let profile = (sha256(bytes), components);
                        let reference = match to.profiles.get(&profile) {
                            Some(reference) => *reference,
                            None => {
                                let reference = self.allocate();
                                let mut stream = Dict::new();
                                // Table 366: the profile stream's `/N`, as an
                                // `ICCBased` stream carries it.
                                stream.insert(
                                    self.names.intern(b"N"),
                                    Object::Int(i64::from(components)),
                                );
                                self.objects.insert_stream(
                                    reference.num,
                                    StreamData {
                                        dict: stream,
                                        data: bytes.clone(),
                                    },
                                );
                                to.profiles.insert(profile, reference);
                                reference
                            }
                        };
                        entry.insert(
                            self.names.intern(b"DestOutputProfile"),
                            Object::Ref(reference),
                        );
                    }
                    self.state_inks(intent, to, &mut entry);
                    listed.push(Object::Dict(entry));
                }
                dict.insert(self.names.intern(b"OutputIntents"), Object::Array(listed));
            }
            // ISO 32000-2 14.13: the files associated with this page.
            if !page.associated.is_empty() {
                let af = self.write_associated_files(&page.associated);
                dict.insert(self.names.intern(b"AF"), af);
            }

            let links = std::mem::take(&mut page.links);
            if let Some(annots) = self.write_links(at, links, to) {
                dict.insert(self.names.intern(b"Annots"), annots);
            }

            // 14.7.4.4. Written only on a page that has marked content, for
            // the reason `/CropBox` is written only when there is one: a
            // `/StructParents` naming an empty `/Nums` entry is a statement
            // where its absence is not.
            // **The key only.** The elements themselves are written after
            // every page has one, because an element may hold content from more
            // than one page and cannot be written until it has all of it.
            if let Some(key) = key {
                dict.insert(self.names.intern(b"StructParents"), Object::Int(key));
            }

            self.objects.insert(reference.num, Object::Dict(dict));
            to.tree.add(reference);
            while let Some((node, parent)) = to.tree.full() {
                self.write_page_node(&node, Some(parent));
            }
        }
    }

    /// Writes what is left once every page is written, `pages` being what they
    /// left behind, and gives the trailer.
    fn write_document(&mut self, mut pages: Pages) -> Dict {
        // The named destinations whose page arrived. Anything naming one that
        // is not here is dangling and is written with no destination at all
        // (see `Target`), the rule an index past the last page already follows.
        let live: BTreeMap<Vec<u8>, (u32, DestKind)> = crate::sort::map(
            std::mem::take(&mut self.destinations)
                .into_iter()
                .filter(|(_, (index, _))| (*index as usize) < pages.numbers.len()),
        );

        // What is left of the page tree.
        while let Some((node, parent)) = pages.tree.last() {
            self.write_page_node(&node, Some(parent));
        }
        self.write_page_node(&pages.tree.root, None);

        // The catalog, and the outline if there is one.
        let mut catalog = Dict::new();
        catalog.insert(Name::TYPE, Object::Name(self.names.intern(b"Catalog")));
        catalog.insert(Name::PAGES, Object::Ref(pages.tree.root.at));

        // ---- the archival profile's own three objects ---------------------
        //
        // Written here and nowhere else, so a profiled document differs from
        // an unprofiled one by exactly these: an output intent naming an
        // embedded ICC profile (14.11.5), an XMP packet declaring the claim
        // (ISO 19005-1 6.7.11), and the natural language level A asks for
        // (6.8.4). Allocated in a fixed order, because two runs of the same
        // program have to produce the same object numbers.
        if let Some(profile) = self.profile.clone() {
            let profile_ref = self.allocate();
            let intent_ref = self.allocate();
            let metadata_ref = self.allocate();

            let mut profile_dict = Dict::new();
            // 14.11.5 Table 366: the destination profile stream says how many
            // components its colour space has, the same way an `ICCBased`
            // stream does.
            profile_dict.insert(
                self.names.intern(b"N"),
                Object::Int(i64::from(profile.destination_space.components())),
            );
            self.objects.insert_stream(
                profile_ref.num,
                StreamData {
                    dict: profile_dict,
                    data: profile.destination_profile.clone(),
                },
            );

            let mut intent = Dict::new();
            intent.insert(Name::TYPE, Object::Name(self.names.intern(b"OutputIntent")));
            intent.insert(
                self.names.intern(b"S"),
                Object::Name(self.names.intern(b"GTS_PDFA1")),
            );
            intent.insert(
                self.names.intern(b"OutputConditionIdentifier"),
                Object::String(PdfString::literal(
                    profile.output_condition.as_bytes().to_vec(),
                )),
            );
            intent.insert(
                self.names.intern(b"DestOutputProfile"),
                Object::Ref(profile_ref),
            );
            self.objects.insert(intent_ref.num, Object::Dict(intent));
            catalog.insert(
                self.names.intern(b"OutputIntents"),
                Object::Array(vec![Object::Ref(intent_ref)]),
            );

            let packet = archival_packet(&profile, &self.info, &self.names);
            let mut metadata = Dict::new();
            metadata.insert(Name::TYPE, Object::Name(self.names.intern(b"Metadata")));
            metadata.insert(
                self.names.intern(b"Subtype"),
                Object::Name(self.names.intern(b"XML")),
            );
            self.objects.insert_stream(
                metadata_ref.num,
                StreamData {
                    dict: metadata,
                    data: packet,
                },
            );
            catalog.insert(self.names.intern(b"Metadata"), Object::Ref(metadata_ref));

            if let Some(language) = &profile.language {
                catalog.insert(
                    self.names.intern(b"Lang"),
                    Object::String(PdfString::literal(language.as_bytes().to_vec())),
                );
            }
        }
        // The caller's own statement of the document's language, where a
        // profile has not already made one.
        if let Some(language) = &self.language {
            let key = self.names.intern(b"Lang");
            if catalog.get(key).is_none() {
                catalog.insert(
                    key,
                    Object::String(encode_text_string(language, self.declared_version())),
                );
            }
        }
        // ISO 32000-2 14.13: the files associated with the document as a
        // whole. Numbered here only when there are some.
        let associated = std::mem::take(&mut self.associated);
        if !associated.is_empty() {
            let af = self.write_associated_files(&associated);
            catalog.insert(self.names.intern(b"AF"), af);
        }

        // 14.7.2: the structure tree, when any page tagged anything. One
        // `/Document` element holds every page's roots, which is the shape
        // ISO 19005 Level A asks for and costs a document with one page
        // nothing it would not otherwise have.
        let is_tagged = pages.structure.is_tagged;
        let struct_root = pages.struct_root;
        let struct_root = struct_root.or_else(|| is_tagged.then(|| self.allocate()));
        if let Some(root) = struct_root {
            // **One tree for the document, folded out of the pages' nodes.**
            // Elements the caller named are merged across every page
            // they were opened on, and every kid list is put into the
            // caller's order — which is the source document's, and is not page
            // order the moment anything was drawn on a page other than the one
            // it reads on.
            let document = self.document_element(&mut pages);
            // Numbered before any element, so every `/NS` has a
            // reference to name. None for a document with no namespace,
            // which therefore numbers its objects as it always has.
            self.number_namespaces(&mut pages);
            let struct_kids = self.write_structure(document, &mut pages);
            // An element of the MathML namespace is the inclusion of another
            // namespace's elements ISO/TS 32005 is the rules of, and 7.12.1
            // has a document that uses an extension say so.
            if pages.structure.mathml {
                self.declare_extension(&DeveloperExtension::namespace_inclusion());
            }
            // Each key's entry, in key order: a page's is an array of what
            // claims each of its ids, and for an object that is a content item
            // in its own right the value is a reference to its parent element,
            // not an array (14.7.4.4).
            let keys = pages.keys.list.from(0);
            let parent_tree: Vec<Object> = keys.map(|key| pages.structure.parent_of(key)).collect();

            let mut element = Dict::new();
            element.insert(Name::TYPE, Object::Name(self.names.intern(b"StructElem")));
            element.insert(
                self.names.intern(b"S"),
                Object::Name(self.names.intern(b"Document")),
            );
            // 14.7.2 Table 323: a structure element's parent is `/P` and its
            // children are `/K`. They are not `/Parent` and `/Kids` — those
            // are the page tree's — and using the page tree's constants here
            // produced a file every reader accepted and none could use, with
            // every marked-content id orphaned and no error anywhere.
            element.insert(self.names.intern(b"P"), Object::Ref(root));
            element.insert(self.names.intern(b"K"), Object::Array(struct_kids));
            self.objects.insert(document.num, Object::Dict(element));

            // 7.9.7, through the tree writer the `/IDTree` and the named
            // destinations use: a root that is its only leaf while the keys
            // fit one — the bytes a small document has always had — and a
            // balanced tree of leaves past that, so a reader's lookup of one
            // page's key is not a scan of every page's. The keys are one per
            // tagged page and one per held annotation, and the tree writer
            // refuses more than this crate's reader keeps; past that the one
            // leaf is written whole, still legal at any size, and a reader of
            // this crate reports `TreeTruncated` on it rather than nothing.
            let parent_tree_len = parent_tree.len();
            let entries: Vec<(i64, Object)> = parent_tree
                .into_iter()
                .enumerate()
                .map(|(key, value)| (i64::try_from(key).unwrap_or(i64::MAX), value))
                .collect();
            let next = &mut self.next;
            let objects = &mut self.objects;
            let written = crate::trees::write_number_tree(entries.clone(), &self.names, |node| {
                let reference = ObjRef::new(*next, 0);
                *next = next.saturating_add(1);
                objects.insert(reference.num, node);
                reference
            });
            let tree_ref = match written {
                Ok(tree) => tree,
                Err(_) => {
                    let nums = entries
                        .into_iter()
                        .flat_map(|(key, value)| [Object::Int(key), value])
                        .collect();
                    let tree_ref = self.allocate();
                    let mut tree = Dict::new();
                    tree.insert(self.names.intern(b"Nums"), Object::Array(nums));
                    self.objects.insert(tree_ref.num, Object::Dict(tree));
                    tree_ref
                }
            };

            let mut dict = Dict::new();
            dict.insert(
                Name::TYPE,
                Object::Name(self.names.intern(b"StructTreeRoot")),
            );
            dict.insert(
                self.names.intern(b"K"),
                Object::Array(vec![Object::Ref(document)]),
            );
            dict.insert(self.names.intern(b"ParentTree"), Object::Ref(tree_ref));
            // The key a future incremental update would take next, which is
            // one past the last used and not the count of pages: an untagged
            // page takes no key.
            dict.insert(
                self.names.intern(b"ParentTreeNextKey"),
                Object::Int(i64::try_from(parent_tree_len).unwrap_or(i64::MAX)),
            );
            // 14.7.2 Table 322: required when any element has an identifier —
            // a name tree from each identifier to its element, through the same
            // tree writer the named destinations use. Its one refusal is a tree
            // past the reader's cap; a tree refused is left out whole rather
            // than half written.
            let entries = pages.structure.take_ids();
            if !entries.is_empty() {
                let next = &mut self.next;
                let objects = &mut self.objects;
                let tree = crate::trees::write_name_tree(entries, &self.names, |node| {
                    let reference = ObjRef::new(*next, 0);
                    *next = next.saturating_add(1);
                    objects.insert(reference.num, node);
                    reference
                });
                if let Ok(tree) = tree {
                    dict.insert(self.names.intern(b"IDTree"), Object::Ref(tree));
                }
            }
            // 14.7.3: a name to a name, for every custom type the caller
            // mapped. A `BTreeMap`, so the entries are in one order however
            // they were registered.
            if !self.role_map.is_empty() {
                let mut role_map = Dict::new();
                for (custom, standard) in &self.role_map {
                    role_map.insert(
                        self.names.intern(custom),
                        Object::Name(self.names.intern(standard)),
                    );
                }
                dict.insert(self.names.intern(b"RoleMap"), Object::Dict(role_map));
            }
            // ISO 32000-2 Table 354: every namespace, in the order registered,
            // each a Table 356 dictionary whose `/RoleMapNS` writes each
            // mapping as the errata's EXAMPLE 1 does, `[/type ns]`.
            if !self.namespaces.is_empty() {
                let mut listed = Vec::with_capacity(self.namespaces.len());
                for (namespace, reference) in
                    self.namespaces.iter().zip(&pages.structure.namespaces)
                {
                    let mut entry = Dict::new();
                    entry.insert(Name::TYPE, Object::Name(self.names.intern(b"Namespace")));
                    entry.insert(
                        self.names.intern(b"NS"),
                        Object::String(encode_text_string(&namespace.uri, self.declared_version())),
                    );
                    if !namespace.role_map.is_empty() {
                        let mut map = Dict::new();
                        for (custom, (target, at)) in &namespace.role_map {
                            let target_ref = pages.structure.namespaces.get(*at as usize);
                            let Some(target_ref) = target_ref else {
                                continue;
                            };
                            map.insert(
                                self.names.intern(custom),
                                Object::Array(vec![
                                    Object::Name(self.names.intern(target)),
                                    Object::Ref(*target_ref),
                                ]),
                            );
                        }
                        entry.insert(self.names.intern(b"RoleMapNS"), Object::Dict(map));
                    }
                    self.objects.insert(reference.num, Object::Dict(entry));
                    listed.push(Object::Ref(*reference));
                }
                dict.insert(self.names.intern(b"Namespaces"), Object::Array(listed));
            }
            // ISO 32000-2 14.13: the files associated with the structure as a
            // whole.
            let files = std::mem::take(&mut self.structure_associated);
            if !files.is_empty() {
                let af = self.write_associated_files(&files);
                dict.insert(self.names.intern(b"AF"), af);
            }
            self.objects.insert(root.num, Object::Dict(dict));
            catalog.insert(self.names.intern(b"StructTreeRoot"), Object::Ref(root));

            // 14.7.1: `/Marked true` is the claim that the tagging is
            // complete enough to be used, which is what this builder's
            // construction guarantees — every marked sequence is claimed by
            // the element that opened it.
            let mut mark_info = Dict::new();
            mark_info.insert(self.names.intern(b"Marked"), Object::Bool(true));
            catalog.insert(self.names.intern(b"MarkInfo"), Object::Dict(mark_info));
        }

        let outline = std::mem::take(&mut self.outline);
        if !outline.is_empty() {
            let root = self.allocate();
            let children = self.write_outline(&outline, &pages, &live, root);
            let mut dict = Dict::new();
            dict.insert(Name::TYPE, Object::Name(self.names.intern(b"Outlines")));
            if let Some((first, last, visible)) = children {
                dict.insert(self.names.intern(b"First"), Object::Ref(first));
                dict.insert(self.names.intern(b"Last"), Object::Ref(last));
                // 12.3.3 Table 152: the total number of *visible* items at all
                // levels — every top-level entry, plus everything an open one
                // exposes. Never negative: the root of an outline is the one
                // node that cannot be closed.
                dict.insert(Name::COUNT, Object::Int(visible));
            }
            self.objects.insert(root.num, Object::Dict(dict));
            catalog.insert(self.names.intern(b"Outlines"), Object::Ref(root));
        }

        // 8.11.4.2: the optional content properties, when any layer was added.
        if let Some(properties) = self.layer_properties() {
            catalog.insert(self.names.intern(b"OCProperties"), Object::Dict(properties));
        }

        // 12.3.2.3 and 7.7.4: the named destinations, as the catalog's
        // `/Names /Dests` tree, each value the explicit array the name stands
        // for. Written only when there are some — a `/Names` dictionary with
        // nothing in it is a statement where its absence is not.
        if !live.is_empty() {
            let entries: Vec<(Vec<u8>, Object)> = live
                .iter()
                .filter_map(|(name, (index, view))| {
                    let page = pages.page(*index as usize)?;
                    Some((
                        name.clone(),
                        crate::dest::destination_array(&self.names, page, view),
                    ))
                })
                .collect();
            let next = &mut self.next;
            let objects = &mut self.objects;
            let tree = crate::trees::write_name_tree(entries, &self.names, |node| {
                let reference = ObjRef::new(*next, 0);
                *next = next.saturating_add(1);
                objects.insert(reference.num, node);
                reference
            });
            // Neither refusal is reachable: `add_named_destination` refused a
            // second registration of a name and a tree past the reader's cap,
            // which are the only two things the tree writer refuses. A tree
            // that was somehow refused is left out whole rather than half
            // written, and the names pointing at it dangle.
            if let Ok(tree) = tree {
                let mut names = Dict::new();
                names.insert(self.names.intern(b"Dests"), Object::Ref(tree));
                catalog.insert(self.names.intern(b"Names"), Object::Dict(names));
            }
        }
        // 7.12: the developer extensions, nested in the catalog whole, as
        // 7.12.1 asks. Written only when something is declared, and after the
        // structure tree, which may be what declares one.
        let extensions = std::mem::take(&mut self.extensions);
        if !extensions.is_empty() {
            catalog.insert(self.names.intern(b"Extensions"), Object::Dict(extensions));
        }
        self.objects.insert(1, Object::Dict(catalog));

        let mut trailer = Dict::new();
        trailer.insert(Name::ROOT, Object::Ref(ObjRef::new(1, 0)));
        if !self.info.is_empty() {
            let info_ref = self.allocate();
            let info = std::mem::take(&mut self.info);
            self.objects.insert(info_ref.num, Object::Dict(info));
            trailer.insert(Name::INFO, Object::Ref(info_ref));
        }
        trailer
    }

    /// Writes one level of outline entries, returning `(first, last, visible)`.
    ///
    /// `visible` is what this level contributes to the count of the node above
    /// it: one for each entry, since every entry of a level that is shown at
    /// all is shown — plus, for an entry that is **open**, everything its own
    /// subtree exposes. A closed entry contributes exactly itself, which is
    /// what makes the number a count of what a reader can see rather than a
    /// count of what exists.
    ///
    /// Recursion is safe here because [`DocumentBuilder::set_outline`] has
    /// already walked the tree iteratively and refused anything deeper than
    /// [`crate::limits::MAX_NEST_DEPTH`].
    fn write_outline(
        &mut self,
        entries: &[OutlineEntry],
        pages: &Pages,
        live: &BTreeMap<Vec<u8>, (u32, DestKind)>,
        parent: ObjRef,
    ) -> Option<(ObjRef, ObjRef, i64)> {
        if entries.is_empty() {
            return None;
        }

        let refs: Vec<ObjRef> = entries.iter().map(|_| self.allocate()).collect();
        let mut visible: i64 = 0;

        for (index, entry) in entries.iter().enumerate() {
            let Some(&reference) = refs.get(index) else {
                continue;
            };
            let children = self.write_outline(&entry.children, pages, live, reference);

            let mut dict = Dict::new();
            // 12.3.3 Table 153: `/Title` is a text string, encoded as `/Info`'s
            // entries are and for the same reason.
            let title = encode_text_string(&entry.title, self.declared_version());
            dict.insert(self.names.intern(b"Title"), Object::String(title));
            dict.insert(Name::PARENT, Object::Ref(parent));

            // Ruling 6: each kind of destination as itself — an explicit one
            // never written as a name that looks like one, and a name never
            // flattened into the array it resolves to. This is the writer side
            // of the defect that made the engine being replaced turn "#page=2"
            // into a dead named destination.
            if let Some(target) = &entry.target {
                let page = |index: u32| pages.page(index as usize);
                let is_live = |name: &[u8]| live.contains_key(name);
                target.write(&self.names, &page, &is_live, &mut dict);
            }
            entry.style.write(&self.names, &mut dict);

            if let Some(&previous) = index.checked_sub(1).and_then(|i| refs.get(i)) {
                dict.insert(self.names.intern(b"Prev"), Object::Ref(previous));
            }
            if let Some(&next) = refs.get(index + 1) {
                dict.insert(self.names.intern(b"Next"), Object::Ref(next));
            }

            visible += 1;
            if let Some((first, last, below)) = children {
                dict.insert(self.names.intern(b"First"), Object::Ref(first));
                dict.insert(self.names.intern(b"Last"), Object::Ref(last));
                // 12.3.3 Table 153, and the sign is the whole entry. An open
                // item states how many descendants are showing; a **closed**
                // one states the negative of how many would show if it were
                // reopened. The magnitude is the same number in both cases,
                // so a writer that got only the sign wrong would produce a
                // tree that opens the wrong way in every viewer and reads
                // back identically through any reader that ignores it.
                dict.insert(
                    Name::COUNT,
                    Object::Int(if entry.open { below } else { -below }),
                );
                if entry.open {
                    visible += below;
                }
            }

            self.objects.insert(reference.num, Object::Dict(dict));
        }

        match (refs.first(), refs.last()) {
            (Some(&first), Some(&last)) => Some((first, last, visible)),
            _ => None,
        }
    }
}

// ---- the archival profile, on the builder ---------------------------------

impl DocumentBuilder {
    /// An empty document written under an ISO 19005 profile.
    ///
    /// From here on the builder **refuses** what the profile forbids, at the
    /// call that would have written it: an unembedded font, transparency in a
    /// part 1 document, a device colour the destination profile does not
    /// admit, an `/Info` entry part 4 has no room for. Each of those calls
    /// returns `false` and registers nothing, and [`Self::refusals`] says why
    /// with the clause.
    ///
    /// What cannot be judged until the document is finished — level A with a
    /// page that tagged nothing, a level the part does not define — is judged
    /// by [`Self::finish_archival`], which is the only way to serialize a
    /// profiled document and be told about it.
    ///
    /// A file that is to be read aloud, asked what it still lacks before it is finished:
    ///
    /// ```
    /// # use tinker_pdf_cos::{ArchivalLevel, ArchivalPart, ArchivalProfile, ArchivalRefusal};
    /// # use tinker_pdf_cos::{DeviceSpace, DocumentBuilder};
    /// # let spoken = |language: Option<&str>| ArchivalProfile {
    /// #     part: ArchivalPart::Two,
    /// #     level: Some(ArchivalLevel::A),
    /// #     destination_profile: b"an ICC profile".to_vec(),
    /// #     destination_space: DeviceSpace::Rgb,
    /// #     output_condition: "sRGB".to_string(),
    /// #     language: language.map(str::to_string),
    /// # };
    /// let draw = |mut builder: DocumentBuilder| {
    ///     builder.add_page(200.0, 100.0, |page| {
    ///         page.tagged(b"P", |page| page.raw(b"20 40 160 12 re f"));
    ///     });
    ///     builder
    /// };
    /// let mute = draw(DocumentBuilder::archival(spoken(None)));
    /// assert_eq!(mute.archival_refusal(), Some(ArchivalRefusal::LanguageMissing));
    ///
    /// let english = draw(DocumentBuilder::archival(spoken(Some("en"))));
    /// assert_eq!(english.profile().and_then(|own| own.language.as_deref()), Some("en"));
    /// assert!(english.finish_archival().is_ok());
    /// ```
    #[must_use]
    pub fn archival(profile: ArchivalProfile) -> DocumentBuilder {
        DocumentBuilder {
            profile: Some(profile),
            ..DocumentBuilder::new()
        }
    }

    /// The profile this document is being written under, if any.
    #[must_use]
    pub fn profile(&self) -> Option<&ArchivalProfile> {
        self.profile.as_ref()
    }

    /// Every call the profile refused, in the order they were made.
    ///
    /// The typed half of a refusal. The call itself answers `false` so a
    /// caller who checks it knows immediately; this is what they read to find
    /// out *which clause* said no, and it is what a test asserts on.
    #[must_use]
    pub fn refusals(&self) -> &[ArchivalRefusal] {
        &self.refusals
    }

    /// Serializes a profiled document, or refuses it.
    ///
    /// # Errors
    ///
    /// The conditions only a finished document has: a level the part does not
    /// define, a part 1-to-3 profile with no level, level A with no natural
    /// language or with a page that tagged nothing, a profile carrying no
    /// destination profile bytes, and an order of its layers that leaves one
    /// out. Each is an [`ArchivalRefusal`] naming its clause.
    ///
    /// A document with **no** profile is serialized unchanged rather than
    /// refused: `finish_archival` on an ordinary builder is a caller asking
    /// for bytes, and there is no standard for it to fail.
    pub fn finish_archival(self) -> Result<Vec<u8>, ArchivalRefusal> {
        match self.archival_refusal() {
            Some(refusal) => Err(refusal),
            None => Ok(self.finish()),
        }
    }

    /// What [`DocumentBuilder::finish_archival`] would refuse the document for
    /// if it ended now, and `None` for one it would write, a document with no
    /// profile among them. A document that is streamed
    /// ([`DocumentBuilder::stream_to`]) is asked this before it is ended.
    #[must_use]
    pub fn archival_refusal(&self) -> Option<ArchivalRefusal> {
        let profile = self.profile.as_ref()?;
        if let Some(refusal) = profile.refusal() {
            return Some(refusal);
        }
        if profile.level == Some(ArchivalLevel::A) {
            if profile.language.is_none() {
                return Some(ArchivalRefusal::LanguageMissing);
            }
            // 6.8.2: level A is a tagged structure tree, and a page with no
            // marked content contributes nothing to one. Caught here rather
            // than at `push_page` because a caller may legitimately draw into
            // a page after pushing nothing, and because the page that matters
            // is the one that reached the document.
            if let Some(page) = self.untagged() {
                return Some(ArchivalRefusal::UntaggedPage { page });
            }
        }
        self.refused_order()
    }

    /// Records a refusal and answers `true`, so a call site reads
    /// `if self.refuse(...) { return false; }`.
    fn refuse(&mut self, refusal: ArchivalRefusal) -> bool {
        self.refusals.push(refusal);
        true
    }

    /// Whether the profile forbids a font with no embedded program.
    fn refuses_unembedded_font(&mut self, resource: &[u8]) -> bool {
        if self.profile.is_none() {
            return false;
        }
        self.refuse(ArchivalRefusal::UnembeddedFont {
            resource: resource.to_vec(),
        })
    }

    /// Whether the profile is part 1's, which admits no transparency.
    fn forbids_transparency(&self) -> bool {
        self.profile
            .as_ref()
            .is_some_and(|profile| profile.part == ArchivalPart::One)
    }

    /// Whether ISO 19005-2 6.2.4.4's spot-colour rules bind this document:
    /// parts 2 to 4 share the clause, and part 1 has no counterpart.
    fn binds_spot_rules(&self) -> bool {
        self.profile
            .as_ref()
            .is_some_and(|profile| profile.part != ArchivalPart::One)
    }

    /// Whether the destination profile admits `space`.
    ///
    /// The same reading the validator's 6.2.3.3 rule makes, and it has to be:
    /// `DeviceGray` is admitted under any destination — a grey value is a
    /// value on the neutral axis of whatever device the intent names — and
    /// `DeviceRGB` and `DeviceCMYK` need their own kind.
    fn admits_device_space(profile: Option<&ArchivalProfile>, space: DeviceSpace) -> bool {
        let Some(profile) = profile else {
            return true;
        };
        match space {
            DeviceSpace::Gray => true,
            other => other == profile.destination_space,
        }
    }
}

/// The character `code` is in `WinAnsiEncoding`, the encoding an embedded simple
/// font is written with. One past the space that the encoding does not use is a
/// bullet (Annex D.2).
fn win_ansi_char(code: u8) -> char {
    tinker_pdf_font::base_char(tinker_pdf_font::BaseEncoding::WinAnsi, code)
        .filter(|c| code <= b' ' || !c.is_control())
        .unwrap_or('\u{2022}')
}

/// Escapes the five characters XML gives meaning to.
///
/// Written here rather than borrowed from `tinker-pdf-xml`: that crate reads
/// XML and this writes it, and a reader's unescaper is not a writer's escaper
/// however symmetric they look.
fn xml_escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

/// A PDF date string as XMP writes it: ISO 8601.
///
/// `D:20240102030405+01'00'` and `2024-01-02T03:04:05+01:00` are the same
/// instant spelled twice, and ISO 19005-1 6.7.3 requires the `/Info` entry and
/// the XMP property to agree. Returns `None` for a string this crate's own
/// date parser cannot read, in which case the property is not written — a
/// property carrying a date nobody could parse would be a second wrong answer
/// rather than a first right one.
fn iso8601(pdf_date: &str) -> Option<String> {
    let date = crate::text_string::parse_date(pdf_date)?;
    let zone = match date.utc_offset_minutes {
        None => String::new(),
        Some(0) => "Z".to_string(),
        Some(minutes) => {
            let sign = if minutes < 0 { '-' } else { '+' };
            let magnitude = minutes.abs();
            format!("{sign}{:02}:{:02}", magnitude / 60, magnitude % 60)
        }
    };
    Some(format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}{zone}",
        date.year, date.month, date.day, date.hour, date.minute, date.second
    ))
}

/// How an `/Info` entry is written into the packet.
enum XmpShape {
    /// A simple property: the text is the element's content.
    Text,
    /// An `rdf:Alt` with one language-tagged member.
    Alt,
    /// An `rdf:Seq` with one member.
    Seq,
    /// An ISO 8601 instant.
    Instant,
}

/// The eight `/Info` entries ISO 19005-1 6.7.3 pairs with an XMP property, in
/// the order they are written.
///
/// The order is fixed and the table is a constant, which is what makes the
/// packet byte-deterministic: the same `/Info` dictionary produces the same
/// bytes on every run and every target, with nothing read from a clock.
const XMP_PAIRINGS: &[(&[u8], &str, XmpShape)] = &[
    (b"Title", "dc:title", XmpShape::Alt),
    (b"Author", "dc:creator", XmpShape::Seq),
    (b"Subject", "dc:description", XmpShape::Alt),
    (b"Keywords", "pdf:Keywords", XmpShape::Text),
    (b"Creator", "xmp:CreatorTool", XmpShape::Text),
    (b"Producer", "pdf:Producer", XmpShape::Text),
    (b"CreationDate", "xmp:CreateDate", XmpShape::Instant),
    (b"ModDate", "xmp:ModifyDate", XmpShape::Instant),
];

/// The XMP packet a profiled document carries, byte for byte.
///
/// # Why it is generated rather than accepted from the caller
///
/// ISO 19005-1 6.7.3 requires every `/Info` entry to have an equivalent XMP
/// property, and the validator in this repository checks it. A caller handing
/// over a packet would have to satisfy that by hand, against a `/Info`
/// dictionary the builder owns — so the builder writes both, from one table,
/// and they cannot disagree.
///
/// # Determinism
///
/// Nothing here reads a clock, a locale, a hash seed or a pointer. The packet
/// is a pure function of the profile and the `/Info` dictionary, iterated in
/// [`XMP_PAIRINGS`]' fixed order, which is what ruling 4 asks of every byte
/// this writer emits.
pub(crate) fn archival_packet(
    profile: &ArchivalProfile,
    info: &Dict,
    names: &NameTable,
) -> Vec<u8> {
    let mut out = String::with_capacity(1024);
    out.push_str("<?xpacket begin=\"\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n");
    out.push_str("<x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\n");
    out.push_str("<rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n");

    out.push_str(
        "<rdf:Description rdf:about=\"\" \
         xmlns:pdfaid=\"http://www.aiim.org/pdfa/ns/id/\">\n",
    );
    out.push_str(&format!(
        "<pdfaid:part>{}</pdfaid:part>\n",
        profile.part.number()
    ));
    if let Some(level) = profile.level {
        out.push_str(&format!(
            "<pdfaid:conformance>{}</pdfaid:conformance>\n",
            level.letter()
        ));
    }
    // ISO 19005-4 6.7.3 identifies the amendment as well as the part, and
    // parts 1 to 3 have no equivalent of it.
    if profile.part == ArchivalPart::Four {
        out.push_str(&format!("<pdfaid:rev>{ARCHIVAL_REVISION}</pdfaid:rev>\n"));
    }
    out.push_str("</rdf:Description>\n");

    out.push_str(
        "<rdf:Description rdf:about=\"\" \
         xmlns:dc=\"http://purl.org/dc/elements/1.1/\" \
         xmlns:pdf=\"http://ns.adobe.com/pdf/1.3/\" \
         xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\">\n",
    );
    for (key, property, shape) in XMP_PAIRINGS {
        let Some(value) = info
            .get(names.intern(key))
            .and_then(Object::as_string)
            .map(|string| crate::text_string::decode_text_string(&string.bytes))
        else {
            continue;
        };
        if value.is_empty() {
            continue;
        }
        // Written on one line so the value carries no layout whitespace. A
        // reader cannot tell a pretty-printer's indentation from a value that
        // really begins with spaces, and this writer does not make it guess.
        match shape {
            XmpShape::Text => out.push_str(&format!(
                "<{property}>{}</{property}>\n",
                xml_escaped(&value)
            )),
            XmpShape::Alt => out.push_str(&format!(
                "<{property}><rdf:Alt><rdf:li xml:lang=\"x-default\">{}\
                 </rdf:li></rdf:Alt></{property}>\n",
                xml_escaped(&value)
            )),
            XmpShape::Seq => out.push_str(&format!(
                "<{property}><rdf:Seq><rdf:li>{}</rdf:li></rdf:Seq></{property}>\n",
                xml_escaped(&value)
            )),
            XmpShape::Instant => {
                if let Some(instant) = iso8601(&value) {
                    out.push_str(&format!("<{property}>{instant}</{property}>\n"));
                }
            }
        }
    }
    out.push_str("</rdf:Description>\n");

    out.push_str("</rdf:RDF>\n</x:xmpmeta>\n<?xpacket end=\"w\"?>");
    out.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CosDocument;

    /// **Appending to a structure element costs the same however many kids
    /// it already has.** Every append that reads after its siblings — a
    /// resumption after a child, a link — asks where the element's kids
    /// reach, and the first way the builder answered walked all of them. So
    /// an element of n kids cost n squared: lane 8C's fixer measured an EPUB
    /// paragraph of 10 000 / 20 000 / 40 000 inline `<span>`s at 3.8 / 13.1 /
    /// 48.7 s to open, all of it in that walk.
    ///
    /// One `/P` of `SPANS` `/Span`s drawn back to back, so each resumption of
    /// the paragraph between two of them is taken back empty, with a link
    /// after every eighth and a `continue_at` after every sixteenth: every
    /// way a kid joins or leaves an element. Held by count, not by a clock:
    /// every kid's order read, by whatever code reads it ([`look_at_kid`]),
    /// is at most eight per span. The walk as it was first written, put back
    /// word for word, reads 10 632 705.
    #[test]
    fn an_element_of_many_kids_costs_its_kids() {
        const SPANS: usize = 4096;
        let target = Target::Uri("https://example.org/".to_string());
        let mut builder = DocumentBuilder::new();
        KIDS_LOOKED.with(|looked| looked.set(0));
        builder.add_page(200.0, 200.0, |page| {
            page.tagged(b"P", |page| {
                for at in 0..SPANS {
                    page.tagged(b"Span", |page| page.raw(b"0 0 1 1 re f"));
                    if at % 8 == 0 {
                        assert!(page.link(0.0, 0.0, 1.0, 1.0, &target));
                    }
                    if at % 16 == 0 {
                        assert!(page.continue_at(u64::try_from(at).unwrap_or(0)));
                    }
                }
            });
        });
        let looked = KIDS_LOOKED.with(core::cell::Cell::get);
        assert!(
            looked <= 8 * SPANS,
            "a paragraph of {SPANS} spans looked at {looked} kids to place them"
        );

        let doc = crate::written_support::authored(
            "an element of many kids costs its kids",
            builder.finish(),
        );
        let page = crate::pages::at(&doc, 0).expect("a page");
        let content =
            String::from_utf8_lossy(&crate::pages::content_bytes(&doc, &page)).into_owned();
        assert_eq!(content.matches("/Span <<").count(), SPANS);
    }

    /// **Folding the pages' elements into one tree costs the same however many
    /// siblings an element has.** `finish` merges every page's elements by
    /// key, and attaches each `link_for` annotation to the element its key
    /// names after everything already there. The first way it did both
    /// walked: a keyed element looked for the sibling sharing its key through
    /// every sibling, and a keyed link looked for its element through the
    /// whole tree and then for where that element's kids reach through every
    /// kid. An EPUB keys every element and attaches its links by key, so a
    /// paragraph of n `<span>`s was n squared again once `next_order` was
    /// not: 1.82 / 5.40 / 17.66 s to open 10 000 / 20 000 / 40 000.
    ///
    /// One keyed `/P` of `SPANS` keyed `/Span`s, a `link_for` naming the
    /// paragraph after every eighth span and one naming a span four later,
    /// built **and finished** under the count of every kid's order read and
    /// every key compared ([`look_at_kid`]): at most eight per span. Each of
    /// the three walks put back word for word fails it: the siblings'
    /// 8 411 647, the tree's 1 074 687, the kids' 2 248 959.
    #[test]
    fn a_tree_of_many_keyed_elements_costs_its_elements() {
        const SPANS: u64 = 4096;
        let target = Target::Uri("https://example.org/".to_string());
        let mut builder = DocumentBuilder::new();
        KIDS_LOOKED.with(|looked| looked.set(0));
        builder.add_page(200.0, 200.0, |page| {
            page.tagged_keyed(b"P", 0, 0, |page| {
                for key in 1..=SPANS {
                    page.tagged_keyed(b"Span", key, key, |page| page.raw(b"0 0 1 1 re f"));
                    if key % 8 == 0 {
                        assert!(page.link_for(0, 0.0, 0.0, 1.0, 1.0, &target));
                    }
                    if key % 8 == 4 {
                        assert!(page.link_for(key, 0.0, 0.0, 1.0, 1.0, &target));
                    }
                }
            });
        });
        let bytes = builder.finish();
        crate::written_support::authored(
            "a tree of many keyed elements costs its elements",
            &bytes,
        );
        let looked = KIDS_LOOKED.with(core::cell::Cell::get);
        let spans = usize::try_from(SPANS).unwrap_or(usize::MAX);
        assert!(
            looked <= 8 * spans,
            "a paragraph of {SPANS} keyed spans looked at {looked} kids and elements \
             to build and finish"
        );

        let doc = CosDocument::open(bytes).expect("the built document opens");
        let page = crate::pages::at(&doc, 0).expect("a page");
        let content =
            String::from_utf8_lossy(&crate::pages::content_bytes(&doc, &page)).into_owned();
        assert_eq!(content.matches("/Span <<").count(), spans);
    }

    /// **An element with no kid gives a kid its own order**: a sequence
    /// resumed where the element's only one was taken back unwritten — a
    /// span opening at its first glyph on a page — reads where the element
    /// does, so a paragraph continued on the next page does not sort before
    /// its first page.
    #[test]
    fn an_element_with_no_kid_gives_a_kid_its_own_order() {
        let node = TaggedNode::new(b"P".to_vec(), None, (0, 7), None, false);
        assert_eq!(node.next_order(), (0, 7));
    }

    /// **Where an element's kids reach is the greatest of their orders,
    /// whatever joined and left.** A fixed pseudo-random script over one
    /// page — draw, open and close an element (keyed at an arbitrary order
    /// or not), `continue_at` an arbitrary order, a link, an empty and a
    /// drawn layer — and after every step, every open element's
    /// `next_order` is the maximum over its kids, worked out the slow way,
    /// or the element's own order where it has none.
    #[test]
    fn next_order_is_the_greatest_order_among_the_kids() {
        let target = Target::Uri("https://example.org/".to_string());
        let mut builder = DocumentBuilder::new();
        let layer = builder.add_layer("Notes", true).expect("a layer");
        let mut page = builder.begin_page(200.0, 200.0);
        let mut state: u64 = 0x2545_f491_4f6c_dd1d;
        let mut next = move |below: u64| {
            // A 64-bit linear congruential step (Knuth's MMIX constants).
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (state >> 33) % below
        };
        assert!(page.open_tag(&Tag::new(b"P")));
        for _ in 0..4096 {
            match next(8) {
                0 | 1 => page.raw(b"0 0 1 1 re f"),
                2 if page.tag_stack.len() < 6 => {
                    let tag = match next(2) {
                        0 => Tag::new(b"Span"),
                        _ => Tag::new(b"Span").keyed(next(1 << 20), next(100)),
                    };
                    assert!(page.open_tag(&tag));
                }
                3 if page.tag_stack.len() > 1 => assert!(page.close_tag()),
                4 => assert!(page.continue_at(next(100))),
                5 => assert!(page.link(0.0, 0.0, 1.0, 1.0, &target)),
                6 => assert!(page.optional(layer, |_| {})),
                7 => assert!(page.optional(layer, |page| page.raw(b"1 1 1 1 re f"))),
                _ => {}
            }
            for node in &page.tag_stack {
                let slow = node
                    .kids
                    .iter()
                    .map(TaggedKid::order)
                    .max()
                    .unwrap_or(node.order);
                assert_eq!(node.next_order(), slow);
            }
        }
        builder.push_page(page);
        crate::written_support::authored(
            "next order is the greatest order among the kids",
            builder.finish(),
        );
    }

    /// 7.3.4.2's three escapes, on the operator a caller writes its **own**
    /// codes through.
    ///
    /// `PageBuilder::text` escapes them and has done since it was written;
    /// `encoded_text` is a second producer of the same syntax and a second
    /// place to forget. Nothing catches it from a real book — no run in gap
    /// 31's corpus carries a parenthesis — so a defect that dropped the two
    /// bracket escapes survived that whole suite, and a content stream with an
    /// unbalanced `(` in it is a page no reader can lex.
    #[test]
    fn encoded_text_escapes_the_three_characters_a_literal_string_cannot_hold() {
        let mut builder = DocumentBuilder::new();
        builder.add_base_font(b"F0", b"Helvetica");
        builder.add_page(200.0, 200.0, |page| {
            page.encoded_text(
                b"F0",
                12.0,
                10.0,
                100.0,
                (0.0, 0.0),
                br"a(b)c\d",
                r"a(b)c\d",
            );
        });
        let bytes = builder.finish();
        crate::written_support::authored(
            "encoded text escapes the three characters a literal string cannot hold",
            &bytes,
        );
        let doc = CosDocument::open(bytes).expect("the built document opens");
        assert_eq!(
            doc.ladder_level(),
            crate::LadderLevel::Trust,
            "an unescaped bracket makes the content stream unlexable"
        );

        let page = crate::pages::at(&doc, 0).expect("a page");
        let content =
            String::from_utf8_lossy(&crate::pages::content_bytes(&doc, &page)).into_owned();
        assert!(
            content.contains(r"(a\(b\)c\\d) Tj"),
            "the three characters are not escaped: {content}"
        );
    }

    #[test]
    fn a_built_document_opens_and_reports_its_pages() {
        let mut builder = DocumentBuilder::new();
        builder.add_base_font(b"F0", b"Helvetica");
        for i in 1..=3 {
            builder.add_page(595.0, 842.0, |page| {
                page.text(b"F0", 18.0, 72.0, 742.0, &format!("Built page {i} of 3"));
            });
        }
        let bytes = builder.finish();
        crate::written_support::authored("a built document opens and reports its pages", &bytes);

        let doc = CosDocument::open(bytes).expect("the built document opens");
        assert_eq!(crate::pages::count(&doc), 3);
        assert_eq!(
            doc.ladder_level(),
            crate::LadderLevel::Trust,
            "our own output should need no repair"
        );
        assert!(
            doc.warnings().is_empty(),
            "nor provoke any leniency: {:?}",
            doc.warnings()
        );
    }

    #[test]
    fn built_pages_carry_their_geometry_and_content() {
        let mut builder = DocumentBuilder::new();
        builder.add_base_font(b"F0", b"Helvetica");
        builder.add_page(200.0, 100.0, |page| {
            page.text(b"F0", 12.0, 10.0, 50.0, "Hello");
        });
        let bytes = builder.finish();
        crate::written_support::authored("built pages carry their geometry and content", &bytes);

        let doc = CosDocument::open(bytes).expect("it opens");
        let pages = crate::pages::collect(&doc);
        let first = pages.first().expect("a page");

        assert_eq!(first.media_box.width(), 200.0);
        assert_eq!(first.media_box.height(), 100.0);

        let content = crate::pages::content_bytes(&doc, first);
        let text = String::from_utf8_lossy(&content);
        assert!(text.contains("BT"), "text operators: {text}");
        assert!(text.contains("(Hello)"), "the string: {text}");
    }

    /// `/CropBox` and `/BleedBox` are written when stated and **absent when
    /// not**, which is the half a writer gets wrong by defaulting them.
    ///
    /// 7.7.3.3 makes an absent `/CropBox` mean "the media box", so writing one
    /// equal to the media box on every page is not the same document: it turns
    /// a page that said nothing about its visible region into one that said the
    /// whole of it. Gap 30's fixed pages need exactly this distinction — only a
    /// `FixedPage` carrying a `ContentBox` gets a crop box — so both directions
    /// are asserted here rather than only the interesting one.
    #[test]
    fn a_page_carries_the_boxes_it_was_given_and_no_others() {
        let mut builder = DocumentBuilder::new();
        builder.add_page(612.0, 792.0, |page| {
            page.set_crop_box(72.0, 684.0, 216.0, 756.0);
            page.set_bleed_box(0.0, 0.0, 612.0, 792.0);
            page.set_trim_box(9.0, 18.0, 603.0, 774.0);
        });
        builder.add_page(612.0, 792.0, |page| {
            page.fill_rect(0.0, 0.0, 612.0, 792.0, 0.5);
        });
        let bytes = builder.finish();
        crate::written_support::authored(
            "a page carries the boxes it was given and no others",
            &bytes,
        );

        let doc = CosDocument::open(bytes).expect("it opens");
        let pages = crate::pages::collect(&doc);
        assert_eq!(pages.len(), 2);

        let stated = pages.first().expect("the first page");
        assert_eq!(
            (
                stated.crop_box.x0,
                stated.crop_box.y0,
                stated.crop_box.x1,
                stated.crop_box.y1
            ),
            (72.0, 684.0, 216.0, 756.0)
        );
        assert_eq!(
            stated.media_box.width(),
            612.0,
            "the media box is untouched"
        );

        // 7.7.3.3: an absent `/CropBox` reads back as the media box, so the
        // page object is what has to be inspected rather than the resolved
        // rectangle -- the two are indistinguishable through `Page`.
        let bare = pages.get(1).expect("the second page");
        let object = doc.get(bare.reference).expect("the page object");
        let dict = object.as_dict().expect("a page dictionary");
        for key in [&b"CropBox"[..], b"BleedBox", b"TrimBox"] {
            assert!(
                dict.get(doc.intern(key)).is_none(),
                "a page given no boxes carries none: /{}",
                String::from_utf8_lossy(key)
            );
        }

        for (key, stands) in [
            (&b"BleedBox"[..], [0.0, 0.0, 612.0, 792.0]),
            (b"TrimBox", [9.0, 18.0, 603.0, 774.0]),
        ] {
            let stated: Vec<f64> = doc
                .get(stated.reference)
                .expect("the page object")
                .as_dict()
                .and_then(|d| d.get_array(doc.intern(key)))
                .map(|values| values.iter().filter_map(Object::as_number).collect())
                .unwrap_or_default();
            assert_eq!(stated, stands, "/{}", String::from_utf8_lossy(key));
        }
    }

    #[test]
    fn strings_with_parentheses_survive_the_round_trip() {
        let mut builder = DocumentBuilder::new();
        builder.add_base_font(b"F0", b"Helvetica");
        builder.add_page(300.0, 100.0, |page| {
            page.text(b"F0", 12.0, 10.0, 50.0, r"a (nested) string\here");
        });
        let bytes = builder.finish();
        crate::written_support::authored("strings with parentheses survive the round trip", &bytes);

        let doc = CosDocument::open(bytes).expect("it opens");
        let pages = crate::pages::collect(&doc);
        let content = crate::pages::content_bytes(&doc, pages.first().expect("a page"));
        let text = String::from_utf8_lossy(&content);
        assert!(text.contains(r"\(nested\)"), "escaped: {text}");
    }

    /// A whole-page target, which is what an entry that only names a page
    /// wants.
    fn page_target(index: u32) -> Target {
        Target::Page {
            index,
            view: DestKind::Fit,
        }
    }

    /// Ruling 6 on the writer side: an outline destination round-trips as an
    /// explicit one.
    #[test]
    fn a_built_outline_round_trips_with_explicit_destinations() {
        let mut builder = DocumentBuilder::new();
        builder.add_base_font(b"F0", b"Helvetica");
        for _ in 0..6 {
            builder.add_page(595.0, 842.0, |_| {});
        }
        assert!(builder.set_outline(vec![
            OutlineEntry {
                title: "Part One".to_string(),
                target: Some(page_target(0)),
                open: true,
                children: vec![OutlineEntry {
                    title: "Chapter 1".to_string(),
                    target: Some(page_target(1)),
                    open: true,
                    children: vec![OutlineEntry {
                        title: "Section 1.1".to_string(),
                        target: Some(page_target(2)),
                        open: true,
                        children: Vec::new(),
                        ..OutlineEntry::default()
                    }],
                    ..OutlineEntry::default()
                }],
                ..OutlineEntry::default()
            },
            OutlineEntry {
                title: "Part Two".to_string(),
                target: Some(page_target(4)),
                open: true,
                children: Vec::new(),
                ..OutlineEntry::default()
            },
        ]));
        let bytes = builder.finish();
        crate::written_support::authored(
            "a built outline round trips with explicit destinations",
            &bytes,
        );

        let doc = CosDocument::open(bytes).expect("it opens");
        let items = crate::outline::outline(&doc);
        let flat = crate::OutlineItem::flatten(&items);

        let seen: Vec<(u32, String, Option<u32>)> = flat
            .iter()
            .map(|(depth, item)| {
                let page = match &item.destination {
                    Some(crate::Destination::Explicit { page_index, .. }) => *page_index,
                    other => panic!("expected an explicit destination, got {other:?}"),
                };
                (*depth, item.title.clone(), page)
            })
            .collect();

        // The same shape the mutool-generated fixture has.
        for want in [
            (0u32, "Part One", Some(0u32)),
            (1, "Chapter 1", Some(1)),
            (2, "Section 1.1", Some(2)),
            (0, "Part Two", Some(4)),
        ] {
            assert!(
                seen.iter()
                    .any(|(d, t, p)| *d == want.0 && t == want.1 && *p == want.2),
                "expected {want:?}; got {seen:#?}"
            );
        }
    }

    #[test]
    fn metadata_round_trips() {
        let mut builder = DocumentBuilder::new();
        builder.add_page(100.0, 100.0, |_| {});
        builder.set_info(b"Title", "A Built Document");
        builder.set_info(b"Producer", "tinker-pdf");
        let bytes = builder.finish();
        crate::written_support::authored("metadata round trips", &bytes);

        let doc = CosDocument::open(bytes).expect("it opens");
        let meta = crate::outline::metadata(&doc);
        assert_eq!(meta.title.as_deref(), Some("A Built Document"));
        assert_eq!(meta.producer.as_deref(), Some("tinker-pdf"));
    }

    #[test]
    fn an_empty_document_is_still_a_document() {
        let bytes = DocumentBuilder::new().finish();
        crate::written_support::authored("an empty document is still a document", &bytes);
        let doc = CosDocument::open(bytes).expect("even an empty one opens");
        assert_eq!(crate::pages::count(&doc), 0);
        assert!(doc.catalog().is_some());
    }
}

#[cfg(test)]
mod image_tests {
    use super::*;
    use crate::CosDocument;

    #[test]
    fn a_raw_image_round_trips_through_the_reader() {
        let mut builder = DocumentBuilder::new();
        // Two by two: red, green, blue, white.
        let pixels = [255u8, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255];
        assert!(builder.add_image(
            b"Im0",
            &ImageData::Rgb8 {
                width: 2,
                height: 2,
                data: &pixels,
            }
        ));
        builder.add_page(100.0, 100.0, |page| {
            page.image(b"Im0", 10.0, 10.0, 50.0, 50.0);
        });

        let doc = crate::written_support::authored(
            "a raw image round trips through the reader",
            builder.finish(),
        );
        let pages = crate::pages::collect(&doc);
        let content = crate::pages::content_bytes(&doc, pages.first().expect("a page"));
        let text = String::from_utf8_lossy(&content);

        assert!(text.contains("/Im0 Do"), "the image is drawn: {text}");
        assert!(text.contains("50 0 0 50 10 10 cm"), "and placed: {text}");
    }

    #[test]
    fn an_images_samples_survive_the_round_trip() {
        let mut builder = DocumentBuilder::new();
        let pixels = [1u8, 2, 3, 4, 5, 6];
        assert!(builder.add_image(
            b"Im0",
            &ImageData::Rgb8 {
                width: 2,
                height: 1,
                data: &pixels,
            }
        ));
        builder.add_page(10.0, 10.0, |_| {});

        let doc = crate::written_support::authored(
            "an images samples survive the round trip",
            builder.finish(),
        );
        // The image is the only stream with /Subtype /Image.
        let subtype = doc.intern(b"Subtype");
        let found = (1..20u32).find_map(|num| {
            let r = ObjRef::new(num, 0);
            let object = doc.get(r).ok()?;
            let dict = object.as_dict()?;
            let is_image = dict
                .get(subtype)
                .and_then(Object::as_name)
                .and_then(|n| doc.name_bytes(n))
                .is_some_and(|b| b.as_ref() == b"Image");
            is_image.then_some(r)
        });

        let reference = found.expect("an image object");
        assert_eq!(
            doc.stream_decoded(reference).ok(),
            Some(pixels.to_vec()),
            "the samples come back unchanged"
        );
    }

    #[test]
    fn a_jpeg_is_embedded_without_being_re_encoded() {
        // A minimal JPEG header declaring 4x3, three components.
        let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x11, 0x08];
        jpeg.extend_from_slice(&3u16.to_be_bytes()); // height
        jpeg.extend_from_slice(&4u16.to_be_bytes()); // width
        jpeg.push(3); // components
        jpeg.extend_from_slice(&[1, 0x11, 0, 2, 0x11, 0, 3, 0x11, 0]);
        jpeg.extend_from_slice(&[0xFF, 0xD9]);

        let mut builder = DocumentBuilder::new();
        assert!(builder.add_image(b"Im0", &ImageData::Jpeg(&jpeg)));
        builder.add_page(10.0, 10.0, |_| {});

        let bytes = builder.finish();
        crate::written_support::authored("a jpeg is embedded without being re encoded", &bytes);
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("/DCTDecode"), "kept as JPEG");
        assert!(
            text.contains("/Width 4") && text.contains("/Height 3"),
            "dimensions read from the frame header, not guessed"
        );

        // And the exact bytes are still in the file.
        assert!(
            bytes.windows(jpeg.len()).any(|w| w == jpeg),
            "the JPEG data is embedded byte for byte"
        );
    }

    /// **A JPEG file of four components under Adobe's marker holds the
    /// complement of its ink** (ISO/IEC 10918-6, 6.5.3), and its image's
    /// `/Decode` says so, whether the caller names its space or the frame
    /// does; without the marker, with other components, or with the marker's
    /// name on a segment that holds no flag, it takes none.
    #[test]
    fn a_jpeg_of_complemented_ink_is_placed_under_its_decode() {
        // Headers alone: this writer reads no further.
        let header = |components: u8, app14: Option<&[u8]>| {
            let mut jpeg = vec![0xFF, 0xD8];
            // A segment of another application's before it.
            jpeg.extend_from_slice(&[0xFF, 0xE1, 0x00, 0x06, b'A', b'd', b'o', b'b']);
            if let Some(body) = app14 {
                jpeg.extend_from_slice(&[0xFF, 0xEE, 0x00, body.len() as u8 + 2]);
                jpeg.extend_from_slice(body);
            }
            jpeg.extend_from_slice(&[0xFF, 0xC0, 0x00, 8 + 3 * components, 8, 0, 3, 0, 4]);
            jpeg.push(components);
            for id in 1..=components {
                jpeg.extend_from_slice(&[id, 0x11, 0]);
            }
            jpeg.extend_from_slice(&[0xFF, 0xD9]);
            jpeg
        };
        let adobe: &[u8] = b"Adobe\x00\x64\x00\x00\x00\x00\x02";
        for (components, app14, complemented) in [
            (4u8, Some(adobe), true),
            (4, Some(&adobe[..11]), false),
            (4, Some(b"Ducky\x00\x64\x00\x00\x00\x00\x02"), false),
            (4, None, false),
            (3, Some(adobe), false),
            (1, Some(adobe), false),
        ] {
            let jpeg = header(components, app14);
            assert_eq!(jpeg_shape(&jpeg), Some((4, 3, components)));
            assert_eq!(jpeg_precision(&jpeg), Some(8));
            for fill in 1..=3 {
                let filled = [&jpeg[..2], &vec![0xFF; fill], &jpeg[2..]].concat();
                assert_eq!(jpeg_shape(&filled), Some((4, 3, components)), "{fill}");
            }
            assert_eq!(jpeg_complemented(&jpeg), complemented, "{components}");
            let named = CompressedImage {
                width: 4,
                height: 3,
                bits_per_component: 8,
                color_space: match components {
                    1 => ImageColorSpace::DeviceGray,
                    3 => ImageColorSpace::DeviceRgb,
                    _ => ImageColorSpace::DeviceCmyk,
                },
                filter: Some(ImageFilter::Dct),
                data: &jpeg,
                color_key_mask: None,
                soft_mask: None,
            };
            for image in [ImageData::Jpeg(&jpeg), ImageData::Compressed(named)] {
                let mut builder = DocumentBuilder::new();
                assert!(builder.add_image(b"Im", &image));
                builder.add_page(4.0, 3.0, |page| page.image(b"Im", 0.0, 0.0, 4.0, 3.0));
                let doc = crate::written_support::authored(
                    "a jpeg of complemented ink is placed under its decode",
                    builder.finish(),
                );
                let dict = (1..20u32)
                    .filter_map(|num| doc.get(ObjRef::new(num, 0)).ok())
                    .filter_map(|o| o.as_dict().cloned())
                    .find(|d| d.contains_key(Name::FILTER) && d.contains_key(doc.intern(b"Width")))
                    .expect("the image");
                let decode = dict.get(doc.intern(b"Decode")).and_then(Object::as_array);
                let turned: Vec<Object> = [1, 0].repeat(4).into_iter().map(Object::Int).collect();
                assert_eq!(
                    decode,
                    complemented.then_some(&turned[..]),
                    "{components} components"
                );
            }
        }
        // A marker past the first scan's header is none of the file's headers.
        let mut late = header(4, None);
        late.truncate(late.len() - 2);
        late.extend_from_slice(&[0xFF, 0xDA, 0x00, 0x02, 0xFF, 0xEE, 0x00, 14]);
        late.extend_from_slice(adobe);
        assert!(!jpeg_complemented(&late));
    }

    /// A JPEG 2000 file is placed as `/JPXDecode` with its own bytes, and
    /// the dictionary states neither a depth nor a space (Table 89).
    ///
    /// Read back through the parser rather than searched for as text, so the
    /// absence of `/ColorSpace` is a fact about the image dictionary and not
    /// about the file: a `/DeviceGray` elsewhere in the document would
    /// satisfy a text search for the wrong reason.
    #[test]
    fn a_jpx_image_is_placed_without_a_depth_or_a_space() {
        // Not a codestream: this writer never reads the bytes it places, and
        // the test is about the dictionary around them.
        const BODY: &[u8] = b"\xFF\x4F\xFF\x51 a JPEG 2000 codestream";
        let jpx = || CompressedImage {
            width: 1,
            height: 9,
            bits_per_component: 8,
            color_space: ImageColorSpace::DeviceGray,
            filter: Some(ImageFilter::Jpx),
            data: BODY,
            color_key_mask: None,
            soft_mask: None,
        };
        let mut builder = DocumentBuilder::new();
        assert!(builder.add_image(b"Im", &ImageData::Compressed(jpx())));
        builder.add_page(1.0, 9.0, |page| page.image(b"Im", 0.0, 0.0, 1.0, 9.0));
        let bytes = builder.finish();
        crate::written_support::authored(
            "a jpx image is placed without a depth or a space",
            &bytes,
        );
        assert!(
            bytes.windows(BODY.len()).any(|w| w == BODY),
            "the bytes are placed as they are"
        );

        let doc = CosDocument::open(bytes).expect("the writer's own output parses");
        let dict = (1..20u32)
            .filter_map(|num| doc.get(ObjRef::new(num, 0)).ok())
            .filter_map(|o| o.as_dict().cloned())
            .find(|d| {
                d.get_name(Name::FILTER)
                    .and_then(|n| doc.name_bytes(n))
                    .is_some_and(|n| &*n == b"JPXDecode")
            })
            .expect("an image dictionary naming /JPXDecode");
        assert_eq!(dict.get_int(doc.intern(b"Width")), Some(1));
        assert_eq!(dict.get_int(doc.intern(b"Height")), Some(9));
        assert!(
            !dict.contains_key(doc.intern(b"BitsPerComponent")),
            "the codestream's precision applies"
        );
        assert!(
            !dict.contains_key(doc.intern(b"ColorSpace")),
            "the codestream's colour specification applies, unoverridden"
        );
        assert!(!dict.contains_key(Name::DECODE_PARMS));

        // A colour-key mask has no depth to be ranges over.
        let keyed = CompressedImage {
            color_key_mask: Some(&[(0, 0)]),
            ..jpx()
        };
        assert!(
            !DocumentBuilder::new().add_image(b"Im", &ImageData::Compressed(keyed)),
            "a colour-key mask over a /JPXDecode image is refused"
        );
    }

    /// A compressed image with nothing wrong with it, for the refusals below to
    /// be measured against.
    fn sound() -> CompressedImage<'static> {
        CompressedImage {
            width: 4,
            height: 2,
            bits_per_component: 8,
            color_space: ImageColorSpace::DeviceRgb,
            filter: Some(ImageFilter::FlatePngPredictor {
                colors: 3,
                bits_per_component: 8,
                columns: 4,
            }),
            data: b"encoded",
            color_key_mask: None,
            soft_mask: None,
        }
    }

    /// Every way a pre-compressed image can fail to describe an image, refused
    /// rather than written out as a dictionary a reader will choke on.
    ///
    /// The control comes first on purpose: a `compressed_image` that returned
    /// `None` unconditionally would satisfy every other line here.
    #[test]
    fn a_compressed_image_that_does_not_describe_an_image_is_refused() {
        let mut builder = DocumentBuilder::new();
        assert!(
            builder.add_image(b"Ok", &ImageData::Compressed(sound())),
            "the control is accepted"
        );

        const LOOKUP: [u8; 12] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
        let cases: Vec<(&str, CompressedImage<'_>)> = vec![
            (
                "no width",
                CompressedImage {
                    width: 0,
                    ..sound()
                },
            ),
            (
                "no height",
                CompressedImage {
                    height: 0,
                    ..sound()
                },
            ),
            (
                "no data",
                CompressedImage {
                    data: b"",
                    ..sound()
                },
            ),
            // Table 89 admits 1, 2, 4, 8 and 16 and nothing else. A depth of 3
            // would be read as 3 by the sample loop and produce a row stride
            // nothing in the file agrees with.
            (
                "a depth outside Table 89",
                CompressedImage {
                    bits_per_component: 3,
                    filter: Some(ImageFilter::FlatePngPredictor {
                        colors: 3,
                        bits_per_component: 3,
                        columns: 4,
                    }),
                    ..sound()
                },
            ),
            (
                "a depth of zero",
                CompressedImage {
                    bits_per_component: 0,
                    filter: None,
                    ..sound()
                },
            ),
            // 7.4.4.4: the three parameters describe the bytes, so a set that
            // disagrees with the image's own geometry unfilters at a stride the
            // data never had.
            (
                "/Columns that is not the width",
                CompressedImage {
                    filter: Some(ImageFilter::FlatePngPredictor {
                        colors: 3,
                        bits_per_component: 8,
                        columns: 3,
                    }),
                    ..sound()
                },
            ),
            (
                "/Colors that is not the component count",
                CompressedImage {
                    filter: Some(ImageFilter::FlatePngPredictor {
                        colors: 1,
                        bits_per_component: 8,
                        columns: 4,
                    }),
                    ..sound()
                },
            ),
            (
                "/BitsPerComponent that is not the depth",
                CompressedImage {
                    filter: Some(ImageFilter::FlatePngPredictor {
                        colors: 3,
                        bits_per_component: 4,
                        columns: 4,
                    }),
                    ..sound()
                },
            ),
            // 8.6.6.3.
            (
                "an empty palette",
                CompressedImage {
                    color_space: ImageColorSpace::Indexed {
                        base: DeviceSpace::Rgb,
                        lookup: b"",
                    },
                    filter: None,
                    ..sound()
                },
            ),
            (
                "a palette that is not whole entries",
                CompressedImage {
                    color_space: ImageColorSpace::Indexed {
                        base: DeviceSpace::Rgb,
                        lookup: &LOOKUP[..8],
                    },
                    filter: None,
                    ..sound()
                },
            ),
            (
                "a palette larger than the depth can index",
                CompressedImage {
                    bits_per_component: 1,
                    color_space: ImageColorSpace::Indexed {
                        base: DeviceSpace::Rgb,
                        lookup: &LOOKUP,
                    },
                    filter: None,
                    ..sound()
                },
            ),
            (
                "an indexed image at sixteen bits",
                CompressedImage {
                    bits_per_component: 16,
                    color_space: ImageColorSpace::Indexed {
                        base: DeviceSpace::Rgb,
                        lookup: &LOOKUP,
                    },
                    filter: None,
                    ..sound()
                },
            ),
            // 8.9.6.4.
            (
                "a colour key of the wrong length",
                CompressedImage {
                    color_key_mask: Some(&[(0, 0)]),
                    ..sound()
                },
            ),
            (
                "a colour key past the depth's range",
                CompressedImage {
                    color_key_mask: Some(&[(0, 0), (0, 0), (0, 256)]),
                    ..sound()
                },
            ),
            (
                "a colour key whose minimum is above its maximum",
                CompressedImage {
                    color_key_mask: Some(&[(0, 0), (0, 0), (9, 8)]),
                    ..sound()
                },
            ),
            // 11.6.5.3.
            (
                "a soft mask with no width",
                CompressedImage {
                    soft_mask: Some(SoftMask {
                        width: 0,
                        height: 2,
                        bits_per_component: 8,
                        filter: None,
                        data: b"xx",
                    }),
                    ..sound()
                },
            ),
            (
                "a soft mask with no data",
                CompressedImage {
                    soft_mask: Some(SoftMask {
                        width: 4,
                        height: 2,
                        bits_per_component: 8,
                        filter: None,
                        data: b"",
                    }),
                    ..sound()
                },
            ),
            (
                "a soft mask at a depth outside Table 89",
                CompressedImage {
                    soft_mask: Some(SoftMask {
                        width: 4,
                        height: 2,
                        bits_per_component: 7,
                        filter: None,
                        data: b"xx",
                    }),
                    ..sound()
                },
            ),
            (
                "a soft mask whose predictor claims three colours",
                CompressedImage {
                    soft_mask: Some(SoftMask {
                        width: 4,
                        height: 2,
                        bits_per_component: 8,
                        filter: Some(ImageFilter::FlatePngPredictor {
                            colors: 3,
                            bits_per_component: 8,
                            columns: 4,
                        }),
                        data: b"xx",
                    }),
                    ..sound()
                },
            ),
        ];

        for (what, image) in cases {
            assert!(
                !builder.add_image(b"Im", &ImageData::Compressed(image)),
                "{what} was accepted"
            );
        }
    }

    /// A refusal writes nothing at all — not even the part that was checked
    /// before the part that failed.
    ///
    /// The soft mask is the last thing validated and the only thing that gets
    /// an object of its own, so it is the one place an ordering mistake would
    /// leave an unreferenced stream behind in every file that hit it.
    #[test]
    fn a_refused_image_leaves_no_orphan_stream_behind() {
        let mut builder = DocumentBuilder::new();
        assert!(!builder.add_image(
            b"Im0",
            &ImageData::Compressed(CompressedImage {
                // Sound in every respect except its mask.
                soft_mask: Some(SoftMask {
                    width: 4,
                    height: 0,
                    bits_per_component: 8,
                    filter: None,
                    data: b"the mask that must not be written",
                }),
                ..sound()
            })
        ));
        builder.add_page(10.0, 10.0, |_| {});

        let bytes = builder.finish();
        crate::written_support::authored("a refused image leaves no orphan stream behind", &bytes);
        assert!(
            !bytes
                .windows(33)
                .any(|w| w == b"the mask that must not be written"),
            "the mask was written despite the image being refused"
        );
        assert!(
            !String::from_utf8_lossy(&bytes).contains("/Subtype /Image"),
            "and no image XObject exists at all"
        );
        let mut without = DocumentBuilder::new();
        without.add_page(10.0, 10.0, |_| {});
        assert_eq!(
            bytes,
            without.finish(),
            "nor a number the image was to have, which nothing stands under"
        );
    }

    /// A pre-compressed image with **no** filter is placed as raw samples and
    /// declares none, which is the other half of the `maybe_compress` contract:
    /// the rule is "a `/Filter` key means hands off", not "this variant means
    /// hands off".
    ///
    /// It also records something a reader of this variant needs to know.
    /// `WriteOptions::default()` has `compress: false`, and `finish` uses the
    /// default — so the writer will *not* deflate these bytes on the way out.
    /// Anything handing over a raster has to compress it itself or the samples
    /// land in the file at full size, which is `png_embed`'s reason for
    /// re-deflating the decoded route rather than leaving it to the writer.
    #[test]
    fn a_compressed_image_with_no_filter_is_placed_as_raw_samples() {
        let samples: Vec<u8> = (0..3 * 64 * 64).map(|i| (i % 251) as u8).collect();
        let mut builder = DocumentBuilder::new();
        assert!(builder.add_image(
            b"Im0",
            &ImageData::Compressed(CompressedImage {
                width: 64,
                height: 64,
                bits_per_component: 8,
                color_space: ImageColorSpace::DeviceRgb,
                filter: None,
                data: &samples,
                color_key_mask: None,
                soft_mask: None,
            })
        ));
        builder.add_page(64.0, 64.0, |page| page.image(b"Im0", 0.0, 0.0, 64.0, 64.0));

        let bytes = builder.finish();
        crate::written_support::authored(
            "a compressed image with no filter is placed as raw samples",
            &bytes,
        );
        assert!(
            bytes.windows(samples.len()).any(|w| w == samples),
            "the samples are in the file verbatim"
        );
        let doc = CosDocument::open(bytes).expect("it opens");
        let found = (1..20u32)
            .map(|num| ObjRef::new(num, 0))
            .find(|r| doc.stream_decoded(*r).is_ok_and(|d| d == samples))
            .expect("the image object");
        let dict = doc
            .get(found)
            .ok()
            .and_then(|o| o.as_dict().cloned())
            .expect("a stream dictionary");
        assert!(
            !dict.contains_key(Name::FILTER),
            "and no filter is claimed for them"
        );
    }

    #[test]
    fn an_image_that_does_not_match_its_size_is_refused() {
        let mut builder = DocumentBuilder::new();
        // Three bytes cannot be a 2x2 RGB image.
        assert!(!builder.add_image(
            b"Im0",
            &ImageData::Rgb8 {
                width: 2,
                height: 2,
                data: &[1, 2, 3],
            }
        ));
        assert!(!builder.add_image(b"Im1", &ImageData::Jpeg(b"not a jpeg")));
        assert!(!builder.add_image(
            b"Im2",
            &ImageData::Gray8 {
                width: 0,
                height: 5,
                data: &[],
            }
        ));
    }
}

/// The writer's missing half: `/ExtGState`, groups, shadings, patterns and a
/// composite font (gap 30 milestone 5).
///
/// Everything here is asserted against **the dictionary in the file**, read
/// back through this crate's own parser, rather than against the bytes the
/// builder emitted. The renderer's half of the criterion — write it, open it,
/// draw it, and compare against the same picture built by hand — is in
/// `crates/tinker-pdf/tests/writer_graphics.rs`, because it needs a renderer
/// and this crate has none.
///
/// # Why so many small tests rather than a few large ones
///
/// Almost every entry here has an independent twin that a single test cannot
/// tell apart. `/ca` and `/CA` are different parameters; `/I` and `/K` are
/// different flags over one group; `/W` and `/ToUnicode` are different
/// statements about one glyph; a stitching function can be wrong in the stitch
/// or in a sub-function. A suite with one test per *feature* passes with half
/// of each feature deleted, which is the shape this gap's milestones 2, 3 and 4
/// each found a survivor in.
#[cfg(test)]
mod graphics_tests {
    use super::*;
    use crate::CosDocument;

    /// A TrueType program with real metrics and a `cmap` that disagrees with
    /// the glyph a test draws.
    ///
    /// Four glyphs. Glyph 0 and glyph 1 are **empty**; glyphs 2 and 3 are
    /// filled squares. The `cmap` maps `A` to glyph **1**, so a build that
    /// addressed glyphs through characters would draw nothing where drawing
    /// glyph 2 draws a square — which is what
    /// `crates/tinker-pdf/tests/writer_graphics.rs` measures and what a
    /// composite font exists for.
    ///
    /// Advances are 600, 700, 800 and 900 **font units**, and the units per em
    /// is a parameter, so `/W` is only right if the scaling into PDF's
    /// thousandths happened.
    fn metric_font(units_per_em: u16, with_metrics: bool) -> Vec<u8> {
        let mut square = Vec::new();
        square.extend_from_slice(&1i16.to_be_bytes()); // one contour
        for value in [0i16, 0, 700, 700] {
            square.extend_from_slice(&value.to_be_bytes()); // bounding box
        }
        square.extend_from_slice(&3u16.to_be_bytes()); // last point index
        square.extend_from_slice(&0u16.to_be_bytes()); // no instructions
        square.extend_from_slice(&[0x01, 0x01, 0x01, 0x01]); // on curve, i16 deltas
        for dx in [0i16, 700, 0, -700] {
            square.extend_from_slice(&dx.to_be_bytes());
        }
        for dy in [0i16, 0, 700, 0] {
            square.extend_from_slice(&dy.to_be_bytes());
        }

        let size = square.len() as u32;
        let mut glyf = Vec::new();
        glyf.extend_from_slice(&square);
        glyf.extend_from_slice(&square);
        // Glyphs 0 and 1 are empty, so both squares sit at the front and the
        // offsets below point the last two glyphs at them.
        let loca_offsets: [u32; 5] = [0, 0, 0, size, size * 2];
        let mut loca = Vec::new();
        for offset in loca_offsets {
            loca.extend_from_slice(&offset.to_be_bytes());
        }

        let mut head = vec![0u8; 54];
        head[18..20].copy_from_slice(&units_per_em.to_be_bytes());
        head[50..52].copy_from_slice(&1i16.to_be_bytes()); // long loca

        let mut maxp = vec![0u8; 32];
        maxp[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
        maxp[4..6].copy_from_slice(&4u16.to_be_bytes());

        let mut hhea = vec![0u8; 36];
        hhea[34..36].copy_from_slice(&4u16.to_be_bytes());

        let mut hmtx = Vec::new();
        for advance in [600u16, 700, 800, 900] {
            hmtx.extend_from_slice(&advance.to_be_bytes());
            hmtx.extend_from_slice(&0i16.to_be_bytes());
        }

        // cmap format 4: `A` alone, mapping to glyph 1, plus the required
        // terminating segment at 0xFFFF.
        let first = u16::from(b'A');
        let mut sub = Vec::new();
        for value in [4u16, 32, 0, 4, 4, 1, 0] {
            sub.extend_from_slice(&value.to_be_bytes());
        }
        for value in [
            first,
            0xFFFF,
            0,
            first,
            0xFFFF,
            1u16.wrapping_sub(first),
            1,
            0,
            0,
        ] {
            sub.extend_from_slice(&value.to_be_bytes());
        }
        let mut cmap = Vec::new();
        for value in [0u16, 1, 3, 1] {
            cmap.extend_from_slice(&value.to_be_bytes());
        }
        cmap.extend_from_slice(&12u32.to_be_bytes());
        cmap.extend_from_slice(&sub);

        let mut tables: Vec<(&[u8; 4], &[u8])> = vec![(b"cmap", &cmap), (b"glyf", &glyf)];
        tables.push((b"head", &head));
        if with_metrics {
            tables.push((b"hhea", &hhea));
            tables.push((b"hmtx", &hmtx));
        }
        tables.push((b"loca", &loca));
        tables.push((b"maxp", &maxp));

        let mut out = Vec::new();
        out.extend_from_slice(&0x0001_0000u32.to_be_bytes());
        out.extend_from_slice(&(tables.len() as u16).to_be_bytes());
        out.extend_from_slice(&[0; 6]);
        let mut offset = 12 + tables.len() * 16;
        let mut body = Vec::new();
        for (tag, data) in tables {
            out.extend_from_slice(tag);
            out.extend_from_slice(&0u32.to_be_bytes());
            out.extend_from_slice(&(offset as u32).to_be_bytes());
            out.extend_from_slice(&(data.len() as u32).to_be_bytes());
            offset += data.len();
            body.extend_from_slice(data);
        }
        out.extend_from_slice(&body);
        out
    }

    /// The resource `name` of kind `kind` on the document's first page.
    fn resource(doc: &CosDocument, kind: &[u8], name: &[u8]) -> Dict {
        let pages = crate::pages::collect(doc);
        let page = pages.first().expect("a page");
        let resources = page.resources.as_ref().expect("the page has resources");
        let table = doc.resolve_key(resources, doc.intern(kind));
        let table = table
            .as_dict()
            .unwrap_or_else(|| panic!("no /{} sub-dictionary", String::from_utf8_lossy(kind)));
        let value = doc.resolve_key(table, doc.intern(name));
        value
            .as_dict()
            .cloned()
            .unwrap_or_else(|| panic!("no {} named", String::from_utf8_lossy(name)))
    }

    /// The name a key holds, as bytes.
    fn name_of(doc: &CosDocument, dict: &Dict, key: &[u8]) -> Option<Vec<u8>> {
        doc.resolve_key(dict, doc.intern(key))
            .as_name()
            .and_then(|n| doc.name_bytes(n))
            .map(|bytes| bytes.to_vec())
    }

    /// The numbers an array key holds, flattened one level.
    fn numbers(doc: &CosDocument, dict: &Dict, key: &[u8]) -> Vec<f64> {
        doc.resolve_key(dict, doc.intern(key))
            .as_array()
            .map(|values| {
                values
                    .iter()
                    .filter_map(|v| doc.resolve(v).as_number())
                    .collect()
            })
            .unwrap_or_default()
    }

    fn opened(builder: DocumentBuilder) -> CosDocument {
        crate::written_support::authored("a built document", builder.finish())
    }

    /// The content stream of the first page, as text.
    fn content(doc: &CosDocument) -> String {
        let pages = crate::pages::collect(doc);
        let bytes = crate::pages::content_bytes(doc, pages.first().expect("a page"));
        String::from_utf8_lossy(&bytes).into_owned()
    }

    // ---- /ExtGState ------------------------------------------------------

    /// `/ca` and `/CA` are **two** parameters, and each is written only when it
    /// was asked for.
    ///
    /// The failure this guards is not "the alpha is missing" — it is a writer
    /// that has one alpha and spells it into both keys, which draws every
    /// document anybody would write correctly and is wrong the moment a caller
    /// strokes and fills at different opacities. Both directions are asserted,
    /// because a test that only set the fill alpha would pass on a build that
    /// wrote `/ca` from `stroke_alpha`.
    #[test]
    fn fill_alpha_and_stroke_alpha_are_two_entries_and_not_one() {
        let mut builder = DocumentBuilder::new();
        assert!(builder.add_ext_gstate(
            b"GFill",
            &ExtGState {
                fill_alpha: Some(0.25),
                ..ExtGState::default()
            }
        ));
        assert!(builder.add_ext_gstate(
            b"GStroke",
            &ExtGState {
                stroke_alpha: Some(0.75),
                ..ExtGState::default()
            }
        ));
        assert!(builder.add_ext_gstate(
            b"GBoth",
            &ExtGState {
                fill_alpha: Some(0.1),
                stroke_alpha: Some(0.9),
                ..ExtGState::default()
            }
        ));
        builder.add_page(10.0, 10.0, |_| {});
        let doc = opened(builder);

        let fill = resource(&doc, b"ExtGState", b"GFill");
        assert_eq!(
            doc.resolve_key(&fill, doc.intern(b"ca")).as_number(),
            Some(0.25)
        );
        assert!(
            !fill.contains_key(doc.intern(b"CA")),
            "a state that said nothing about the stroke alpha says nothing"
        );

        let stroke = resource(&doc, b"ExtGState", b"GStroke");
        assert_eq!(
            doc.resolve_key(&stroke, doc.intern(b"CA")).as_number(),
            Some(0.75)
        );
        assert!(!stroke.contains_key(doc.intern(b"ca")));

        let both = resource(&doc, b"ExtGState", b"GBoth");
        assert_eq!(
            (
                doc.resolve_key(&both, doc.intern(b"ca")).as_number(),
                doc.resolve_key(&both, doc.intern(b"CA")).as_number()
            ),
            (Some(0.1), Some(0.9)),
            "and neither is read from the other"
        );

        assert_eq!(
            name_of(&doc, &both, b"Type").as_deref(),
            Some(&b"ExtGState"[..])
        );
    }

    /// Every one of 11.3.5's sixteen modes reaches `/BM` under its own name, and is
    /// the mode that name is read as; `/Compatible` is `/Normal`, and no other name is
    /// a mode's.
    #[test]
    fn every_blend_mode_reaches_the_state_under_its_own_name() {
        let modes = [
            (BlendMode::Normal, &b"Normal"[..]),
            (BlendMode::Multiply, b"Multiply"),
            (BlendMode::Screen, b"Screen"),
            (BlendMode::Overlay, b"Overlay"),
            (BlendMode::Darken, b"Darken"),
            (BlendMode::Lighten, b"Lighten"),
            (BlendMode::ColorDodge, b"ColorDodge"),
            (BlendMode::ColorBurn, b"ColorBurn"),
            (BlendMode::HardLight, b"HardLight"),
            (BlendMode::SoftLight, b"SoftLight"),
            (BlendMode::Difference, b"Difference"),
            (BlendMode::Exclusion, b"Exclusion"),
            (BlendMode::Hue, b"Hue"),
            (BlendMode::Saturation, b"Saturation"),
            (BlendMode::Color, b"Color"),
            (BlendMode::Luminosity, b"Luminosity"),
        ];

        let mut builder = DocumentBuilder::new();
        for (index, (mode, _)) in modes.iter().enumerate() {
            let resource = format!("BM{index}").into_bytes();
            assert!(builder.add_ext_gstate(
                &resource,
                &ExtGState {
                    blend_mode: Some(*mode),
                    ..ExtGState::default()
                }
            ));
        }
        builder.add_page(10.0, 10.0, |_| {});
        let doc = opened(builder);

        for (index, (_, spelling)) in modes.iter().enumerate() {
            let name = format!("BM{index}").into_bytes();
            let state = resource(&doc, b"ExtGState", &name);
            assert_eq!(
                name_of(&doc, &state, b"BM").as_deref(),
                Some(*spelling),
                "mode {index}"
            );
        }
        for (mode, spelling) in modes {
            assert_eq!(BlendMode::from_name(spelling), Some(mode));
        }
        assert_eq!(BlendMode::from_name(b"Compatible"), Some(BlendMode::Normal));
        for name in [&b""[..], b"multiply", b"Multiply ", b"None"] {
            assert_eq!(BlendMode::from_name(name), None);
        }
    }

    /// A soft mask names a transparency group and carries its kind and its
    /// backdrop; `/None` is a **different** statement from saying nothing.
    ///
    /// 11.6.5.2: an absent `/SMask` inherits whatever mask is in force and
    /// `/None` turns it off. A writer that treated them as one could not stop
    /// a mask at all.
    #[test]
    fn a_soft_mask_is_a_group_a_kind_and_a_backdrop_and_none_is_not_absence() {
        let mut builder = DocumentBuilder::new();
        assert!(builder.add_form(
            b"Fm0",
            &FormXObject {
                bbox: [0.0, 0.0, 10.0, 10.0],
                matrix: None,
                group: Some(TransparencyGroup {
                    color_space: DeviceSpace::Gray,
                    isolated: true,
                    knockout: false,
                }),
                content: b"1 g 0 0 10 10 re f",
            }
        ));
        assert!(builder.add_ext_gstate(
            b"GMask",
            &ExtGState {
                soft_mask: Some(StateMask::Group {
                    kind: MaskKind::Luminosity,
                    form: b"Fm0",
                    backdrop: Some(&[0.0]),
                    transfer: None,
                }),
                ..ExtGState::default()
            }
        ));
        assert!(builder.add_ext_gstate(
            b"GAlpha",
            &ExtGState {
                soft_mask: Some(StateMask::Group {
                    kind: MaskKind::Alpha,
                    form: b"Fm0",
                    backdrop: None,
                    transfer: None,
                }),
                ..ExtGState::default()
            }
        ));
        assert!(builder.add_ext_gstate(
            b"GOff",
            &ExtGState {
                soft_mask: Some(StateMask::None),
                ..ExtGState::default()
            }
        ));
        assert!(builder.add_ext_gstate(
            b"GSilent",
            &ExtGState {
                fill_alpha: Some(1.0),
                ..ExtGState::default()
            }
        ));
        builder.add_page(10.0, 10.0, |_| {});
        let doc = opened(builder);

        let mask = doc.resolve_key(
            &resource(&doc, b"ExtGState", b"GMask"),
            doc.intern(b"SMask"),
        );
        let mask = mask.as_dict().expect("a mask dictionary");
        assert_eq!(name_of(&doc, mask, b"Type").as_deref(), Some(&b"Mask"[..]));
        assert_eq!(
            name_of(&doc, mask, b"S").as_deref(),
            Some(&b"Luminosity"[..])
        );
        assert_eq!(numbers(&doc, mask, b"BC"), vec![0.0]);
        let group = doc.resolve_key(mask, doc.intern(b"G"));
        let group = group.as_dict().expect("the mask names a form");
        assert_eq!(
            name_of(&doc, group, b"Subtype").as_deref(),
            Some(&b"Form"[..]),
            "and it is the form, not a copy of the state"
        );

        let alpha = doc.resolve_key(
            &resource(&doc, b"ExtGState", b"GAlpha"),
            doc.intern(b"SMask"),
        );
        let alpha = alpha.as_dict().expect("a mask dictionary");
        assert_eq!(name_of(&doc, alpha, b"S").as_deref(), Some(&b"Alpha"[..]));
        assert!(
            !alpha.contains_key(doc.intern(b"BC")),
            "a mask given no backdrop states none"
        );

        let off = resource(&doc, b"ExtGState", b"GOff");
        assert_eq!(name_of(&doc, &off, b"SMask").as_deref(), Some(&b"None"[..]));

        let silent = resource(&doc, b"ExtGState", b"GSilent");
        assert!(
            !silent.contains_key(doc.intern(b"SMask")),
            "and a state that said nothing about the mask carries no key at all"
        );
        assert!(
            !mask.contains_key(doc.intern(b"TR")) && !alpha.contains_key(doc.intern(b"TR")),
            "a mask given no transfer function states the identity by saying nothing"
        );
    }

    /// A soft mask's `/TR` (11.6.5.2) is the function it is given, written as
    /// a function object the mask dictionary names; one that is no function
    /// of one value giving one is refused, and registers nothing.
    #[test]
    fn a_soft_mask_carries_its_transfer_function() {
        let mut builder = DocumentBuilder::new();
        assert!(builder.add_form(
            b"Fm0",
            &FormXObject {
                bbox: [0.0, 0.0, 10.0, 10.0],
                matrix: None,
                group: Some(TransparencyGroup {
                    color_space: DeviceSpace::Rgb,
                    isolated: true,
                    knockout: false,
                }),
                content: b"0 0 1 rg 0 0 5 10 re f",
            }
        ));
        let complement = Function::Exponential {
            domain: [0.0, 1.0],
            c0: vec![1.0],
            c1: vec![0.0],
            n: 1.0,
        };
        assert!(builder.add_ext_gstate(
            b"GOut",
            &ExtGState {
                soft_mask: Some(StateMask::Group {
                    kind: MaskKind::Alpha,
                    form: b"Fm0",
                    backdrop: None,
                    transfer: Some(&complement),
                }),
                ..ExtGState::default()
            }
        ));
        let two_outputs = Function::Exponential {
            domain: [0.0, 1.0],
            c0: vec![1.0, 1.0],
            c1: vec![0.0, 0.0],
            n: 1.0,
        };
        assert!(
            !builder.add_ext_gstate(
                b"GBad",
                &ExtGState {
                    soft_mask: Some(StateMask::Group {
                        kind: MaskKind::Alpha,
                        form: b"Fm0",
                        backdrop: None,
                        transfer: Some(&two_outputs),
                    }),
                    ..ExtGState::default()
                }
            ),
            "a transfer giving two values is no mask's"
        );
        builder.add_page(10.0, 10.0, |_| {});
        let doc = opened(builder);
        let mask = doc.resolve_key(&resource(&doc, b"ExtGState", b"GOut"), doc.intern(b"SMask"));
        let mask = mask.as_dict().expect("a mask dictionary");
        let transfer = doc.resolve_key(mask, doc.intern(b"TR"));
        let transfer = transfer.as_dict().expect("a function object");
        assert_eq!(
            doc.resolve_key(transfer, doc.intern(b"FunctionType"))
                .as_int(),
            Some(2)
        );
        assert_eq!(numbers(&doc, transfer, b"C0"), vec![1.0]);
        assert_eq!(numbers(&doc, transfer, b"C1"), vec![0.0]);
        let pages = crate::pages::collect(&doc);
        let resources = pages[0].resources.as_ref().expect("resources");
        let states = doc.resolve_key(resources, doc.intern(b"ExtGState"));
        assert_eq!(
            states.as_dict().map(Dict::len),
            Some(1),
            "the refused state registered nothing"
        );
    }

    /// **A mask's group is the form its name stands for** as the state is
    /// registered, which is the last one registered under it: another group
    /// takes the name over, and under a form that is no group there is none
    /// to mask with (11.6.5.2).
    #[test]
    fn a_soft_mask_is_the_last_form_of_its_name() {
        let form = |content: &'static [u8], group| FormXObject {
            bbox: [0.0, 0.0, 10.0, 10.0],
            matrix: None,
            group,
            content,
        };
        let group = Some(TransparencyGroup {
            color_space: DeviceSpace::Gray,
            isolated: true,
            knockout: false,
        });
        let masked = ExtGState {
            soft_mask: Some(StateMask::Group {
                kind: MaskKind::Luminosity,
                form: b"Fm0",
                backdrop: None,
                transfer: None,
            }),
            ..ExtGState::default()
        };
        let mut builder = DocumentBuilder::new();
        for (resource, content) in [(&b"GFirst"[..], b"0.25 g"), (b"GSecond", b"0.75 g")] {
            assert!(builder.add_form(b"Fm0", &form(content, group)));
            assert!(builder.add_ext_gstate(resource, &masked));
        }
        assert!(builder.add_form(b"Fm0", &form(b"0.5 g", None)));
        assert!(!builder.add_ext_gstate(b"GThird", &masked), "no group");
        builder.add_page(10.0, 10.0, |_| {});
        let doc = opened(builder);
        for (state, drawn) in [(&b"GFirst"[..], b"0.25 g"), (b"GSecond", b"0.75 g")] {
            let mask = doc.resolve_key(&resource(&doc, b"ExtGState", state), doc.intern(b"SMask"));
            let mask = mask.as_dict().expect("a mask dictionary");
            let group = mask.get(doc.intern(b"G")).and_then(Object::as_objref);
            let group = doc.stream_decoded(group.expect("the mask names its group"));
            assert_eq!(group.expect("it decodes"), drawn);
        }
    }

    /// Every way a graphics state can fail to be one, refused rather than
    /// written out.
    ///
    /// The control comes first for `a_compressed_image_that_does_not_describe
    /// _an_image_is_refused`'s reason: an `add_ext_gstate` that always returned
    /// false would satisfy every other line here.
    #[test]
    fn a_graphics_state_that_is_not_one_is_refused() {
        let mut builder = DocumentBuilder::new();
        assert!(builder.add_form(
            b"Plain",
            &FormXObject {
                bbox: [0.0, 0.0, 10.0, 10.0],
                matrix: None,
                group: None,
                content: b"",
            }
        ));
        assert!(builder.add_form(
            b"Group",
            &FormXObject {
                bbox: [0.0, 0.0, 10.0, 10.0],
                matrix: None,
                group: Some(TransparencyGroup {
                    color_space: DeviceSpace::Rgb,
                    isolated: false,
                    knockout: false,
                }),
                content: b"",
            }
        ));
        assert!(
            builder.add_ext_gstate(
                b"Ok",
                &ExtGState {
                    fill_alpha: Some(0.0),
                    stroke_alpha: Some(1.0),
                    blend_mode: Some(BlendMode::Multiply),
                    soft_mask: Some(StateMask::Group {
                        kind: MaskKind::Luminosity,
                        form: b"Group",
                        backdrop: Some(&[0.0, 0.0, 0.0]),
                        transfer: None,
                    }),
                }
            ),
            "the control is accepted"
        );

        let cases: Vec<(&str, ExtGState<'_>)> = vec![
            (
                "a fill alpha above one",
                ExtGState {
                    fill_alpha: Some(1.5),
                    ..ExtGState::default()
                },
            ),
            (
                "a fill alpha below zero",
                ExtGState {
                    fill_alpha: Some(-0.1),
                    ..ExtGState::default()
                },
            ),
            (
                "a fill alpha that is not a number",
                ExtGState {
                    fill_alpha: Some(f64::NAN),
                    ..ExtGState::default()
                },
            ),
            (
                "a stroke alpha above one",
                ExtGState {
                    stroke_alpha: Some(2.0),
                    ..ExtGState::default()
                },
            ),
            (
                // 11.6.5.2 requires `/G` to be a transparency group. A mask
                // over a plain form is one a reader cannot evaluate, and the
                // page it fails to mask looks like a page nobody masked.
                "a mask over a form that is not a group",
                ExtGState {
                    soft_mask: Some(StateMask::Group {
                        kind: MaskKind::Luminosity,
                        form: b"Plain",
                        backdrop: None,
                        transfer: None,
                    }),
                    ..ExtGState::default()
                },
            ),
            (
                "a mask over a form nobody registered",
                ExtGState {
                    soft_mask: Some(StateMask::Group {
                        kind: MaskKind::Alpha,
                        form: b"Missing",
                        backdrop: None,
                        transfer: None,
                    }),
                    ..ExtGState::default()
                },
            ),
            (
                "a backdrop with no components",
                ExtGState {
                    soft_mask: Some(StateMask::Group {
                        kind: MaskKind::Luminosity,
                        form: b"Group",
                        backdrop: Some(&[]),
                        transfer: None,
                    }),
                    ..ExtGState::default()
                },
            ),
            (
                "a backdrop that is not numbers",
                ExtGState {
                    soft_mask: Some(StateMask::Group {
                        kind: MaskKind::Luminosity,
                        form: b"Group",
                        backdrop: Some(&[f64::INFINITY]),
                        transfer: None,
                    }),
                    ..ExtGState::default()
                },
            ),
        ];

        for (what, state) in cases {
            assert!(
                !builder.add_ext_gstate(b"GS", &state),
                "{what} was accepted"
            );
        }

        builder.add_page(10.0, 10.0, |_| {});
        let doc = opened(builder);
        let states = crate::pages::collect(&doc);
        let resources = states[0].resources.as_ref().expect("resources");
        let table = doc.resolve_key(resources, doc.intern(b"ExtGState"));
        assert_eq!(
            table.as_dict().map(Dict::len),
            Some(1),
            "one accepted state, and nothing a refusal left behind"
        );
    }

    // ---- transparency groups --------------------------------------------

    /// `/I` and `/K` are independent, and each is written only when it is true.
    ///
    /// 11.6.6 defaults both to false, so an explicit `/I false` says exactly
    /// what its absence says and would be a second spelling of one group. All
    /// four combinations are checked because isolation and knockout are
    /// different mechanisms — one decides the group's backdrop, the other
    /// decides each element's — and a writer that derived either from the
    /// other would pass a test that only ever set them together.
    #[test]
    fn isolated_and_knockout_are_independent_flags() {
        let mut builder = DocumentBuilder::new();
        for (index, (isolated, knockout)) in
            [(false, false), (true, false), (false, true), (true, true)]
                .into_iter()
                .enumerate()
        {
            let name = format!("Fm{index}").into_bytes();
            assert!(builder.add_form(
                &name,
                &FormXObject {
                    bbox: [0.0, 0.0, 10.0, 10.0],
                    matrix: None,
                    group: Some(TransparencyGroup {
                        color_space: DeviceSpace::Rgb,
                        isolated,
                        knockout,
                    }),
                    content: b"",
                }
            ));
        }
        builder.add_page(10.0, 10.0, |_| {});
        let doc = opened(builder);

        for (index, (isolated, knockout)) in
            [(false, false), (true, false), (false, true), (true, true)]
                .into_iter()
                .enumerate()
        {
            let name = format!("Fm{index}").into_bytes();
            let form = resource(&doc, b"XObject", &name);
            let group = doc.resolve_key(&form, doc.intern(b"Group"));
            let group = group.as_dict().expect("a group dictionary");
            assert_eq!(
                name_of(&doc, group, b"S").as_deref(),
                Some(&b"Transparency"[..])
            );
            assert_eq!(
                name_of(&doc, group, b"CS").as_deref(),
                Some(&b"DeviceRGB"[..])
            );
            assert_eq!(
                doc.resolve_key(group, doc.intern(b"I")).as_bool(),
                isolated.then_some(true),
                "isolated on Fm{index}"
            );
            assert_eq!(
                doc.resolve_key(group, doc.intern(b"K")).as_bool(),
                knockout.then_some(true),
                "knockout on Fm{index}"
            );
        }
    }

    /// A form carries its box, its matrix, its content and the resources
    /// registered before it — and never itself.
    #[test]
    fn a_form_carries_its_geometry_its_content_and_the_resources_before_it() {
        let mut builder = DocumentBuilder::new();
        builder.add_base_font(b"F0", b"Helvetica");
        assert!(builder.add_form(
            b"Inner",
            &FormXObject {
                bbox: [0.0, 0.0, 4.0, 4.0],
                matrix: None,
                group: None,
                content: b"0 g 0 0 4 4 re f",
            }
        ));
        assert!(builder.add_form(
            b"Outer",
            &FormXObject {
                bbox: [1.0, 2.0, 9.0, 8.0],
                matrix: Some([2.0, 0.0, 0.0, 2.0, 5.0, 6.0]),
                group: None,
                content: b"/Inner Do",
            }
        ));
        builder.add_page(10.0, 10.0, |page| {
            assert!(page.form(b"Outer"));
        });
        let doc = opened(builder);

        let outer = resource(&doc, b"XObject", b"Outer");
        assert_eq!(
            name_of(&doc, &outer, b"Subtype").as_deref(),
            Some(&b"Form"[..])
        );
        assert_eq!(numbers(&doc, &outer, b"BBox"), vec![1.0, 2.0, 9.0, 8.0]);
        assert_eq!(
            numbers(&doc, &outer, b"Matrix"),
            vec![2.0, 0.0, 0.0, 2.0, 5.0, 6.0]
        );
        assert!(
            !outer.contains_key(doc.intern(b"Group")),
            "a form given no group is not a transparency group"
        );

        let resources = doc.resolve_key(&outer, doc.intern(b"Resources"));
        let resources = resources.as_dict().expect("the form has resources");
        let xobjects = doc.resolve_key(resources, doc.intern(b"XObject"));
        let xobjects = xobjects.as_dict().expect("and an /XObject table");
        assert!(
            xobjects.contains_key(doc.intern(b"Inner")),
            "it can name the form registered before it"
        );
        assert!(
            !xobjects.contains_key(doc.intern(b"Outer")),
            "and never itself, which is what makes a cycle unreachable"
        );
        let fonts = doc.resolve_key(resources, doc.intern(b"Font"));
        assert!(
            fonts
                .as_dict()
                .is_some_and(|d| d.contains_key(doc.intern(b"F0"))),
            "and the fonts registered before it"
        );

        assert!(content(&doc).contains("/Outer Do"));
    }

    /// A form that cannot be one is refused, and nothing it would have written
    /// reaches the file.
    #[test]
    fn a_form_that_cannot_be_one_is_refused_and_leaves_nothing_behind() {
        let mut builder = DocumentBuilder::new();
        for (what, form) in [
            (
                "a box with no width",
                FormXObject {
                    bbox: [4.0, 0.0, 4.0, 4.0],
                    matrix: None,
                    group: None,
                    content: b"the content of a form with no width",
                },
            ),
            (
                "a box with no height",
                FormXObject {
                    bbox: [0.0, 4.0, 4.0, 4.0],
                    matrix: None,
                    group: None,
                    content: b"the content of a form with no height",
                },
            ),
            (
                "a box back to front",
                FormXObject {
                    bbox: [9.0, 9.0, 1.0, 1.0],
                    matrix: None,
                    group: None,
                    content: b"the content of a form written backwards",
                },
            ),
            (
                "a box that is not numbers",
                FormXObject {
                    bbox: [0.0, 0.0, f64::NAN, 4.0],
                    matrix: None,
                    group: None,
                    content: b"the content of a form with no box",
                },
            ),
            (
                "a matrix that is not numbers",
                FormXObject {
                    bbox: [0.0, 0.0, 4.0, 4.0],
                    matrix: Some([1.0, 0.0, 0.0, 1.0, f64::INFINITY, 0.0]),
                    group: None,
                    content: b"the content of a form with no matrix",
                },
            ),
        ] {
            assert!(!builder.add_form(b"Fm", &form), "{what} was accepted");
        }
        builder.add_page(10.0, 10.0, |page| {
            assert!(!page.form(b"Fm"), "and no page can name what was refused");
        });

        let bytes = builder.finish();
        crate::written_support::authored(
            "a form that cannot be one is refused and leaves nothing behind",
            &bytes,
        );
        assert!(
            !bytes.windows(11).any(|w| w == b"the content"),
            "a refused form wrote a stream anyway"
        );
        assert!(
            !String::from_utf8_lossy(&bytes).contains("/Subtype /Form"),
            "and no form XObject exists at all"
        );
    }

    // ---- shadings and functions -----------------------------------------

    /// A type 2 shading and a type 3 shading are different objects with
    /// different geometry, and each carries the one it was given.
    ///
    /// Four coordinates against six is the whole difference in the dictionary,
    /// and a writer that shared a code path would have to drop the radii —
    /// producing an axial gradient where a radial one was asked for, which is
    /// a picture rather than an error.
    #[test]
    fn an_axial_shading_is_type_two_and_a_radial_is_type_three() {
        let ramp = Function::Exponential {
            domain: [0.0, 1.0],
            c0: vec![1.0, 0.0, 0.0],
            c1: vec![0.0, 0.0, 1.0],
            n: 1.0,
        };
        let mut builder = DocumentBuilder::new();
        assert!(builder.add_shading(
            b"Sh0",
            &Shading::Axial {
                color_space: DeviceSpace::Rgb,
                coords: [0.0, 0.0, 60.0, 0.0],
                function: ramp.clone(),
                extend: (true, false),
            }
        ));
        assert!(builder.add_shading(
            b"Sh1",
            &Shading::Radial {
                color_space: DeviceSpace::Rgb,
                coords: [30.0, 30.0, 0.0, 30.0, 30.0, 25.0],
                function: ramp,
                extend: (false, true),
            }
        ));
        builder.add_page(60.0, 60.0, |page| {
            assert!(page.shading(b"Sh0"));
        });
        let doc = opened(builder);

        let axial = resource(&doc, b"Shading", b"Sh0");
        assert_eq!(
            doc.resolve_key(&axial, doc.intern(b"ShadingType")).as_int(),
            Some(2)
        );
        assert_eq!(numbers(&doc, &axial, b"Coords"), vec![0.0, 0.0, 60.0, 0.0]);
        assert_eq!(
            name_of(&doc, &axial, b"ColorSpace").as_deref(),
            Some(&b"DeviceRGB"[..])
        );

        let radial = resource(&doc, b"Shading", b"Sh1");
        assert_eq!(
            doc.resolve_key(&radial, doc.intern(b"ShadingType"))
                .as_int(),
            Some(3)
        );
        assert_eq!(
            numbers(&doc, &radial, b"Coords"),
            vec![30.0, 30.0, 0.0, 30.0, 30.0, 25.0],
            "both circles, radii included"
        );

        // `/Extend` is two independent booleans and the pair is asymmetric in
        // both fixtures, so a writer that wrote one twice is caught.
        let extend = |dict: &Dict| -> Vec<bool> {
            doc.resolve_key(dict, doc.intern(b"Extend"))
                .as_array()
                .map(|values| values.iter().filter_map(Object::as_bool).collect())
                .unwrap_or_default()
        };
        assert_eq!(extend(&axial), vec![true, false]);
        assert_eq!(extend(&radial), vec![false, true]);

        assert!(content(&doc).contains("/Sh0 sh"));
    }

    /// A type 3 function is a stitch **over** type 2 functions, and the stitch
    /// and the sub-functions are two independent things to get right.
    #[test]
    fn a_stitching_function_carries_its_stitch_and_its_sub_functions() {
        let mut builder = DocumentBuilder::new();
        assert!(builder.add_shading(
            b"Sh0",
            &Shading::Axial {
                color_space: DeviceSpace::Rgb,
                coords: [0.0, 0.0, 60.0, 0.0],
                function: Function::Stitching {
                    domain: [0.0, 1.0],
                    functions: vec![
                        Function::Exponential {
                            domain: [0.0, 1.0],
                            c0: vec![1.0, 0.0, 0.0],
                            c1: vec![0.0, 1.0, 0.0],
                            n: 1.0,
                        },
                        Function::Exponential {
                            domain: [0.0, 1.0],
                            c0: vec![0.0, 1.0, 0.0],
                            c1: vec![0.0, 0.0, 1.0],
                            n: 2.0,
                        },
                    ],
                    bounds: vec![0.4],
                    encode: vec![[0.0, 1.0], [0.0, 1.0]],
                },
                extend: (false, false),
            }
        ));
        builder.add_page(60.0, 60.0, |_| {});
        let doc = opened(builder);

        let shading = resource(&doc, b"Shading", b"Sh0");
        let function = doc.resolve_key(&shading, doc.intern(b"Function"));
        let function = function.as_dict().expect("a function");
        assert_eq!(
            doc.resolve_key(function, doc.intern(b"FunctionType"))
                .as_int(),
            Some(3)
        );
        // The stitch: where each sub-function starts, and how its own domain is
        // reached once it does.
        assert_eq!(numbers(&doc, function, b"Domain"), vec![0.0, 1.0]);
        assert_eq!(numbers(&doc, function, b"Bounds"), vec![0.4]);
        assert_eq!(numbers(&doc, function, b"Encode"), vec![0.0, 1.0, 0.0, 1.0]);

        // The sub-functions: what colour comes out once it is reached. Read
        // from the array rather than assumed, because a stitch that named the
        // same sub-function twice would have a correct `/Bounds`.
        let subs = doc.resolve_key(function, doc.intern(b"Functions"));
        let subs = subs.as_array().expect("an array of functions").to_vec();
        assert_eq!(subs.len(), 2);
        let first = doc.resolve(&subs[0]);
        let first = first.as_dict().expect("a sub-function");
        let second = doc.resolve(&subs[1]);
        let second = second.as_dict().expect("a sub-function");
        for sub in [first, second] {
            assert_eq!(
                doc.resolve_key(sub, doc.intern(b"FunctionType")).as_int(),
                Some(2)
            );
        }
        assert_eq!(numbers(&doc, first, b"C0"), vec![1.0, 0.0, 0.0]);
        assert_eq!(numbers(&doc, first, b"C1"), vec![0.0, 1.0, 0.0]);
        assert_eq!(
            doc.resolve_key(first, doc.intern(b"N")).as_number(),
            Some(1.0)
        );
        assert_eq!(numbers(&doc, second, b"C0"), vec![0.0, 1.0, 0.0]);
        assert_eq!(numbers(&doc, second, b"C1"), vec![0.0, 0.0, 1.0]);
        assert_eq!(
            doc.resolve_key(second, doc.intern(b"N")).as_number(),
            Some(2.0),
            "each sub-function keeps its own exponent"
        );
    }

    /// Every way a shading or its function can fail to describe a gradient.
    #[test]
    fn a_shading_that_does_not_describe_a_gradient_is_refused() {
        let ramp = || Function::Exponential {
            domain: [0.0, 1.0],
            c0: vec![1.0, 0.0, 0.0],
            c1: vec![0.0, 0.0, 1.0],
            n: 1.0,
        };
        let mut builder = DocumentBuilder::new();
        assert!(
            builder.add_shading(
                b"Ok",
                &Shading::Axial {
                    color_space: DeviceSpace::Rgb,
                    coords: [0.0, 0.0, 1.0, 0.0],
                    function: ramp(),
                    extend: (false, false),
                }
            ),
            "the control is accepted"
        );

        let stitch = |bounds: Vec<f64>, encode: Vec<[f64; 2]>, count: usize| Function::Stitching {
            domain: [0.0, 1.0],
            functions: (0..count).map(|_| ramp()).collect(),
            bounds,
            encode,
        };
        let cases: Vec<(&str, Shading)> = vec![
            (
                "an axis of no length",
                Shading::Axial {
                    color_space: DeviceSpace::Rgb,
                    coords: [5.0, 5.0, 5.0, 5.0],
                    function: ramp(),
                    extend: (false, false),
                },
            ),
            (
                "an axis that is not numbers",
                Shading::Axial {
                    color_space: DeviceSpace::Rgb,
                    coords: [0.0, 0.0, f64::NAN, 0.0],
                    function: ramp(),
                    extend: (false, false),
                },
            ),
            (
                "a negative radius",
                Shading::Radial {
                    color_space: DeviceSpace::Rgb,
                    coords: [0.0, 0.0, -1.0, 0.0, 0.0, 5.0],
                    function: ramp(),
                    extend: (false, false),
                },
            ),
            (
                "two circles of no radius",
                Shading::Radial {
                    color_space: DeviceSpace::Rgb,
                    coords: [0.0, 0.0, 0.0, 9.0, 9.0, 0.0],
                    function: ramp(),
                    extend: (false, false),
                },
            ),
            (
                // 7.10.1: one output per component. Two numbers under
                // `/DeviceRGB` leaves a reader to invent the third.
                "a function that produces too few components",
                Shading::Axial {
                    color_space: DeviceSpace::Rgb,
                    coords: [0.0, 0.0, 1.0, 0.0],
                    function: Function::Exponential {
                        domain: [0.0, 1.0],
                        c0: vec![0.0, 0.0],
                        c1: vec![1.0, 1.0],
                        n: 1.0,
                    },
                    extend: (false, false),
                },
            ),
            (
                "a function whose ends disagree about how many components there are",
                Shading::Axial {
                    color_space: DeviceSpace::Gray,
                    coords: [0.0, 0.0, 1.0, 0.0],
                    function: Function::Exponential {
                        domain: [0.0, 1.0],
                        c0: vec![0.0],
                        c1: vec![1.0, 1.0],
                        n: 1.0,
                    },
                    extend: (false, false),
                },
            ),
            (
                "an exponent of zero",
                Shading::Axial {
                    color_space: DeviceSpace::Rgb,
                    coords: [0.0, 0.0, 1.0, 0.0],
                    function: Function::Exponential {
                        domain: [0.0, 1.0],
                        c0: vec![0.0, 0.0, 0.0],
                        c1: vec![1.0, 1.0, 1.0],
                        n: 0.0,
                    },
                    extend: (false, false),
                },
            ),
            (
                "a domain that does not increase",
                Shading::Axial {
                    color_space: DeviceSpace::Rgb,
                    coords: [0.0, 0.0, 1.0, 0.0],
                    function: Function::Exponential {
                        domain: [1.0, 1.0],
                        c0: vec![0.0, 0.0, 0.0],
                        c1: vec![1.0, 1.0, 1.0],
                        n: 1.0,
                    },
                    extend: (false, false),
                },
            ),
            // The stitch, wrong in each of its own three ways. None of these
            // is visible in a test of the sub-functions and none of the
            // sub-function refusals above is visible in a test of the stitch.
            (
                "a stitch with one bound too few",
                Shading::Axial {
                    color_space: DeviceSpace::Rgb,
                    coords: [0.0, 0.0, 1.0, 0.0],
                    function: stitch(vec![], vec![[0.0, 1.0], [0.0, 1.0]], 2),
                    extend: (false, false),
                },
            ),
            (
                "a stitch with one encode pair too few",
                Shading::Axial {
                    color_space: DeviceSpace::Rgb,
                    coords: [0.0, 0.0, 1.0, 0.0],
                    function: stitch(vec![0.5], vec![[0.0, 1.0]], 2),
                    extend: (false, false),
                },
            ),
            (
                "a stitch whose bounds do not increase",
                Shading::Axial {
                    color_space: DeviceSpace::Rgb,
                    coords: [0.0, 0.0, 1.0, 0.0],
                    function: stitch(vec![0.5, 0.5], vec![[0.0, 1.0], [0.0, 1.0], [0.0, 1.0]], 3),
                    extend: (false, false),
                },
            ),
            (
                "a stitch whose bound is outside its domain",
                Shading::Axial {
                    color_space: DeviceSpace::Rgb,
                    coords: [0.0, 0.0, 1.0, 0.0],
                    function: stitch(vec![2.0], vec![[0.0, 1.0], [0.0, 1.0]], 2),
                    extend: (false, false),
                },
            ),
            (
                "a stitch over nothing",
                Shading::Axial {
                    color_space: DeviceSpace::Rgb,
                    coords: [0.0, 0.0, 1.0, 0.0],
                    function: stitch(vec![], vec![], 0),
                    extend: (false, false),
                },
            ),
            (
                // A sub-function that is wrong while the stitch is right: the
                // other half of the pair above.
                "a stitch over a sub-function with the wrong component count",
                Shading::Axial {
                    color_space: DeviceSpace::Rgb,
                    coords: [0.0, 0.0, 1.0, 0.0],
                    function: Function::Stitching {
                        domain: [0.0, 1.0],
                        functions: vec![
                            ramp(),
                            Function::Exponential {
                                domain: [0.0, 1.0],
                                c0: vec![0.0],
                                c1: vec![1.0],
                                n: 1.0,
                            },
                        ],
                        bounds: vec![0.5],
                        encode: vec![[0.0, 1.0], [0.0, 1.0]],
                    },
                    extend: (false, false),
                },
            ),
        ];

        for (what, shading) in cases {
            assert!(!builder.add_shading(b"Sh", &shading), "{what} was accepted");
        }

        builder.add_page(10.0, 10.0, |page| {
            assert!(
                !page.shading(b"Sh"),
                "and no page can name what was refused"
            );
        });
        let doc = opened(builder);
        let pages = crate::pages::collect(&doc);
        let resources = pages[0].resources.as_ref().expect("resources");
        let table = doc.resolve_key(resources, doc.intern(b"Shading"));
        assert_eq!(
            table.as_dict().map(Dict::len),
            Some(1),
            "one accepted shading and nothing else"
        );
    }

    /// A calculator of two inputs, `x` and `y`, that paints red along `x` and
    /// green along `y` over `[0, 10]` each.
    fn two_input_calculator() -> Function {
        use CalculatorOp::{Number, Operator};
        Function::Calculator {
            domain: vec![[0.0, 10.0], [0.0, 10.0]],
            range: vec![[0.0, 1.0]; 3],
            // x y → x/10 y/10 0
            program: vec![
                Number(10.0),
                Operator("div"),
                Operator("exch"),
                Number(10.0),
                Operator("div"),
                Operator("exch"),
                Number(0.0),
            ],
        }
    }

    /// A type 1 shading is its `/Domain` and its function of two inputs, and
    /// no `/Coords` or `/Extend`, which are the gradients' (8.7.4.5.2): the
    /// domain in Table 79's `[x0 x1 y0 y1]` order, as given.
    #[test]
    fn a_function_based_shading_is_type_one_over_its_domain() {
        let mut builder = DocumentBuilder::new();
        assert!(builder.add_shading(
            b"Sh0",
            &Shading::FunctionBased {
                color_space: DeviceSpace::Rgb,
                domain: [0.0, 10.0, 2.0, 8.0],
                function: two_input_calculator(),
            }
        ));
        builder.add_page(10.0, 10.0, |page| {
            assert!(page.shading(b"Sh0"));
        });
        let doc = opened(builder);
        let shading = resource(&doc, b"Shading", b"Sh0");
        assert_eq!(
            doc.resolve_key(&shading, doc.intern(b"ShadingType"))
                .as_int(),
            Some(1)
        );
        assert_eq!(
            numbers(&doc, &shading, b"Domain"),
            vec![0.0, 10.0, 2.0, 8.0]
        );
        assert!(shading.get(doc.intern(b"Coords")).is_none());
        assert!(shading.get(doc.intern(b"Extend")).is_none());
        assert!(shading.get(doc.intern(b"Matrix")).is_none());
        let function = doc.resolve_key(&shading, doc.intern(b"Function"));
        let function = function.as_dict().expect("a function");
        assert_eq!(
            doc.resolve_key(function, doc.intern(b"FunctionType"))
                .as_int(),
            Some(4)
        );
        assert_eq!(
            numbers(&doc, function, b"Domain"),
            vec![0.0, 10.0, 0.0, 10.0],
            "two inputs, each its own pair"
        );
        assert!(content(&doc).contains("/Sh0 sh"));
    }

    /// Every way a function-based shading can fail to describe a colour over
    /// a rectangle: a domain with no area or that is no number, and a
    /// function that does not take two inputs or does not give the space's
    /// components. A stitch and an exponential take one input (7.10.3,
    /// 7.10.4), so they are refused here though a gradient takes either.
    #[test]
    fn a_function_based_shading_that_paints_no_rectangle_is_refused() {
        let ramp = Function::Exponential {
            domain: [0.0, 1.0],
            c0: vec![1.0, 0.0, 0.0],
            c1: vec![0.0, 0.0, 1.0],
            n: 1.0,
        };
        let one_input = Function::Calculator {
            domain: vec![[0.0, 1.0]],
            range: vec![[0.0, 1.0]; 3],
            program: vec![CalculatorOp::Operator("dup"), CalculatorOp::Operator("dup")],
        };
        let cases: Vec<(&str, Shading)> = vec![
            (
                "a domain of no width",
                Shading::FunctionBased {
                    color_space: DeviceSpace::Rgb,
                    domain: [5.0, 5.0, 0.0, 10.0],
                    function: two_input_calculator(),
                },
            ),
            (
                "a domain of no height",
                Shading::FunctionBased {
                    color_space: DeviceSpace::Rgb,
                    domain: [0.0, 10.0, 3.0, 3.0],
                    function: two_input_calculator(),
                },
            ),
            (
                "a domain that runs backwards",
                Shading::FunctionBased {
                    color_space: DeviceSpace::Rgb,
                    domain: [10.0, 0.0, 0.0, 10.0],
                    function: two_input_calculator(),
                },
            ),
            (
                "a domain that is not numbers",
                Shading::FunctionBased {
                    color_space: DeviceSpace::Rgb,
                    domain: [0.0, f64::INFINITY, 0.0, 10.0],
                    function: two_input_calculator(),
                },
            ),
            (
                "a function of one input",
                Shading::FunctionBased {
                    color_space: DeviceSpace::Rgb,
                    domain: [0.0, 10.0, 0.0, 10.0],
                    function: ramp,
                },
            ),
            (
                "a calculator of one input",
                Shading::FunctionBased {
                    color_space: DeviceSpace::Rgb,
                    domain: [0.0, 10.0, 0.0, 10.0],
                    function: one_input,
                },
            ),
            (
                "a function giving three components to a grey space",
                Shading::FunctionBased {
                    color_space: DeviceSpace::Gray,
                    domain: [0.0, 10.0, 0.0, 10.0],
                    function: two_input_calculator(),
                },
            ),
        ];
        let mut builder = DocumentBuilder::new();
        for (what, shading) in cases {
            assert!(!builder.add_shading(b"Sh", &shading), "{what} was accepted");
        }
        assert!(
            builder.add_shading(
                b"Ok",
                &Shading::FunctionBased {
                    color_space: DeviceSpace::Rgb,
                    domain: [0.0, 10.0, 0.0, 10.0],
                    function: two_input_calculator(),
                }
            ),
            "the control is accepted"
        );
    }

    /// A nest of stitching functions deeper than this repository's own reader
    /// will walk is refused rather than written.
    ///
    /// Not a resource bound — see [`MAX_FUNCTION_DEPTH`]. It is refused because
    /// a writer whose output its own reader declines is not a writer, and it is
    /// checked at a thousand deep as well as at nine to show the validator does
    /// not recurse.
    #[test]
    fn a_function_nested_deeper_than_the_reader_will_walk_is_refused() {
        let leaf = Function::Exponential {
            domain: [0.0, 1.0],
            c0: vec![0.0],
            c1: vec![1.0],
            n: 1.0,
        };
        let wrap = |inner: Function| Function::Stitching {
            domain: [0.0, 1.0],
            functions: vec![inner],
            bounds: vec![],
            encode: vec![[0.0, 1.0]],
        };

        let mut builder = DocumentBuilder::new();
        let mut nest = leaf.clone();
        for _ in 0..MAX_FUNCTION_DEPTH {
            nest = wrap(nest);
        }
        assert!(
            builder.add_shading(
                b"Deep",
                &Shading::Axial {
                    color_space: DeviceSpace::Gray,
                    coords: [0.0, 0.0, 1.0, 0.0],
                    function: nest.clone(),
                    extend: (false, false),
                }
            ),
            "exactly as deep as the reader walks is accepted"
        );

        for extra in [1usize, 1000] {
            let mut deeper = leaf.clone();
            for _ in 0..(MAX_FUNCTION_DEPTH as usize + extra) {
                deeper = wrap(deeper);
            }
            assert!(
                !builder.add_shading(
                    b"Deeper",
                    &Shading::Axial {
                        color_space: DeviceSpace::Gray,
                        coords: [0.0, 0.0, 1.0, 0.0],
                        function: deeper,
                        extend: (false, false),
                    }
                ),
                "{extra} levels past the reader's own limit was accepted"
            );
        }
    }

    // ---- tiling patterns -------------------------------------------------

    /// A tiling pattern carries its cell, its two steps and its matrix, and its
    /// content is the stream.
    #[test]
    fn a_tiling_pattern_carries_its_cell_its_steps_and_its_matrix() {
        let mut builder = DocumentBuilder::new();
        assert!(builder.add_tiling_pattern(
            b"P0",
            &TilingPattern {
                bbox: [0.0, 0.0, 8.0, 4.0],
                x_step: 10.0,
                y_step: 6.0,
                matrix: Some([1.0, 0.0, 0.0, 1.0, 3.0, 7.0]),
                tiling_type: TilingType::NoDistortion,
                content: b"0 0 1 rg 0 0 8 4 re f",
            }
        ));
        builder.add_page(40.0, 40.0, |page| {
            assert!(page.set_fill_pattern(b"P0"));
            page.raw(b"0 0 40 40 re f");
            assert!(page.set_stroke_pattern(b"P0"));
        });
        let doc = opened(builder);

        let pattern = resource(&doc, b"Pattern", b"P0");
        assert_eq!(
            doc.resolve_key(&pattern, doc.intern(b"PatternType"))
                .as_int(),
            Some(1)
        );
        assert_eq!(
            doc.resolve_key(&pattern, doc.intern(b"PaintType")).as_int(),
            Some(1)
        );
        assert_eq!(
            doc.resolve_key(&pattern, doc.intern(b"TilingType"))
                .as_int(),
            Some(2)
        );
        assert_eq!(numbers(&doc, &pattern, b"BBox"), vec![0.0, 0.0, 8.0, 4.0]);
        // The two steps differ from each other and from the cell, so a writer
        // that wrote one twice or derived either from the box is caught.
        assert_eq!(
            doc.resolve_key(&pattern, doc.intern(b"XStep")).as_number(),
            Some(10.0)
        );
        assert_eq!(
            doc.resolve_key(&pattern, doc.intern(b"YStep")).as_number(),
            Some(6.0)
        );
        assert_eq!(
            numbers(&doc, &pattern, b"Matrix"),
            vec![1.0, 0.0, 0.0, 1.0, 3.0, 7.0]
        );

        let text = content(&doc);
        assert!(text.contains("/Pattern cs /P0 scn"), "{text}");
        assert!(text.contains("/Pattern CS /P0 SCN"), "{text}");
    }

    /// Every way a tiling pattern can fail to tile.
    #[test]
    fn a_tiling_pattern_that_cannot_tile_is_refused() {
        let sound = || TilingPattern {
            bbox: [0.0, 0.0, 4.0, 4.0],
            x_step: 4.0,
            y_step: 4.0,
            matrix: None,
            tiling_type: TilingType::ConstantSpacing,
            content: b"the cell that must not be written",
        };
        let mut builder = DocumentBuilder::new();
        assert!(
            builder.add_tiling_pattern(b"Ok", &sound()),
            "the control is accepted"
        );

        for (what, pattern) in [
            (
                "a cell with no area",
                TilingPattern {
                    bbox: [0.0, 0.0, 0.0, 4.0],
                    ..sound()
                },
            ),
            (
                "a horizontal step of zero",
                TilingPattern {
                    x_step: 0.0,
                    ..sound()
                },
            ),
            (
                "a vertical step of zero",
                TilingPattern {
                    y_step: 0.0,
                    ..sound()
                },
            ),
            (
                "a step that is not a number",
                TilingPattern {
                    x_step: f64::NAN,
                    ..sound()
                },
            ),
            (
                "a matrix that is not numbers",
                TilingPattern {
                    matrix: Some([1.0, 0.0, 0.0, 1.0, 0.0, f64::NEG_INFINITY]),
                    ..sound()
                },
            ),
        ] {
            assert!(
                !builder.add_tiling_pattern(b"P", &pattern),
                "{what} was accepted"
            );
        }

        builder.add_page(10.0, 10.0, |page| {
            assert!(!page.set_fill_pattern(b"P"));
            assert!(!page.set_stroke_pattern(b"P"));
        });
        let bytes = builder.finish();
        crate::written_support::authored("a tiling pattern that cannot tile is refused", &bytes);
        assert_eq!(
            bytes.windows(8).filter(|w| *w == b"the cell").count(),
            1,
            "exactly the accepted pattern's cell is in the file"
        );
    }

    // ---- shading patterns ------------------------------------------------

    /// A gradient reached as a **colour**: `/PatternType 2` in `/Pattern`, its
    /// shading its own object, and a page naming it through `scn` and `SCN`.
    ///
    /// The two doors are asserted apart on purpose. A shading registered with
    /// `add_shading` lands in `/Shading` and is reachable only from `sh`, which
    /// floods the clip; a shading *pattern* lands in `/Pattern` and is a colour
    /// operand. A writer that put one in both tables would let a caller stroke
    /// with `sh`, which no reader can do.
    #[test]
    fn a_shading_pattern_is_a_colour_where_a_shading_resource_is_a_flood() {
        let ramp = Function::Exponential {
            domain: [0.0, 1.0],
            c0: vec![1.0, 0.0, 0.0],
            c1: vec![0.0, 0.0, 1.0],
            n: 1.0,
        };
        let mut builder = DocumentBuilder::new();
        assert!(builder.add_shading_pattern(
            b"P0",
            &ShadingPattern {
                shading: Shading::Axial {
                    color_space: DeviceSpace::Rgb,
                    coords: [0.0, 0.0, 20.0, 0.0],
                    function: ramp,
                    extend: (true, true),
                },
                matrix: Some([1.0, 0.0, 0.0, 1.0, 3.0, 7.0]),
            }
        ));
        builder.add_page(40.0, 40.0, |page| {
            assert!(page.set_fill_pattern(b"P0"));
            assert!(page.set_stroke_pattern(b"P0"));
            assert!(
                !page.shading(b"P0"),
                "a pattern is not a /Shading resource and `sh` cannot name one"
            );
        });
        let doc = opened(builder);

        let pattern = resource(&doc, b"Pattern", b"P0");
        assert_eq!(
            name_of(&doc, &pattern, b"Type").as_deref(),
            Some(&b"Pattern"[..])
        );
        assert_eq!(
            doc.resolve_key(&pattern, doc.intern(b"PatternType"))
                .as_int(),
            Some(2)
        );
        assert_eq!(
            numbers(&doc, &pattern, b"Matrix"),
            vec![1.0, 0.0, 0.0, 1.0, 3.0, 7.0]
        );
        // 8.7.3.3 does not give a shading pattern a `/PaintType`; that entry
        // is `/PatternType 1`'s, and writing it here would describe a tiling
        // pattern with no cell.
        assert!(
            doc.resolve_key(&pattern, doc.intern(b"PaintType"))
                .is_null(),
            "a shading pattern has no /PaintType"
        );

        let shading = doc.resolve_key(&pattern, doc.intern(b"Shading"));
        let shading = shading.as_dict().expect("the shading is a dictionary");
        assert_eq!(
            doc.resolve_key(shading, doc.intern(b"ShadingType"))
                .as_int(),
            Some(2)
        );
        assert_eq!(numbers(&doc, shading, b"Coords"), vec![0.0, 0.0, 20.0, 0.0]);

        let text = content(&doc);
        assert!(text.contains("/Pattern cs /P0 scn"), "{text}");
        assert!(text.contains("/Pattern CS /P0 SCN"), "{text}");
        assert!(!text.contains(" sh"), "{text}");
    }

    /// A shading pattern refuses what a shading refuses, and a refused one
    /// leaves **nothing** behind.
    ///
    /// The second half is the one worth writing down: the pattern dictionary
    /// and the shading are two objects, so a writer that allocated the pattern
    /// first would leave a `/Pattern` entry pointing at a shading it then
    /// declined to write — a resource that exists and cannot be drawn, which is
    /// worse than the refusal it was meant to be.
    #[test]
    fn a_shading_pattern_that_describes_no_gradient_is_refused_and_writes_nothing() {
        let ramp = || Function::Exponential {
            domain: [0.0, 1.0],
            c0: vec![1.0, 0.0, 0.0],
            c1: vec![0.0, 0.0, 1.0],
            n: 1.0,
        };
        let mut builder = DocumentBuilder::new();
        for (what, pattern) in [
            (
                "an axis of no length",
                ShadingPattern {
                    shading: Shading::Axial {
                        color_space: DeviceSpace::Rgb,
                        coords: [5.0, 5.0, 5.0, 5.0],
                        function: ramp(),
                        extend: (false, false),
                    },
                    matrix: None,
                },
            ),
            (
                "a function of the wrong arity",
                ShadingPattern {
                    shading: Shading::Axial {
                        color_space: DeviceSpace::Rgb,
                        coords: [0.0, 0.0, 1.0, 0.0],
                        function: Function::Exponential {
                            domain: [0.0, 1.0],
                            c0: vec![0.0, 0.0],
                            c1: vec![1.0, 1.0],
                            n: 1.0,
                        },
                        extend: (false, false),
                    },
                    matrix: None,
                },
            ),
            (
                "a matrix that is not numbers",
                ShadingPattern {
                    shading: Shading::Axial {
                        color_space: DeviceSpace::Rgb,
                        coords: [0.0, 0.0, 1.0, 0.0],
                        function: ramp(),
                        extend: (false, false),
                    },
                    matrix: Some([1.0, 0.0, 0.0, 1.0, f64::NAN, 0.0]),
                },
            ),
        ] {
            assert!(
                !builder.add_shading_pattern(b"P", &pattern),
                "{what} was accepted"
            );
        }
        builder.add_page(10.0, 10.0, |page| {
            assert!(!page.set_fill_pattern(b"P"));
        });
        let bytes = builder.finish();
        crate::written_support::authored(
            "a shading pattern that describes no gradient is refused and writes nothing",
            &bytes,
        );
        assert_eq!(
            bytes.windows(13).filter(|w| *w == b"/PatternType ").count(),
            0,
            "no pattern dictionary reached the file"
        );
        assert_eq!(
            bytes.windows(12).filter(|w| *w == b"/ShadingType").count(),
            0,
            "and neither did the shading a refused pattern would have carried"
        );
    }

    // ---- composite fonts -------------------------------------------------

    /// **A run that states some of its glyphs is one text object**
    /// (14.9.4): each span's `BDC … EMC` inside the run's `BT … ET`, the
    /// `TJ` array closed before it and after it, and the pen going on where
    /// it left off; with no spans the run is `glyph_run`'s, byte for byte;
    /// and a span that holds no glyph, reaches past the run or begins
    /// before the one before it ends is refused, writing nothing.
    #[test]
    fn a_stated_run_is_one_text_object_with_its_spans_inside() {
        let placed = |id: u16, text: &'static str, x: f64| PlacedGlyph {
            glyph: Glyph { id, text },
            x,
            rise: 0.0,
        };
        let glyphs = [
            placed(2, "A", 0.0),
            placed(3, "B", 7.0),
            placed(2, "", 14.0),
        ];
        let matrix = [1.0, 0.0, 0.0, 1.0, 5.0, 20.0];
        let mut builder = DocumentBuilder::new();
        assert!(builder.add_cid_font(b"C0", b"Metric", &metric_font(1000, true)));
        let mut plain = Vec::new();
        assert!(builder.glyph_run(&mut plain, b"C0", 12.0, matrix, &glyphs));
        let mut unstated = Vec::new();
        assert!(builder.glyph_run_stated(&mut unstated, b"C0", 12.0, matrix, &glyphs, &[]));
        assert_eq!(unstated, plain, "no span, the same run");
        let spans = [
            StatedGlyphs {
                glyphs: 1..2,
                text: "b",
            },
            StatedGlyphs {
                glyphs: 2..3,
                text: "",
            },
        ];
        let mut stated = Vec::new();
        assert!(builder.glyph_run_stated(&mut stated, b"C0", 12.0, matrix, &glyphs, &spans));
        let written = String::from_utf8(stated).expect("a content stream in ASCII");
        assert_eq!(written.matches("BT ").count(), 1, "{written}");
        assert_eq!(written.matches("ET\n").count(), 1, "{written}");
        assert!(
            written.contains("] TJ\n/Span <</ActualText (b)>> BDC\n["),
            "{written}"
        );
        assert!(
            written.contains("] TJ\nEMC\n/Span <</ActualText ()>> BDC\n["),
            "{written}"
        );
        assert!(written.ends_with("] TJ\nEMC\nET\n"), "{written}");
        // Each glyph where `glyph_run` puts it: the arrays, joined, are its.
        let joined = written
            .replace("] TJ\n/Span <</ActualText (b)>> BDC\n[", " ")
            .replace("] TJ\nEMC\n/Span <</ActualText ()>> BDC\n[", " ")
            .replace("] TJ\nEMC\nET\n", "] TJ\nET\n");
        let words = |text: &str| {
            text.split_whitespace()
                .map(str::to_owned)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            words(&joined),
            words(&String::from_utf8(plain).expect("ASCII"))
        );
        for refused in [
            vec![StatedGlyphs {
                glyphs: 1..1,
                text: "x",
            }],
            vec![StatedGlyphs {
                glyphs: 2..4,
                text: "x",
            }],
            vec![
                StatedGlyphs {
                    glyphs: 0..2,
                    text: "x",
                },
                StatedGlyphs {
                    glyphs: 1..3,
                    text: "y",
                },
            ],
        ] {
            let mut out = Vec::new();
            assert!(!builder.glyph_run_stated(&mut out, b"C0", 12.0, matrix, &glyphs, &refused));
            assert!(out.is_empty(), "a refused run writes nothing");
        }
    }

    /// A committed face, read from the font crate's data.
    fn liberation(name: &str) -> Vec<u8> {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../tinker-pdf-font/data/liberation");
        std::fs::read(dir.join(name)).unwrap_or_else(|error| panic!("{name}: {error}"))
    }

    /// **A program text is set in is registered once**: found again by the
    /// same `Arc` and by equal bytes, a font a caller registered over it
    /// found as well, each new one under a name nothing has; and a program
    /// `add_cid_font` refuses registers nothing.
    #[test]
    fn a_text_font_is_registered_once_and_found_by_its_program() {
        let mut builder = DocumentBuilder::new();
        let first: Arc<[u8]> = metric_font(1000, true).into();
        assert_eq!(
            builder.text_font(b"Metric", &first).as_deref(),
            Some(&b"Text.0"[..])
        );
        assert_eq!(
            builder.text_font(b"Metric", &Arc::clone(&first)).as_deref(),
            Some(&b"Text.0"[..])
        );
        let copy: Arc<[u8]> = metric_font(1000, true).into();
        assert_eq!(
            builder.text_font(b"Another", &copy).as_deref(),
            Some(&b"Text.0"[..])
        );

        assert!(builder.add_cid_font(b"Mine", b"Metric", &metric_font(500, true)));
        let mine: Arc<[u8]> = metric_font(500, true).into();
        assert_eq!(
            builder.text_font(b"Metric", &mine).as_deref(),
            Some(&b"Mine"[..])
        );

        assert!(builder.add_base_font(b"Text.1", b"Helvetica"));
        let second: Arc<[u8]> = metric_font(2048, true).into();
        assert_eq!(
            builder.text_font(b"Metric", &second).as_deref(),
            Some(&b"Text.2"[..])
        );

        let fonts = builder.resources.fonts.len();
        let none: Arc<[u8]> = b"not a font".to_vec().into();
        assert_eq!(builder.text_font(b"None", &none), None);
        assert_eq!(builder.resources.fonts.len(), fonts);
    }

    /// **A name given again is the last font's**: glyphs are measured by the
    /// font their name stands for, and a program whose font's name another has
    /// taken since is found all the same, under a name of its own.
    #[test]
    fn a_font_is_found_by_its_name_only_while_it_has_it() {
        let mut builder = DocumentBuilder::new();
        let program: Arc<[u8]> = metric_font(1000, true).into();
        assert!(builder.add_cid_font(b"Mine", b"Metric", &program));
        assert_eq!(
            builder.text_font(b"Metric", &program).as_deref(),
            Some(&b"Mine"[..])
        );
        assert!(builder.add_cid_font(b"Mine", b"Metric", &metric_font(500, true)));
        let glyphs = [Glyph { id: 2, text: "A" }];
        let readings = builder.glyph_readings(b"Mine", &glyphs).expect("a font");
        assert_eq!(readings[0].width, 1600.0, "800 of 500 units an em");
        for _ in 0..2 {
            assert_eq!(
                builder.text_font(b"Metric", &program).as_deref(),
                Some(&b"Text.0"[..])
            );
        }
        let readings = builder.glyph_readings(b"Text.0", &glyphs).expect("a font");
        assert_eq!(readings[0].width, 800.0);
        assert_eq!(builder.cid_fonts.len(), 2, "no program is embedded again");
    }

    /// **A page has the box and the turn it is given**, as the file states
    /// them: two opposite corners in either order and off the origin, and the
    /// quarter turns past whole ones. What is no box in the numbers the file
    /// would have, and what is no quarter turn, changes neither.
    #[test]
    fn a_page_has_the_box_and_the_turn_it_is_given() {
        let mut builder = DocumentBuilder::new();
        let mut page = builder.begin_page(10.0, 20.0);
        assert!(page.set_media_box(70.0, 60.5, -50.0, -40.000_000_4));
        assert!(page.set_rotation(-450));
        for [x0, y0, x1, y1] in [
            [0.0, 0.0, 0.0, 9.0],
            [0.0, 9.0, 9.0, 9.0],
            [0.0, 0.0, 0.000_000_1, 9.0],
            [f64::NAN, 0.0, 9.0, 9.0],
            [0.0, 0.0, f64::INFINITY, 9.0],
            [-f64::MAX, 0.0, f64::MAX, 9.0],
        ] {
            assert!(!page.set_media_box(x0, y0, x1, y1), "{x0} {y0} {x1} {y1}");
        }
        for degrees in [1, 45, -91, i64::MAX] {
            assert!(!page.set_rotation(degrees), "{degrees}");
        }
        builder.push_page(page);
        builder.add_page(10.0, 20.0, |_| {});
        let doc = crate::written_support::authored("a box and a turn", builder.finish());
        let pages = crate::pages::collect(&doc);
        let held: Vec<_> = pages
            .iter()
            .map(|page| {
                let held = page.media_box;
                ([held.x0, held.y0, held.x1, held.y1], page.rotation)
            })
            .collect();
        assert_eq!(
            held,
            [
                ([-50.0, -40.0, 70.0, 60.5], 270),
                ([0.0, 0.0, 10.0, 20.0], 0)
            ]
        );
    }

    /// **A page is of the units it is given** (14.11.2), which size it on paper and
    /// are written where they are not a point; what is no unit changes nothing,
    /// and a version with no such entry takes none.
    #[test]
    fn a_page_is_of_the_units_it_is_given() {
        let mut builder = DocumentBuilder::new();
        for unit in [2.0, 0.25, 1.0] {
            let mut page = builder.begin_page(10.0, 20.0);
            assert!(page.set_user_unit(unit));
            for none in [0.0, -2.0, f64::NAN, f64::INFINITY, 0.000_000_1] {
                assert!(!page.set_user_unit(none), "{none}");
            }
            builder.push_page(page);
        }
        let doc = crate::written_support::authored("pages of other units", builder.finish());
        let pages = crate::pages::collect(&doc);
        let read: Vec<_> = pages
            .iter()
            .map(|page| (page.user_unit, page.size()))
            .collect();
        assert_eq!(
            read,
            [(2.0, (20.0, 40.0)), (0.25, (2.5, 5.0)), (1.0, (10.0, 20.0))]
        );
        let states: Vec<_> = pages
            .iter()
            .map(|page| {
                let object = doc.get(page.reference).expect("a page");
                crate::pages::user_unit(&doc, object.as_dict().expect("a dictionary"))
            })
            .collect();
        assert_eq!(states, [Some(2.0), Some(0.25), None]);

        let before = DocumentBuilder::with_version(1, 5);
        assert!(!before.begin_page(10.0, 20.0).set_user_unit(2.0));
    }

    /// **Symbol and ZapfDingbats keep the encodings they are built with**: a
    /// code is the glyph Annex D.5 or D.6 gives it, at that glyph's published
    /// advance, where `WinAnsiEncoding` names letters neither font has; and a
    /// text face's codes are `WinAnsiEncoding`'s.
    #[test]
    fn a_symbolic_standard_font_keeps_its_own_encoding() {
        let mut builder = DocumentBuilder::new();
        for (resource, base_font) in [
            (&b"F0"[..], &b"Symbol"[..]),
            (b"F1", b"ZapfDingbats"),
            (b"F2", b"Helvetica"),
        ] {
            assert!(builder.add_base_font(resource, base_font));
        }
        builder.add_page(60.0, 60.0, |page| page.text(b"F0", 10.0, 5.0, 5.0, "a"));
        let doc = crate::written_support::authored("the standard fonts", builder.finish());
        let resources = crate::pages::collect(&doc)[0].resources.clone();
        let fonts = doc.resolve_key(&resources.expect("resources"), doc.intern(b"Font"));
        let font = |name: &[u8]| {
            let font = doc.resolve_key(fonts.as_dict().expect("fonts"), doc.intern(name));
            crate::font::read(&doc, font.as_dict().expect("a font"))
        };
        assert_eq!(font(b"F0").symbolic_glyph_name(0x61), Some("alpha"));
        assert_eq!(font(b"F0").width_of(0x61), (631.0, true));
        let dingbats = tinker_pdf_font::BuiltInEncoding::ZapfDingbats;
        for code in [0x21, 0x61, 0xFE] {
            let own = dingbats.glyph_name(code);
            assert!(own.is_some(), "{code:#x}");
            assert_eq!(font(b"F1").symbolic_glyph_name(u32::from(code)), own);
            assert!(font(b"F1").width_of(u32::from(code)).1, "{code:#x}");
        }
        assert_eq!(font(b"F2").glyph_name(0xE9), Some("eacute"));
    }

    /// **A page names what is registered after it is begun, where it is drawn
    /// with**: every kind of resource, each under the name it was registered
    /// under, a name the page already had meaning there what it did; and a
    /// page of another document is refused, nothing appended to it.
    #[test]
    fn a_page_is_drawn_on_with_what_was_registered_after_it_was_begun() {
        let mut builder = DocumentBuilder::new();
        assert!(builder.add_base_font(b"F0", b"Helvetica"));
        let mut page = builder.begin_page(60.0, 60.0);
        page.text(b"F0", 10.0, 5.0, 40.0, "before");

        let program: Arc<[u8]> = metric_font(1000, true).into();
        let font = builder.text_font(b"Metric", &program).expect("a font");
        assert!(builder.add_ext_gstate(
            b"Half",
            &ExtGState {
                fill_alpha: Some(0.5),
                ..ExtGState::default()
            }
        ));
        let mut drawn = Vec::new();
        let glyphs = [PlacedGlyph {
            glyph: Glyph { id: 2, text: "A" },
            x: 0.0,
            rise: 0.0,
        }];
        drawn.extend_from_slice(b"/Half gs ");
        assert!(builder.glyph_run(
            &mut drawn,
            &font,
            12.0,
            [1.0, 0.0, 0.0, 1.0, 5.0, 20.0],
            &glyphs
        ));

        let mut other = DocumentBuilder::new().begin_page(60.0, 60.0);
        assert!(!builder.draw_on(&mut other, &drawn));
        assert!(other.content.is_empty() && other.resources.fonts.is_empty());

        assert!(builder.draw_on(&mut page, &drawn));
        assert!(builder.draw_on(&mut page, b"0.5 g"));
        assert_eq!(page.resources.fonts.len(), 2, "each name once");
        builder.push_page(page);
        let doc = opened(builder);
        assert_eq!(
            name_of(&doc, &resource(&doc, b"Font", &font), b"Subtype").as_deref(),
            Some(&b"Type0"[..])
        );
        assert_eq!(
            number_of(&doc, &resource(&doc, b"ExtGState", b"Half"), b"ca"),
            Some(0.5)
        );
        assert!(content(&doc).contains("(\0\x02) Tj"), "{:?}", content(&doc));
    }

    /// The number a key holds.
    fn number_of(doc: &CosDocument, dict: &Dict, key: &[u8]) -> Option<f64> {
        doc.resolve_key(dict, doc.intern(key)).as_number()
    }

    /// **The font text calls share states its program's own figures** (9.8.1
    /// Table 120): the box, the angle and the heights `face_facts` reads, the
    /// flags of a serif italic face beside the symbolic one its codes need,
    /// and 0 for a stem a `glyf` face does not state. A font registered under
    /// a caller's name keeps the figures every such font is written with.
    #[test]
    fn a_text_fonts_descriptor_states_its_programs_figures() {
        let face = liberation("LiberationSerif-Italic.ttf");
        let facts = tinker_pdf_font::face_facts(&face).expect("a face");
        let descriptor_of = |text: bool| {
            let mut builder = DocumentBuilder::new();
            let program: Arc<[u8]> = face.clone().into();
            let font = if text {
                builder.text_font(b"LiberationSerif-Italic", &program)
            } else {
                builder
                    .add_cid_font(b"F0", b"LiberationSerif-Italic", &face)
                    .then(|| b"F0".to_vec())
            }
            .expect("a font");
            builder.add_page(60.0, 60.0, |page| {
                assert!(page.glyphs(&font, 12.0, 5.0, 20.0, &[Glyph { id: 36, text: "A" }]));
            });
            let doc = opened(builder);
            let font = resource(&doc, b"Font", &font);
            let descendants = doc.resolve_key(&font, doc.intern(b"DescendantFonts"));
            let descendant = doc.resolve(&descendants.as_array().expect("an array")[0]);
            let descriptor = doc.resolve_key(
                descendant.as_dict().expect("a font"),
                doc.intern(b"FontDescriptor"),
            );
            let descriptor = descriptor.as_dict().expect("a descriptor").clone();
            let number = |key: &[u8]| number_of(&doc, &descriptor, key);
            (
                number(b"Flags"),
                numbers(&doc, &descriptor, b"FontBBox"),
                number(b"ItalicAngle"),
                number(b"Ascent"),
                number(b"Descent"),
                number(b"CapHeight"),
                number(b"StemV"),
            )
        };
        let (flags, bbox, angle, ascent, descent, cap_height, stem) = descriptor_of(true);
        // Serif, symbolic, italic: bits 2, 3 and 7.
        assert_eq!(flags, Some(70.0));
        assert_eq!(bbox, facts.bbox.expect("a box").map(f64::round));
        assert_eq!(
            angle,
            facts.italic_angle.map(|a| (a * 100.0).round() / 100.0)
        );
        assert!(angle.is_some_and(|angle| angle < 0.0));
        assert_eq!(ascent, facts.ascent.map(f64::round));
        assert_eq!(descent, facts.descent.map(f64::round));
        assert!(descent.is_some_and(|descent| descent < 0.0));
        assert_eq!(cap_height, facts.cap_height.map(f64::round));
        assert_eq!(stem, Some(0.0));

        let (flags, bbox, ..) = descriptor_of(false);
        assert_eq!(flags, Some(4.0));
        assert_eq!(bbox, [-500.0, -300.0, 1500.0, 1000.0]);
    }

    /// **A glyph is read as the document will give it back**: the code it is
    /// shown by, the first text a run drew it with, nothing where a run
    /// decided it stands for none, and the width `/W` states; and content
    /// stated as a text is inside one span of it, a line break after it where
    /// it ends without white space.
    #[test]
    fn a_glyphs_reading_is_what_the_finished_document_states() {
        let mut builder = DocumentBuilder::new();
        assert!(builder.add_cid_font(b"C0", b"Metric", &metric_font(2000, true)));
        assert_eq!(
            builder.decide_glyph_text(b"C0", 2, "A").as_deref(),
            Some("A")
        );
        assert_eq!(builder.decide_glyph_text(b"C0", 3, "").as_deref(), Some(""));
        assert_eq!(
            builder.decide_glyph_text(b"C0", 3, "late").as_deref(),
            Some("")
        );
        let reading = |code: u8, text: &str, width: f64| GlyphReading {
            code: vec![0, code],
            text: text.to_owned(),
            width,
        };
        let glyph = |id: u16| Glyph { id, text: "" };
        assert_eq!(
            builder.glyph_readings(b"C0", &[glyph(2), glyph(3), glyph(1)]),
            Some(vec![
                reading(2, "A", 400.0),
                reading(3, "", 450.0),
                reading(1, "", 350.0)
            ])
        );
        assert_eq!(builder.glyph_readings(b"F9", &[glyph(2)]), None);

        let mut out = b"q\n".to_vec();
        builder.write_stated(&mut out, "5 (five)", b"0 g");
        builder.write_stated(&mut out, "", b"1 g\n");
        assert_eq!(
            String::from_utf8_lossy(&out),
            "q\n/Span <</ActualText (5 \\(five\\))>> BDC\n0 g\nEMC\n\
             /Span <</ActualText ()>> BDC\n1 g\nEMC\n"
        );
    }

    /// A composite font is `/Identity-H` over a CIDFontType2 with
    /// `/CIDToGIDMap /Identity`, which is the pair that makes an index
    /// addressable.
    ///
    /// Asserted against 9.7.4's published structure rather than against
    /// whatever this writer happens to emit: the Type0 font is the object a
    /// page names, the descendant is where the metrics and the descriptor
    /// live, and the encoding and the map are what turn a two-byte code into a
    /// glyph number.
    #[test]
    fn a_composite_font_is_identity_h_over_a_cid_font_with_an_identity_map() {
        let mut builder = DocumentBuilder::new();
        assert!(builder.add_cid_font(b"C0", b"Metric", &metric_font(1000, true)));
        builder.add_page(50.0, 50.0, |page| {
            assert!(page.glyphs(
                b"C0",
                12.0,
                5.0,
                20.0,
                &[Glyph { id: 2, text: "A" }, Glyph { id: 3, text: "B" }]
            ));
        });
        let doc = opened(builder);

        let font = resource(&doc, b"Font", b"C0");
        assert_eq!(
            name_of(&doc, &font, b"Subtype").as_deref(),
            Some(&b"Type0"[..])
        );
        assert_eq!(
            name_of(&doc, &font, b"Encoding").as_deref(),
            Some(&b"Identity-H"[..]),
            "the code is the CID"
        );

        let descendants = doc.resolve_key(&font, doc.intern(b"DescendantFonts"));
        let descendants = descendants.as_array().expect("an array").to_vec();
        assert_eq!(descendants.len(), 1, "9.7.6: exactly one descendant");
        let cid = doc.resolve(&descendants[0]);
        let cid = cid.as_dict().expect("the descendant font");
        assert_eq!(
            name_of(&doc, cid, b"Subtype").as_deref(),
            Some(&b"CIDFontType2"[..])
        );
        assert_eq!(
            name_of(&doc, cid, b"CIDToGIDMap").as_deref(),
            Some(&b"Identity"[..]),
            "and the CID is the glyph index"
        );
        assert_eq!(
            doc.resolve_key(cid, doc.intern(b"DW")).as_int(),
            Some(1000),
            "9.7.4.3's default, stated rather than left to be known"
        );

        // 9.7.3: an `/Identity-H` encoding over a descendant claiming some
        // other ordering is a font whose two halves disagree.
        let system = doc.resolve_key(cid, doc.intern(b"CIDSystemInfo"));
        let system = system.as_dict().expect("a CIDSystemInfo");
        let string = |key: &[u8]| -> Option<Vec<u8>> {
            doc.resolve_key(system, doc.intern(key))
                .as_string()
                .map(|s| s.bytes.to_vec())
        };
        assert_eq!(string(b"Registry").as_deref(), Some(&b"Adobe"[..]));
        assert_eq!(string(b"Ordering").as_deref(), Some(&b"Identity"[..]));
        assert_eq!(
            doc.resolve_key(system, doc.intern(b"Supplement")).as_int(),
            Some(0)
        );

        // The descriptor hangs off the descendant, not off the Type0 font, and
        // is symbolic: there is no `/Encoding` a code could be looked up in.
        let descriptor = doc.resolve_key(cid, doc.intern(b"FontDescriptor"));
        let descriptor = descriptor.as_dict().expect("a descriptor");
        assert_eq!(
            doc.resolve_key(descriptor, doc.intern(b"Flags")).as_int(),
            Some(4)
        );
        assert!(
            descriptor.get_ref(doc.intern(b"FontFile2")).is_some(),
            "and the program is embedded"
        );
        assert!(
            !font.contains_key(doc.intern(b"FontDescriptor")),
            "the Type0 font carries no descriptor of its own"
        );

        // Two bytes a glyph, big-endian, as a hex string.
        assert!(
            content(&doc).contains("<00020003> Tj"),
            "the string is the glyph indices: {}",
            content(&doc)
        );
    }

    /// `/W` is the font's own `hmtx`, scaled into PDF's thousandths, run
    /// together where the glyph ids are consecutive.
    ///
    /// The units per em is 2048, so every number here is wrong by a factor of
    /// two if the scaling was skipped — which is the shape of defect that
    /// renders at the right glyphs and the wrong positions, and which nothing
    /// that only checks "the text drew" can see.
    #[test]
    fn the_width_array_is_the_fonts_own_hmtx_scaled_and_run_together() {
        let mut builder = DocumentBuilder::new();
        assert!(builder.add_cid_font(b"C0", b"Metric", &metric_font(2048, true)));
        builder.add_page(50.0, 50.0, |page| {
            // 1, 2 and 3 are consecutive; leaving 0 undrawn is what makes the
            // first run start at 1 rather than at zero.
            assert!(page.glyphs(
                b"C0",
                12.0,
                5.0,
                20.0,
                &[
                    Glyph { id: 1, text: "" },
                    Glyph { id: 2, text: "A" },
                    Glyph { id: 3, text: "B" },
                ]
            ));
        });
        let doc = opened(builder);

        let font = resource(&doc, b"Font", b"C0");
        let descendants = doc.resolve_key(&font, doc.intern(b"DescendantFonts"));
        let descendants = descendants.as_array().expect("an array").to_vec();
        let cid = doc.resolve(&descendants[0]);
        let cid = cid.as_dict().expect("the descendant font");

        let widths = doc.resolve_key(cid, doc.intern(b"W"));
        let widths = widths.as_array().expect("a /W array").to_vec();
        assert_eq!(widths.len(), 2, "one run: a first CID and its widths");
        assert_eq!(doc.resolve(&widths[0]).as_int(), Some(1));
        let run: Vec<f64> = doc
            .resolve(&widths[1])
            .as_array()
            .map(|v| {
                v.iter()
                    .filter_map(|o| doc.resolve(o).as_number())
                    .collect()
            })
            .unwrap_or_default();
        // 700, 800 and 900 font units at 2048 per em.
        assert_eq!(run, vec![342.0, 391.0, 439.0]);
    }

    /// Glyphs that are not consecutive are separate runs, which is the other
    /// half of Table 116's `c [w...]` form.
    #[test]
    fn a_gap_in_the_glyphs_drawn_starts_a_new_width_run() {
        let mut builder = DocumentBuilder::new();
        assert!(builder.add_cid_font(b"C0", b"Metric", &metric_font(1000, true)));
        builder.add_page(50.0, 50.0, |page| {
            assert!(page.glyphs(
                b"C0",
                12.0,
                5.0,
                20.0,
                &[Glyph { id: 1, text: "a" }, Glyph { id: 3, text: "b" }]
            ));
        });
        let doc = opened(builder);

        let font = resource(&doc, b"Font", b"C0");
        let descendants = doc.resolve_key(&font, doc.intern(b"DescendantFonts"));
        let descendants = descendants.as_array().expect("an array").to_vec();
        let cid = doc.resolve(&descendants[0]);
        let cid = cid.as_dict().expect("the descendant font");
        let widths = doc.resolve_key(cid, doc.intern(b"W"));
        let widths = widths.as_array().expect("a /W array").to_vec();

        assert_eq!(widths.len(), 4, "two runs: {widths:?}");
        assert_eq!(doc.resolve(&widths[0]).as_int(), Some(1));
        assert_eq!(doc.resolve(&widths[2]).as_int(), Some(3));
        let run = |index: usize| -> Vec<f64> {
            doc.resolve(&widths[index])
                .as_array()
                .map(|v| {
                    v.iter()
                        .filter_map(|o| doc.resolve(o).as_number())
                        .collect()
                })
                .unwrap_or_default()
        };
        assert_eq!(run(1), vec![700.0]);
        assert_eq!(run(3), vec![900.0]);
    }

    /// A font that states no advances gets no `/W` at all, and `/DW` says what
    /// happens instead.
    ///
    /// The alternative is a width array of invented numbers presented as the
    /// font's, which is what the simple-font path has to do because 9.6.6.4
    /// leaves it no choice and what a composite font is not forced into.
    #[test]
    fn a_font_that_states_no_advances_gets_no_width_array() {
        let mut builder = DocumentBuilder::new();
        assert!(builder.add_cid_font(b"C0", b"Bare", &metric_font(1000, false)));
        builder.add_page(50.0, 50.0, |page| {
            assert!(page.glyphs(b"C0", 12.0, 5.0, 20.0, &[Glyph { id: 2, text: "A" }]));
        });
        let doc = opened(builder);

        let font = resource(&doc, b"Font", b"C0");
        let descendants = doc.resolve_key(&font, doc.intern(b"DescendantFonts"));
        let descendants = descendants.as_array().expect("an array").to_vec();
        let cid = doc.resolve(&descendants[0]);
        let cid = cid.as_dict().expect("the descendant font");
        assert!(
            !cid.contains_key(doc.intern(b"W")),
            "no widths were stated, so none are claimed"
        );
        assert_eq!(doc.resolve_key(cid, doc.intern(b"DW")).as_int(), Some(1000));
    }

    /// **What a font says of its codes before it is written is what a reader of it
    /// finds**: the code of each glyph and how far it moves a pen, in a face whose
    /// units are not thousandths of an em and in one that states no advances.
    #[test]
    fn a_fonts_codes_are_told_before_it_is_written() {
        for face in [
            metric_font(1000, true),
            metric_font(2048, true),
            metric_font(1000, false),
        ] {
            let mut builder = DocumentBuilder::new();
            assert!(builder.add_cid_font(b"C0", b"Metric", &face));
            let glyphs = [Glyph { id: 2, text: "B" }, Glyph { id: 1, text: "A" }];
            assert_eq!(builder.glyph_readings(b"C1", &glyphs), None);
            let told = builder.glyph_readings(b"C0", &glyphs).expect("its codes");
            let told: Vec<(u32, f64)> = told
                .iter()
                .map(|told| {
                    (
                        told.code
                            .iter()
                            .fold(0, |code, byte| code << 8 | u32::from(*byte)),
                        told.width,
                    )
                })
                .collect();
            builder.add_page(50.0, 50.0, |page| {
                assert!(page.glyphs(b"C0", 12.0, 5.0, 20.0, &glyphs));
            });
            let doc = opened(builder);
            let font = crate::font::read(&doc, &resource(&doc, b"Font", b"C0"));
            let read = ["B", "A"].map(|text| {
                let code = font.to_unicode_codes(16).into_iter();
                let mut code = code.filter(|code| font.text_of(*code) == text);
                let code = code.next().expect("a code for it");
                (code, font.width_of(code).0)
            });
            assert_eq!(told, read);
        }
    }

    /// One glyph drawn twice with different text maps to the **first** text,
    /// and the choice is a choice rather than an accident.
    ///
    /// `/ToUnicode` maps a code to one string, so a glyph a caller draws once
    /// as "fi" and later as "fl" has to lose one of them -- there is no
    /// spelling of the CMap that says "either". What must not happen is that
    /// *which* one survives depends on the order the page happened to draw
    /// them in, because then the same document built from the same glyphs in a
    /// different order extracts as different text, and the thirteenth
    /// determinism fingerprint is a hash of exactly that.
    ///
    /// This test exists because the injection matrix said it had to. Reversing
    /// the rule to last-wins was caught by nothing that asserts anything about
    /// `/ToUnicode`: the only test that failed was the kitchen-sink form
    /// fixture, and it failed on `the form has resources`, three constructs
    /// away from the mapping. That is a survivor wearing a passing suite --
    /// milestone 2's duplicate-attribute pair, milestone 3's case fold and
    /// milestone 4's cache halves, arrived at from a fourth direction.
    #[test]
    fn a_glyph_drawn_twice_with_different_text_keeps_the_first() {
        let mut builder = DocumentBuilder::new();
        assert!(builder.add_cid_font(b"C0", b"Metric", &metric_font(1000, true)));
        builder.add_page(50.0, 50.0, |page| {
            assert!(page.glyphs(
                b"C0",
                12.0,
                5.0,
                20.0,
                &[
                    Glyph { id: 7, text: "fi" },
                    Glyph { id: 8, text: "x" },
                    // The same glyph again, standing for something else.
                    Glyph { id: 7, text: "fl" },
                ]
            ));
        });
        let doc = opened(builder);

        let font = resource(&doc, b"Font", b"C0");
        let stream = font
            .get_ref(doc.intern(b"ToUnicode"))
            .expect("a /ToUnicode stream");
        let cmap = doc.stream_decoded(stream).expect("it decodes");
        let text = String::from_utf8_lossy(&cmap).into_owned();

        assert!(
            text.contains("<0007> <00660069>"),
            "glyph 7 keeps the first text it was drawn with: {text}"
        );
        assert!(
            !text.contains("<0007> <0066006c>") && !text.contains("<0007> <0066006C>"),
            "and does not take the last: {text}"
        );
        // Two codes, not three: the repeat is the same glyph.
        assert!(text.contains("2 beginbfchar"), "{text}");
    }

    /// **`text_pieces` writes its pieces as one text object**, moving from
    /// one to the next with `Td` and changing font with `Tf` inside it, and
    /// records each piece as the single-piece writers do.
    ///
    /// One object is the point: the end of a text object puts a reader's pen
    /// down, and a line resumes after it only near where the last glyph
    /// ended, so a glyph drawn back over the one before it — a mark on its
    /// letter — and the glyph after it, in two objects, read as two lines
    /// once the spacing between them passed half an em. `Td` moves from the
    /// last `Td`, so each move is the difference between two pieces'
    /// positions; a composite piece is drawn at a word spacing of zero, and
    /// so is a simple font's whose code 32 is a character, not a word space
    /// ([`PieceText::UnspacedCodes`]: a `/Differences` font from 32, whose
    /// code 32 9.3.3 would move by `Tw` all the same), the other simple ones
    /// at the caller's, `Tw` written again for the piece after it. A word
    /// spacing that is a zero already is written as given, its sign and all.
    ///
    /// A piece in a font that is not composite is left out alone, as
    /// [`PageBuilder::glyphs`] refuses its run, and the rest are drawn where
    /// they were put; a number a content stream cannot carry writes nothing.
    #[test]
    fn text_pieces_are_one_text_object_moved_between_with_td() {
        let mut builder = DocumentBuilder::new();
        builder.add_base_font(b"F0", b"Helvetica");
        assert!(builder.add_cid_font(b"C0", b"Metric", &metric_font(1000, true)));
        assert!(builder.add_named_font(
            b"Bx0",
            b"Helvetica",
            32,
            &["alpha", "lambda"],
            &[600, 500]
        ));
        builder.add_page(200.0, 200.0, |page| {
            assert!(page.text_pieces(
                12.0,
                100.0,
                (0.5, 2.0),
                &[
                    TextPiece {
                        font: b"F0",
                        x: 10.0,
                        text: PieceText::Codes {
                            codes: b"a(",
                            characters: "a(",
                        },
                    },
                    TextPiece {
                        font: b"C0",
                        x: 9.5,
                        text: PieceText::Glyphs(&[Glyph {
                            id: 2,
                            text: "\u{301}",
                        }]),
                    },
                    TextPiece {
                        font: b"F0",
                        x: 20.0,
                        text: PieceText::Codes {
                            codes: b"b c",
                            characters: "b c",
                        },
                    },
                    TextPiece {
                        font: b"Bx0",
                        x: 30.0,
                        text: PieceText::UnspacedCodes {
                            codes: b" !",
                            characters: "\u{3B1}\u{3BB}",
                        },
                    },
                    TextPiece {
                        font: b"F0",
                        x: 40.0,
                        text: PieceText::Codes {
                            codes: b"h",
                            characters: "h",
                        },
                    },
                ]
            ));
            assert!(page.text_pieces(
                12.0,
                40.0,
                (0.0, -0.0),
                &[
                    TextPiece {
                        font: b"Bx0",
                        x: 10.0,
                        text: PieceText::UnspacedCodes {
                            codes: b" ",
                            characters: "\u{3B1}",
                        },
                    },
                    TextPiece {
                        font: b"F0",
                        x: 20.0,
                        text: PieceText::Codes {
                            codes: b"i",
                            characters: "i",
                        },
                    },
                ]
            ));
            assert!(!page.text_pieces(
                12.0,
                80.0,
                (0.0, 0.0),
                &[
                    TextPiece {
                        font: b"F0",
                        x: 10.0,
                        text: PieceText::Codes {
                            codes: b"d",
                            characters: "d",
                        },
                    },
                    TextPiece {
                        font: b"F0",
                        x: 20.0,
                        text: PieceText::Glyphs(&[Glyph { id: 3, text: "e" }]),
                    },
                ]
            ));
            let one = [TextPiece {
                font: b"F0",
                x: 10.0,
                text: PieceText::Codes {
                    codes: b"f",
                    characters: "f",
                },
            }];
            assert!(!page.text_pieces(f64::NAN, 60.0, (0.0, 0.0), &one));
            assert!(!page.text_pieces(12.0, 60.0, (f64::INFINITY, 0.0), &one));
            assert!(!page.text_pieces(12.0, 60.0, (0.0, 0.0), &[]));
            // Two finite positions whose difference is not finite: the move
            // between them would be written `inf 0 Td`.
            let far = |x: f64| TextPiece {
                font: b"F0",
                x,
                text: PieceText::Codes {
                    codes: b"g",
                    characters: "g",
                },
            };
            assert!(!page.text_pieces(12.0, 60.0, (0.0, 0.0), &[far(-1.0e308), far(1.0e308)]));
        });
        let doc = opened(builder);
        let content = content(&doc);
        assert!(
            content.contains(
                "BT /F0 12 Tf 0.5 Tc 2 Tw 10 100 Td (a\\() Tj /C0 12 Tf 0 Tw -0.5 0 Td <0002> Tj \
                 /F0 12 Tf 2 Tw 10.5 0 Td (b c) Tj /Bx0 12 Tf 0 Tw 10 0 Td ( !) Tj \
                 /F0 12 Tf 2 Tw 10 0 Td (h) Tj ET\n"
            ),
            "the pieces are not one text object, or the code-32 letter takes `Tw`: {content}"
        );
        assert!(
            content
                .contains("BT /Bx0 12 Tf 0 Tc -0 Tw 10 40 Td ( ) Tj /F0 12 Tf 10 0 Td (i) Tj ET\n"),
            "a word spacing of zero was not written as given: {content}"
        );
        assert!(
            content.contains("BT /F0 12 Tf 0 Tc 0 Tw 10 80 Td (d) Tj ET\n"),
            "the piece in a simple font was not drawn beside the one left out: {content}"
        );
        assert_eq!(
            content.matches("BT").count(),
            3,
            "a refused call wrote something: {content}"
        );

        let font = resource(&doc, b"Font", b"C0");
        let stream = font
            .get_ref(doc.intern(b"ToUnicode"))
            .expect("a /ToUnicode stream");
        let cmap = doc.stream_decoded(stream).expect("it decodes");
        let text = String::from_utf8_lossy(&cmap).into_owned();
        assert!(
            text.contains("<0002> <0301>"),
            "the composite piece's glyph was not recorded: {text}"
        );
        assert!(
            !text.contains("<0003>"),
            "the piece left out was recorded: {text}"
        );
    }

    /// A colour face's codes: 0 to 31, then 33 to 255, and none past them —
    /// 32 never, which 9.3.3 word-spaces in a simple font.
    #[test]
    fn colour_codes_pass_over_32_and_stop_at_255() {
        let codes: Vec<u8> = (0..COLOUR_CODES).filter_map(colour_code).collect();
        assert_eq!(codes.len(), 255);
        assert_eq!(codes[..32], (0..32).collect::<Vec<u8>>()[..]);
        assert_eq!(codes[32..], (33..=255).collect::<Vec<u8>>()[..]);
        assert!(!codes.contains(&32));
        assert_eq!(colour_code(COLOUR_CODES), None);
        assert_eq!(colour_code(usize::MAX), None);
    }

    /// The `/ToUnicode` of a simple font's one-byte codes says so in its
    /// codespace and its codes, and the two-byte one a composite font takes
    /// is the same text it always was.
    #[test]
    fn a_one_byte_to_unicode_cmap_states_a_one_byte_codespace() {
        let mapping: BTreeMap<u16, String> = BTreeMap::from([
            (0, "A".to_string()),
            (33, "fi".to_string()),
            (7, String::new()),
        ]);
        let one =
            String::from_utf8(to_unicode_cmap_in(&mapping, 1).expect("a CMap")).expect("text");
        assert!(
            one.contains("1 begincodespacerange\n<00> <FF>\nendcodespacerange\n"),
            "{one}"
        );
        assert!(
            one.contains("2 beginbfchar\n<00> <0041>\n<21> <00660069>\nendbfchar\n"),
            "{one}"
        );
        let two = String::from_utf8(to_unicode_cmap(&mapping).expect("a CMap")).expect("text");
        assert_eq!(
            two,
            "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n\
             /CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n\
             /CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n\
             1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n\
             2 beginbfchar\n<0000> <0041>\n<0021> <00660069>\nendbfchar\n\
             endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n"
        );
        assert_eq!(to_unicode_cmap_in(&BTreeMap::new(), 1), None);
    }

    /// A `/ToUnicode` over an encoding of codes of one byte and of two
    /// declares both codespaces and writes each code in its own width, no
    /// section of it longer than a CMap's may be.
    #[test]
    fn a_to_unicode_cmap_over_mixed_widths_writes_each_code_in_its_own() {
        let range = |bytes, low, high| CodespaceRange { bytes, low, high };
        let codespaces = [range(1, 0, 0x80), range(2, 0x8140, 0x9FFC)];
        let entries = [(0x41, 1, "A"), (0x42, 1, ""), (0x8140, 2, "\u{1F600}")];
        let cmap = to_unicode_cmap_over(&codespaces, entries.into_iter()).expect("a CMap");
        let cmap = String::from_utf8(cmap).expect("text");
        assert!(
            cmap.contains(
                "2 begincodespacerange\n<00> <80>\n<8140> <9FFC>\nendcodespacerange\n\
                 2 beginbfchar\n<41> <0041>\n<8140> <D83DDE00>\nendbfchar\n"
            ),
            "{cmap}"
        );

        let ranges: Vec<_> = (0..101).map(|low| range(2, low, low)).collect();
        let codes = (0..101).map(|code| (code, 2, "a"));
        let cmap = to_unicode_cmap_over(&ranges, codes).expect("a CMap");
        let cmap = String::from_utf8(cmap).expect("text");
        for section in [
            "\n100 begincodespacerange\n",
            "\n1 begincodespacerange\n<0064> <0064>\n",
            "\n100 beginbfchar\n",
            "\n1 beginbfchar\n<0064> <0061>\n",
        ] {
            assert!(cmap.contains(section), "{section:?} in {cmap}");
        }
    }

    /// The codes of a font under a registered CMap are its codespaces':
    /// UTF-16BE's one unit or two, Shift-JIS's one byte or two.
    #[test]
    fn a_to_unicode_cmap_states_the_codespaces_of_the_fonts_codes() {
        for (name, mapping, codespaces, codes) in [
            (
                b"UniGB-UTF16-H".as_slice(),
                [(0x4E2D, 2, "\u{4E2D}"), (0xD840_DC0B, 4, "\u{2000B}")].as_slice(),
                "<0000> <D7FF>\n<E000> <FFFF>\n<D800DC00> <DBFFDFFF>\n",
                "2 beginbfchar\n<4E2D> <4E2D>\n<D840DC0B> <D840DC0B>\nendbfchar\n",
            ),
            (
                b"90ms-RKSJ-H",
                &[(0x41, 1, "A"), (0x93FA, 2, "\u{65E5}"), (0x967B, 2, "")],
                "<00> <80>\n",
                "2 beginbfchar\n<41> <0041>\n<93FA> <65E5>\nendbfchar\n",
            ),
        ] {
            let of = tinker_pdf_font::cmap::CMap::predefined(name).expect("registered");
            let cmap = to_unicode_cmap_over(&of.codespaces(), mapping.iter().copied());
            let cmap = cmap.expect("a CMap");
            let text = String::from_utf8_lossy(&cmap);
            assert!(text.contains(codespaces), "{codespaces} in {text}");
            assert!(text.contains(codes), "{codes} in {text}");

            let read = tinker_pdf_font::cmap::parse(&cmap);
            for &(code, bytes, says) in mapping {
                let shown = &u32::to_be_bytes(code)[4 - usize::from(bytes)..];
                assert_eq!(read.decode_codes(shown), [(code, bytes)]);
                let says = Some(says.to_owned()).filter(|says| !says.is_empty());
                assert_eq!(read.to_unicode_string(code), says);
            }
        }
    }

    /// `/ToUnicode` takes many glyphs to one character **and** one glyph to
    /// several, which is the mapping a simple font's `/Encoding` cannot hold.
    #[test]
    fn to_unicode_maps_many_glyphs_to_one_character_and_one_glyph_to_many() {
        let mut builder = DocumentBuilder::new();
        assert!(builder.add_cid_font(b"C0", b"Metric", &metric_font(1000, true)));
        builder.add_page(50.0, 50.0, |page| {
            assert!(page.glyphs(
                b"C0",
                12.0,
                5.0,
                20.0,
                &[
                    // Two glyphs, one character: an alternate or a positional
                    // form, which is ordinary in every script that has one.
                    Glyph { id: 1, text: "f" },
                    Glyph { id: 2, text: "f" },
                    // One glyph, three characters: a ligature.
                    Glyph { id: 3, text: "ffi" },
                ]
            ));
        });
        let doc = opened(builder);

        let font = resource(&doc, b"Font", b"C0");
        let stream = font
            .get_ref(doc.intern(b"ToUnicode"))
            .expect("a /ToUnicode stream");
        let cmap = doc.stream_decoded(stream).expect("it decodes");
        let text = String::from_utf8_lossy(&cmap).into_owned();

        assert!(text.contains("/CMapType 2"), "{text}");
        assert!(
            text.contains("<0000> <FFFF>"),
            "the codespace is two bytes wide: {text}"
        );
        assert!(text.contains("3 beginbfchar"), "{text}");
        assert!(text.contains("<0001> <0066>"), "glyph 1 is f: {text}");
        assert!(
            text.contains("<0002> <0066>"),
            "and so is glyph 2, which is the many-to-one half: {text}"
        );
        assert!(
            text.contains("<0003> <006600660069>"),
            "glyph 3 is the three characters of a ligature: {text}"
        );
    }

    /// A glyph that stands for nothing gets no entry, and a font whose glyphs
    /// all stand for nothing gets no `/ToUnicode` at all.
    ///
    /// 9.10.3's grammar has no zero-entry `beginbfchar`, so an empty CMap is
    /// not merely useless — a reader that finds one stops looking for another
    /// answer, which is worse than finding none.
    #[test]
    fn a_font_whose_glyphs_stand_for_nothing_carries_no_to_unicode() {
        let mut builder = DocumentBuilder::new();
        assert!(builder.add_cid_font(b"C0", b"Metric", &metric_font(1000, true)));
        assert!(builder.add_cid_font(b"C1", b"Metric", &metric_font(1000, true)));
        builder.add_page(50.0, 50.0, |page| {
            assert!(page.glyphs(b"C0", 12.0, 5.0, 20.0, &[Glyph { id: 2, text: "" }]));
            assert!(page.glyphs(
                b"C1",
                12.0,
                5.0,
                8.0,
                &[Glyph { id: 1, text: "" }, Glyph { id: 2, text: "A" }]
            ));
        });
        let doc = opened(builder);

        let silent = resource(&doc, b"Font", b"C0");
        assert!(
            !silent.contains_key(doc.intern(b"ToUnicode")),
            "nothing to say, so nothing said"
        );

        let partial = resource(&doc, b"Font", b"C1");
        let stream = partial
            .get_ref(doc.intern(b"ToUnicode"))
            .expect("a /ToUnicode stream");
        let text =
            String::from_utf8_lossy(&doc.stream_decoded(stream).expect("it decodes")).into_owned();
        assert!(text.contains("1 beginbfchar"), "one entry, not two: {text}");
        assert!(text.contains("<0002> <0041>"), "{text}");
        assert!(!text.contains("<0001>"), "{text}");
    }

    /// The first non-empty text a glyph is drawn with stands, however many
    /// times and on however many pages it is drawn afterwards.
    ///
    /// `/ToUnicode` is one function from code to text, so a glyph drawn twice
    /// with two meanings has to resolve to one of them — and the answer has to
    /// be the same every time the document is written (ruling 4).
    #[test]
    fn the_first_non_empty_text_a_glyph_stands_for_wins() {
        let mut builder = DocumentBuilder::new();
        assert!(builder.add_cid_font(b"C0", b"Metric", &metric_font(1000, true)));
        builder.add_page(50.0, 50.0, |page| {
            assert!(page.glyphs(b"C0", 12.0, 5.0, 20.0, &[Glyph { id: 2, text: "" }]));
            assert!(page.glyphs(b"C0", 12.0, 5.0, 8.0, &[Glyph { id: 2, text: "A" }]));
        });
        builder.add_page(50.0, 50.0, |page| {
            assert!(page.glyphs(b"C0", 12.0, 5.0, 20.0, &[Glyph { id: 2, text: "Z" }]));
        });
        let doc = opened(builder);

        let font = resource(&doc, b"Font", b"C0");
        let stream = font
            .get_ref(doc.intern(b"ToUnicode"))
            .expect("a /ToUnicode stream");
        let text =
            String::from_utf8_lossy(&doc.stream_decoded(stream).expect("it decodes")).into_owned();
        assert!(
            text.contains("<0002> <0041>") && !text.contains("<005A>"),
            "the empty text does not win and the later one does not either: {text}"
        );
    }

    /// Naming a resource the page does not carry writes **nothing**, rather
    /// than an operator pointing at a name the `/Resources` has no entry for.
    #[test]
    fn naming_a_resource_the_page_does_not_carry_writes_nothing() {
        let mut builder = DocumentBuilder::new();
        builder.add_base_font(b"F0", b"Helvetica");
        builder.add_page(10.0, 10.0, |page| {
            assert!(!page.set_ext_gstate(b"GS0"));
            assert!(!page.form(b"Fm0"));
            assert!(!page.shading(b"Sh0"));
            assert!(!page.set_fill_pattern(b"P0"));
            assert!(!page.set_stroke_pattern(b"P0"));
            // A simple font is not a composite one, and writing two-byte codes
            // into it would address the wrong glyphs at the wrong widths and
            // read as a font problem rather than an encoding one.
            assert!(!page.glyphs(b"F0", 12.0, 1.0, 1.0, &[Glyph { id: 2, text: "A" }]));
            assert!(!page.glyphs(b"C0", 12.0, 1.0, 1.0, &[Glyph { id: 2, text: "A" }]));
        });
        let doc = opened(builder);

        let text = content(&doc);
        assert!(text.trim().is_empty(), "nothing was written: {text:?}");
    }

    /// A page carries only the resource kinds it was given.
    ///
    /// 7.8.3 makes every sub-dictionary optional, and an empty `/Shading`
    /// beside an empty `/Pattern` on every page of a document that uses
    /// neither is noise a reader has to walk.
    #[test]
    fn a_page_carries_only_the_resource_kinds_it_was_given() {
        let mut builder = DocumentBuilder::new();
        builder.add_page(10.0, 10.0, |_| {});
        let doc = opened(builder);
        let pages = crate::pages::collect(&doc);
        let resources = pages[0].resources.as_ref().expect("a resources dictionary");
        for key in [
            &b"Font"[..],
            b"XObject",
            b"ExtGState",
            b"Shading",
            b"Pattern",
        ] {
            assert!(
                !resources.contains_key(doc.intern(key)),
                "/{} on a page that named none",
                String::from_utf8_lossy(key)
            );
        }
    }

    /// Nothing this milestone writes declares a `/Filter`, so `maybe_compress`
    /// still owns every one of them.
    ///
    /// That is the contract `ImageData::Compressed` depends on, stated from the
    /// other side: the rule is "a `/Filter` key means hands off", and a new
    /// stream kind that declared one to keep its bytes would be a second rule.
    /// A form, a pattern cell and a `/ToUnicode` CMap are all ordinary streams
    /// and all compress when the writer is asked to compress.
    #[test]
    fn the_new_streams_declare_no_filter_and_the_writer_compresses_them() {
        let mut builder = DocumentBuilder::new();
        assert!(builder.add_cid_font(b"C0", b"Metric", &metric_font(1000, true)));
        assert!(builder.add_form(
            b"Fm0",
            &FormXObject {
                bbox: [0.0, 0.0, 10.0, 10.0],
                matrix: None,
                group: None,
                content: &vec![b' '; 4096],
            }
        ));
        assert!(builder.add_tiling_pattern(
            b"P0",
            &TilingPattern {
                bbox: [0.0, 0.0, 4.0, 4.0],
                x_step: 4.0,
                y_step: 4.0,
                matrix: None,
                tiling_type: TilingType::ConstantSpacing,
                content: &vec![b' '; 4096],
            }
        ));
        builder.add_page(10.0, 10.0, |page| {
            assert!(page.form(b"Fm0"));
            assert!(page.glyphs(b"C0", 12.0, 1.0, 1.0, &[Glyph { id: 2, text: "A" }]));
        });

        let plain = crate::written_support::authored(
            "the new streams declare no filter and the writer compresses them",
            builder.finish(),
        );
        for (kind, name) in [(&b"XObject"[..], &b"Fm0"[..]), (b"Pattern", b"P0")] {
            let dict = resource(&plain, kind, name);
            assert!(
                !dict.contains_key(Name::FILTER),
                "{} declares a filter of its own",
                String::from_utf8_lossy(name)
            );
        }
        let font = resource(&plain, b"Font", b"C0");
        let stream = font
            .get_ref(plain.intern(b"ToUnicode"))
            .expect("a /ToUnicode stream");
        let cmap = plain
            .get(stream)
            .ok()
            .and_then(|o| o.as_dict().cloned())
            .expect("a stream dictionary");
        assert!(!cmap.contains_key(Name::FILTER));

        // And with compression asked for, the same document's streams come out
        // deflated -- which they could not if any of them had claimed a filter.
        let editor = crate::DocumentEditor::new(std::sync::Arc::new(plain));
        let packed = editor.save(&crate::WriteOptions {
            mode: crate::WriteMode::Rewrite,
            compress: true,
            ..crate::WriteOptions::default()
        });
        crate::written_support::authored("the new streams declare no filter and the writer compresses them, rewritten compressed", &packed);
        let reopened = CosDocument::open(packed).expect("it reopens");
        let form = resource(&reopened, b"XObject", b"Fm0");
        assert!(
            form.contains_key(Name::FILTER),
            "the writer compressed the form's content stream"
        );
    }
}

#[cfg(test)]
mod tint_tests {
    //! `/Separation` and `/DeviceN` on write (8.6.6.4, 8.6.6.5): what the
    //! builder puts in the file and what it refuses. What the file *draws* is
    //! `crates/tinker-pdf/tests/writer_tints.rs`, which has a renderer.

    use super::*;
    use crate::CosDocument;

    fn opened(builder: DocumentBuilder) -> CosDocument {
        crate::written_support::authored("a built document", builder.finish())
    }

    /// The colour space registered under `name` on the first page, resolved.
    fn space(doc: &CosDocument, name: &[u8]) -> Vec<Object> {
        let pages = crate::pages::collect(doc);
        let page = pages.first().expect("a page");
        let resources = page.resources.as_ref().expect("resources");
        let table = doc.resolve_key(resources, doc.intern(b"ColorSpace"));
        let entry = table
            .as_dict()
            .and_then(|t| t.get(doc.intern(name)))
            .cloned()
            .expect("the space is registered");
        assert!(
            entry.as_objref().is_some(),
            "the space is one indirect object every page shares"
        );
        doc.resolve(&entry)
            .as_array()
            .map(<[Object]>::to_vec)
            .expect("a colour space array")
    }

    fn name(doc: &CosDocument, object: &Object) -> Vec<u8> {
        doc.resolve(object)
            .as_name()
            .and_then(|n| doc.name_bytes(n))
            .map(|b| b.to_vec())
            .expect("a name")
    }

    fn content(doc: &CosDocument) -> String {
        let pages = crate::pages::collect(doc);
        let bytes = crate::pages::content_bytes(doc, pages.first().expect("a page"));
        String::from_utf8_lossy(&bytes).into_owned()
    }

    fn ramp(c1: [f64; 3]) -> Function {
        Function::Exponential {
            domain: [0.0, 1.0],
            c0: vec![1.0, 1.0, 1.0],
            c1: c1.to_vec(),
            n: 1.0,
        }
    }

    /// Two inks into RGB: `R = 1 - a`, `G = 1 - b`, `B = 1 - (a + b) / 2`.
    fn two_inks() -> Function {
        use CalculatorOp::{Number as N, Operator as Op};
        Function::Calculator {
            domain: vec![[0.0, 1.0], [0.0, 1.0]],
            range: vec![[0.0, 1.0], [0.0, 1.0], [0.0, 1.0]],
            program: vec![
                N(1.0),
                Op("index"),
                N(1.0),
                Op("exch"),
                Op("sub"),
                N(1.0),
                Op("index"),
                N(1.0),
                Op("exch"),
                Op("sub"),
                N(3.0),
                Op("index"),
                N(3.0),
                Op("index"),
                Op("add"),
                N(0.5),
                Op("mul"),
                N(1.0),
                Op("exch"),
                Op("sub"),
                N(5.0),
                N(3.0),
                Op("roll"),
                Op("pop"),
                Op("pop"),
            ],
        }
    }

    /// 8.6.6.4: `[/Separation /name /Alternate tint]`, the transform its own
    /// object, and `scn` with exactly one operand whatever the caller passed.
    #[test]
    fn a_separation_is_its_colorant_its_alternate_and_its_transform() {
        let mut builder = DocumentBuilder::new();
        assert!(builder.add_separation_color_space(
            b"CS0",
            b"PANTONE 300 C",
            DeviceSpace::Rgb,
            &ramp([0.0, 0.37, 0.72]),
        ));
        builder.add_page(20.0, 20.0, |page| {
            assert!(page.set_fill_tint(b"CS0", &[0.5, 0.9]));
            assert!(page.set_stroke_tint(b"CS0", &[]));
        });
        let doc = opened(builder);

        let array = space(&doc, b"CS0");
        assert_eq!(array.len(), 4);
        assert_eq!(name(&doc, &array[0]), b"Separation");
        assert_eq!(name(&doc, &array[1]), b"PANTONE 300 C");
        assert_eq!(name(&doc, &array[2]), b"DeviceRGB");
        let function = doc.resolve(&array[3]);
        let function = function.as_dict().expect("a type 2 dictionary");
        assert_eq!(function.get_int(doc.intern(b"FunctionType")), Some(2));

        let text = content(&doc);
        assert!(
            text.contains("/CS0 cs\n0.5 scn"),
            "one tint, the first: {text}"
        );
        assert!(
            text.contains("/CS0 CS\n0 SCN"),
            "a missing tint is no ink: {text}"
        );
    }

    /// 8.6.6.5: `[/DeviceN [/a /b] /Alternate tint]`, a type 4 stream whose
    /// program is the caller's, and two operands to `scn`.
    #[test]
    fn a_device_n_is_its_colorants_and_a_calculator_stream() {
        let mut builder = DocumentBuilder::new();
        assert!(builder.add_device_n_color_space(
            b"CS1",
            &[b"Spot A", b"Spot B"],
            DeviceSpace::Rgb,
            &two_inks(),
            None,
        ));
        builder.add_page(20.0, 20.0, |page| {
            assert!(page.set_fill_tint(b"CS1", &[0.25, 0.75, 1.0]));
        });
        let doc = opened(builder);

        let array = space(&doc, b"CS1");
        assert_eq!(array.len(), 4, "no attributes were asked for");
        assert_eq!(name(&doc, &array[0]), b"DeviceN");
        let names: Vec<Vec<u8>> = doc
            .resolve(&array[1])
            .as_array()
            .expect("the colorant names")
            .iter()
            .map(|n| name(&doc, n))
            .collect();
        assert_eq!(names, [b"Spot A".to_vec(), b"Spot B".to_vec()]);
        assert_eq!(name(&doc, &array[2]), b"DeviceRGB");

        let reference = array[3].as_objref().expect("the transform is indirect");
        let object = doc.get(reference).expect("it resolves");
        let dict = object.as_dict().expect("a stream dictionary");
        assert_eq!(dict.get_int(doc.intern(b"FunctionType")), Some(4));
        let program = doc.stream_decoded(reference).expect("the program");
        assert_eq!(
            String::from_utf8_lossy(&program),
            "{ 1 index 1 exch sub 1 index 1 exch sub 3 index 3 index add 0.5 mul 1 exch sub \
             5 3 roll pop pop }"
        );

        let text = content(&doc);
        assert!(text.contains("/CS1 cs\n0.25 0.75 scn"), "{text}");
    }

    /// Table 71's `/Colorants`: each named `/Separation` under its own
    /// colorant, pointing at the space registered for it.
    #[test]
    fn device_n_attributes_name_the_separations_they_describe() {
        let mut builder = DocumentBuilder::new();
        assert!(builder.add_separation_color_space(
            b"SA",
            b"Spot A",
            DeviceSpace::Rgb,
            &ramp([1.0, 0.0, 0.0]),
        ));
        assert!(!builder.add_device_n_color_space(
            b"CS1",
            &[b"Spot A", b"Spot B"],
            DeviceSpace::Rgb,
            &two_inks(),
            Some(&DeviceNAttributes {
                colorants: &[b"SA", b"nothing registered"],
            }),
        ));
        assert!(builder.add_device_n_color_space(
            b"CS1",
            &[b"Spot A", b"Spot B"],
            DeviceSpace::Rgb,
            &two_inks(),
            Some(&DeviceNAttributes {
                colorants: &[b"SA"]
            }),
        ));
        builder.add_page(20.0, 20.0, |_| {});
        let doc = opened(builder);
        let array = space(&doc, b"CS1");
        let attributes = doc.resolve(&array[4]);
        let colorants = doc.resolve_key(
            attributes.as_dict().expect("an attributes dictionary"),
            doc.intern(b"Colorants"),
        );
        let entry = colorants
            .as_dict()
            .and_then(|c| c.get(doc.intern(b"Spot A")))
            .cloned()
            .expect("Spot A is described");
        let separation = doc.resolve(&entry);
        let separation = separation.as_array().expect("a separation array");
        assert_eq!(name(&doc, &separation[0]), b"Separation");
        assert_eq!(name(&doc, &separation[1]), b"Spot A");
    }

    /// The separations named beside a space are its attributes, and none of
    /// them is a space without any.
    #[test]
    fn separations_beside_a_device_n_space_are_its_attributes() {
        let colorants: [&[u8]; 2] = [b"Spot A", b"Spot B"];
        let file = |separations: &[&[u8]], beside: bool| {
            let mut builder = DocumentBuilder::new();
            let ramp = ramp([1.0, 0.0, 0.0]);
            assert!(builder.add_separation_color_space(b"SA", b"Spot A", DeviceSpace::Rgb, &ramp));
            let (rgb, tint) = (DeviceSpace::Rgb, two_inks());
            let own = DeviceNAttributes {
                colorants: separations,
            };
            let own = (!separations.is_empty()).then_some(&own);
            let added = if beside {
                builder.add_device_n_color_space_with(b"CS1", &colorants, rgb, &tint, separations)
            } else {
                builder.add_device_n_color_space(b"CS1", &colorants, rgb, &tint, own)
            };
            builder.add_page(20.0, 20.0, |_| {});
            (added, builder.finish())
        };
        for (separations, is_one) in [
            (&[b"SA".as_slice()][..], true),
            (&[], true),
            (&[b"nothing registered"], false),
        ] {
            let beside = file(separations, true);
            assert!(beside == file(separations, false), "{separations:?}");
            assert_eq!(beside.0, is_one, "{separations:?}");
        }
    }

    /// Everything a tint space can be wrong about is refused, and a refusal
    /// registers nothing.
    #[test]
    fn a_tint_space_that_cannot_be_one_is_refused() {
        let mut builder = DocumentBuilder::new();
        // An empty colorant.
        assert!(!builder.add_separation_color_space(
            b"X",
            b"",
            DeviceSpace::Rgb,
            &ramp([0.0, 0.0, 0.0])
        ));
        // A transform producing two values for a three-component alternate.
        assert!(!builder.add_separation_color_space(
            b"X",
            b"Ink",
            DeviceSpace::Rgb,
            &Function::Exponential {
                domain: [0.0, 1.0],
                c0: vec![1.0, 1.0],
                c1: vec![0.0, 0.0],
                n: 1.0,
            },
        ));
        // A type 2 function cannot take the two inputs a two-ink DeviceN has.
        assert!(!builder.add_device_n_color_space(
            b"X",
            &[b"A", b"B"],
            DeviceSpace::Rgb,
            &ramp([0.0, 0.0, 0.0]),
            None,
        ));
        // A colorant named twice; `/None` alone may repeat.
        assert!(!builder.add_device_n_color_space(
            b"X",
            &[b"A", b"A"],
            DeviceSpace::Rgb,
            &two_inks(),
            None,
        ));
        assert!(builder.add_device_n_color_space(
            b"Y",
            &[b"None", b"None"],
            DeviceSpace::Rgb,
            &two_inks(),
            None,
        ));
        // Past Annex C's thirty-two colorants.
        let many: Vec<Vec<u8>> = (0..33).map(|i| format!("Ink{i}").into_bytes()).collect();
        let many: Vec<&[u8]> = many.iter().map(Vec::as_slice).collect();
        assert!(!builder.add_device_n_color_space(
            b"X",
            &many,
            DeviceSpace::Gray,
            &two_inks(),
            None
        ));
        builder.add_page(20.0, 20.0, |page| {
            assert!(!page.set_fill_tint(b"X", &[1.0]), "nothing is under X");
            assert!(page.set_fill_tint(b"Y", &[1.0, 1.0]));
        });
    }

    /// 8.6.6.5: `/All` is a `/Separation`'s special name and shall not be
    /// used in a `/DeviceN` names array; a `/Separation` of `/All` is still
    /// written.
    #[test]
    fn a_device_n_naming_all_is_refused() {
        let mut builder = DocumentBuilder::new();
        for names in [[&b"All"[..], b"B"], [b"A", b"All"]] {
            assert!(
                !builder.add_device_n_color_space(
                    b"X",
                    &names,
                    DeviceSpace::Rgb,
                    &two_inks(),
                    None
                ),
                "{names:?}"
            );
        }
        assert!(builder.add_separation_color_space(
            b"Y",
            b"All",
            DeviceSpace::Rgb,
            &ramp([0.0, 0.0, 0.0])
        ));
        builder.add_page(20.0, 20.0, |page| {
            assert!(!page.set_fill_tint(b"X", &[1.0, 1.0]), "nothing is under X");
        });
    }

    /// An image in a registered `/ICCBased` space whose `components` is not
    /// the space's `/N` is refused, as a tint image with the wrong count is:
    /// one channel against a three-channel profile is rows a third as wide as
    /// a reader reads them.
    #[test]
    fn an_icc_image_whose_components_are_not_the_spaces_n_is_refused() {
        let mut builder = DocumentBuilder::new();
        assert!(builder.add_icc_color_space(b"CS0", b"not read here", 3));
        let image = |components: u8, data: &'static [u8]| {
            ImageData::Compressed(CompressedImage {
                width: 1,
                height: 1,
                bits_per_component: 8,
                color_space: ImageColorSpace::Icc {
                    resource: b"CS0",
                    components,
                },
                filter: None,
                data,
                color_key_mask: None,
                soft_mask: None,
            })
        };
        assert!(!builder.add_image(b"Im0", &image(1, &[0])));
        assert!(!builder.add_image(b"Im0", &image(4, &[0, 0, 0, 0])));
        assert!(builder.add_image(b"Im1", &image(3, &[0, 0, 0])));
        let registered: Vec<&[u8]> = builder
            .resources
            .images
            .iter()
            .map(|(name, _)| name.as_slice())
            .collect();
        assert_eq!(registered, [&b"Im1"[..]], "nothing was registered as Im0");
    }

    /// **7.10.2's sampled function**: written as a stream of sixteen-bit
    /// samples under `/Size` and `/BitsPerSample 16`, and refused where its
    /// table does not add up — a sample short, an axis of one point, a domain
    /// of no width, or an arity that is not the caller's.
    #[test]
    fn a_sampled_function_writes_its_table_and_refuses_one_that_does_not_add_up() {
        let table = |size: Vec<u32>, samples: Vec<u16>| Function::Sampled {
            domain: vec![[0.0, 1.0]; size.len()],
            range: vec![[0.0, 1.0]; 3],
            size,
            samples,
        };
        // One input at six points, three outputs each: eighteen samples.
        let good = table(vec![6], (0..18).collect());
        assert!(good.is_valid(1, 3));
        assert!(!good.is_valid(2, 3), "one input, not two");
        assert!(!good.is_valid(1, 1), "three outputs, not one");
        assert!(
            !table(vec![6], (0..17).collect()).is_valid(1, 3),
            "a sample short"
        );
        assert!(
            !table(vec![1], (0..3).collect()).is_valid(1, 3),
            "one point"
        );
        let two = table(vec![2, 3], (0..18).collect());
        assert!(two.is_valid(2, 3), "two inputs at 2 x 3 points");
        assert!(!table(vec![2, 3], (0..17).collect()).is_valid(2, 3));
        let mut builder = DocumentBuilder::new();
        assert!(builder.add_device_n_color_space(
            b"N",
            &[b"A", b"B"],
            DeviceSpace::Rgb,
            &two,
            None
        ));
        assert!(
            !Function::Sampled {
                domain: vec![[1.0, 1.0]],
                range: vec![[0.0, 1.0]; 3],
                size: vec![6],
                samples: (0..18).collect(),
            }
            .is_valid(1, 3),
            "a domain of no width"
        );

        let mut builder = DocumentBuilder::new();
        assert!(builder.add_separation_color_space(b"S", b"A", DeviceSpace::Rgb, &good));
        builder.add_page(20.0, 20.0, |page| {
            assert!(page.set_fill_tint(b"S", &[0.5]));
        });
        let bytes = builder.finish();
        crate::written_support::authored(
            "a sampled function writes its table and refuses one that does not add up",
            &bytes,
        );
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("/FunctionType 0"), "{text}");
        assert!(text.contains("/BitsPerSample 16"), "{text}");
        assert!(text.contains("/Size [6]"), "{text}");
        // The samples, big-endian: 0, 1, 2 … as 00 00 00 01 00 02.
        let at = bytes
            .windows(6)
            .position(|w| w == [0, 0, 0, 1, 0, 2])
            .expect("the samples are the stream's data");
        assert_eq!(
            &bytes[at + 34..at + 36],
            &[0, 17],
            "and all eighteen of them"
        );
    }

    /// The calculator checks, one refusal at a time.
    #[test]
    fn a_calculator_that_cannot_be_evaluated_as_written_is_refused() {
        use CalculatorOp::{If, IfElse, Number as N, Operator as Op};
        let one_to_one = |program: Vec<CalculatorOp>| Function::Calculator {
            domain: vec![[0.0, 1.0]],
            range: vec![[0.0, 1.0]],
            program,
        };
        let valid = |f: &Function| f.is_valid(1, 1);

        assert!(valid(&one_to_one(vec![N(1.0), Op("exch"), Op("sub")])));
        assert!(
            !valid(&one_to_one(vec![Op("frobnicate")])),
            "not a Table 42 operator"
        );
        assert!(
            !valid(&one_to_one(vec![Op("if")])),
            "if is a variant, not an operator"
        );
        assert!(!valid(&one_to_one(vec![Op("add")])), "one operand for two");
        assert!(!valid(&one_to_one(vec![N(2.0)])), "two outputs for one");
        assert!(!valid(&one_to_one(vec![Op("pop")])), "no output at all");
        assert!(!valid(&one_to_one(vec![N(f64::NAN), Op("add")])));
        // A count the check cannot see is refused; the same count as a literal
        // is not.
        assert!(!valid(&one_to_one(vec![Op("dup"), Op("copy"), Op("pop"),])));
        assert!(valid(&one_to_one(vec![
            Op("dup"),
            N(1.0),
            Op("copy"),
            Op("pop"),
            Op("pop"),
        ])));
        // `if` must leave the stack where it found it; `ifelse`'s arms must
        // agree with each other.
        assert!(valid(&one_to_one(vec![
            Op("dup"),
            N(0.5),
            Op("gt"),
            If(vec![N(0.5), Op("mul")]),
        ])));
        assert!(!valid(&one_to_one(vec![
            Op("dup"),
            N(0.5),
            Op("gt"),
            If(vec![Op("pop")]),
        ])));
        assert!(valid(&one_to_one(vec![
            Op("dup"),
            N(0.5),
            Op("gt"),
            IfElse(vec![N(1.0), Op("sub")], vec![N(2.0), Op("mul")]),
        ])));
        assert!(!valid(&one_to_one(vec![
            Op("dup"),
            N(0.5),
            Op("gt"),
            // The first arm alone would end one deep, which is the right
            // count; the second ends two deep, so the output count depends on
            // the input.
            IfElse(vec![N(1.0), Op("add")], vec![N(2.0)]),
        ])));
        // A domain that does not match the inputs, and a reversed interval.
        let mut wrong = one_to_one(vec![]);
        if let Function::Calculator { domain, .. } = &mut wrong {
            domain.push([0.0, 1.0]);
        }
        assert!(!valid(&wrong));
        let mut reversed = one_to_one(vec![]);
        if let Function::Calculator { range, .. } = &mut reversed {
            range[0] = [1.0, 0.0];
        }
        assert!(!valid(&reversed));
        // Nested past the reader's reach, and just inside it.
        let nest = |levels: u32| {
            let mut body = vec![N(1.0), Op("mul")];
            for _ in 0..levels {
                body = vec![Op("dup"), N(0.0), Op("gt"), If(body)];
                // `dup 0 gt` leaves a boolean under the value, and the `if`
                // consumes it; the block leaves the value where it was.
            }
            one_to_one(body)
        };
        assert!(valid(&nest(MAX_CALCULATOR_NESTING)));
        assert!(!valid(&nest(MAX_CALCULATOR_NESTING + 1)));
    }

    /// The operand count of `scn` is the space's, whatever the caller passed,
    /// and out-of-range tints are clamped rather than written.
    #[test]
    fn tints_are_counted_by_the_space_and_clamped() {
        let mut builder = DocumentBuilder::new();
        assert!(builder.add_device_n_color_space(
            b"CS1",
            &[b"A", b"B"],
            DeviceSpace::Rgb,
            &two_inks(),
            None,
        ));
        builder.add_page(20.0, 20.0, |page| {
            assert!(page.set_fill_tint(b"CS1", &[1.5]));
            assert!(page.set_stroke_tint(b"CS1", &[-1.0, f64::NAN, 0.5]));
        });
        let text = content(&opened(builder));
        assert!(text.contains("/CS1 cs\n1 0 scn"), "{text}");
        assert!(text.contains("/CS1 CS\n0 0 SCN"), "{text}");
    }

    /// An image in a tint space names the space's own object, and one whose
    /// component count disagrees with the space is refused.
    #[test]
    fn an_image_in_a_tint_space_names_the_space_object() {
        let mut builder = DocumentBuilder::new();
        assert!(builder.add_separation_color_space(
            b"CS0",
            b"Ink",
            DeviceSpace::Rgb,
            &ramp([0.0, 0.0, 0.0]),
        ));
        let image = |components: u8, resource: &'static [u8]| {
            ImageData::Compressed(CompressedImage {
                width: 2,
                height: 1,
                bits_per_component: 8,
                color_space: ImageColorSpace::Tint {
                    resource,
                    components,
                },
                filter: None,
                data: &[0, 255, 0, 255],
                color_key_mask: None,
                soft_mask: None,
            })
        };
        assert!(!builder.add_image(b"Bad", &image(2, b"CS0")));
        assert!(!builder.add_image(b"Bad", &image(1, b"unregistered")));
        assert!(builder.add_image(b"Im0", &image(1, b"CS0")));
        builder.add_page(20.0, 20.0, |page| page.image(b"Im0", 0.0, 0.0, 20.0, 20.0));
        let doc = opened(builder);

        let pages = crate::pages::collect(&doc);
        let resources = pages[0].resources.as_ref().expect("resources");
        let xobjects = doc.resolve_key(resources, doc.intern(b"XObject"));
        let xobjects = xobjects.as_dict().expect("an /XObject dictionary");
        assert!(xobjects.get(doc.intern(b"Bad")).is_none());
        let image = doc.resolve_key(xobjects, doc.intern(b"Im0"));
        let image = image.as_dict().expect("the image");
        let named = image.get(doc.intern(b"ColorSpace")).expect("a /ColorSpace");
        let spaces = doc.resolve_key(resources, doc.intern(b"ColorSpace"));
        let registered = spaces
            .as_dict()
            .and_then(|s| s.get(doc.intern(b"CS0")))
            .cloned()
            .expect("CS0");
        assert_eq!(named, &registered, "the image names the space's object");
    }
}

#[cfg(test)]
mod layer_tests {
    //! Optional content on write (8.11): what the builder puts in the file.
    //! What the file *draws*, and what the reader lists, is
    //! `crates/tinker-pdf/tests/writer_layers.rs`.

    use super::*;
    use crate::CosDocument;

    fn opened(builder: DocumentBuilder) -> CosDocument {
        crate::written_support::authored("a built document", builder.finish())
    }

    fn content(doc: &CosDocument) -> String {
        let pages = crate::pages::collect(doc);
        let bytes = crate::pages::content_bytes(doc, pages.first().expect("a page"));
        String::from_utf8_lossy(&bytes).into_owned()
    }

    fn refs(doc: &CosDocument, dict: &Dict, key: &[u8]) -> Vec<u32> {
        doc.resolve_key(dict, doc.intern(key))
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .filter_map(Object::as_objref)
                    .map(|r| r.num)
                    .collect()
            })
            .unwrap_or_default()
    }

    /// `BDC` and `EMC` balance, and never close more than is open.
    fn balanced(text: &str) -> bool {
        let mut depth = 0i32;
        for token in text.split_whitespace() {
            match token {
                "BDC" | "BMC" => depth += 1,
                "EMC" => depth -= 1,
                _ => {}
            }
            if depth < 0 {
                return false;
            }
        }
        depth == 0
    }

    /// 8.11.2.1 and 8.11.4.2: each layer an `/OCG` with its `/Name`, the
    /// catalog listing every one in `/OCGs` and in `/D /Order` in the order
    /// they were added, `/D /OFF` naming the hidden one, and each page
    /// carrying them in `/Properties` for its `/OC` sequences.
    #[test]
    fn a_layer_is_a_group_the_catalog_lists_with_its_default() {
        let mut builder = DocumentBuilder::new();
        let shown = builder.add_layer("Shown", true).expect("a layer");
        let hidden = builder.add_layer("Hidden", false).expect("a layer");
        builder.add_page(20.0, 20.0, |page| {
            assert!(page.optional(shown, |page| page.fill_rect(0.0, 0.0, 5.0, 5.0, 0.0)));
            assert!(page.optional(hidden, |page| page.fill_rect(5.0, 5.0, 5.0, 5.0, 0.0)));
        });
        let doc = opened(builder);

        let catalog = doc.catalog().expect("a catalog");
        let properties = doc.resolve_key(&catalog, doc.intern(b"OCProperties"));
        let properties = properties.as_dict().expect("/OCProperties");
        let groups = refs(&doc, properties, b"OCGs");
        assert_eq!(groups.len(), 2);
        let configuration = doc.resolve_key(properties, doc.intern(b"D"));
        let configuration = configuration.as_dict().expect("/D");
        assert_eq!(refs(&doc, configuration, b"Order"), groups);
        assert_eq!(refs(&doc, configuration, b"OFF"), vec![groups[1]]);
        assert!(configuration.get(doc.intern(b"ON")).is_none());
        assert!(configuration.get(doc.intern(b"Name")).is_some());

        for (at, name) in [(0, "Shown"), (1, "Hidden")] {
            let group = doc
                .get(ObjRef::new(groups[at], 0))
                .expect("the group resolves");
            let group = group.as_dict().expect("a group dictionary");
            assert_eq!(
                group
                    .get_name(Name::TYPE)
                    .and_then(|n| doc.name_bytes(n))
                    .as_deref(),
                Some(&b"OCG"[..])
            );
            let text = doc
                .resolve_key(group, doc.intern(b"Name"))
                .as_string()
                .map(|s| crate::decode_text_string(&s.bytes));
            assert_eq!(text.as_deref(), Some(name));
        }

        let pages = crate::pages::collect(&doc);
        let resources = pages[0].resources.as_ref().expect("resources");
        let table = doc.resolve_key(resources, doc.intern(b"Properties"));
        let table = table.as_dict().expect("/Properties");
        assert_eq!(
            table.get_ref(doc.intern(b"OC0")).map(|r| r.num),
            Some(groups[0])
        );
        assert_eq!(
            table.get_ref(doc.intern(b"OC1")).map(|r| r.num),
            Some(groups[1])
        );
        let text = content(&doc);
        assert!(text.contains("/OC /OC0 BDC\n"), "{text}");
        assert!(text.contains("/OC /OC1 BDC\n"), "{text}");
        assert!(balanced(&text), "{text}");
    }

    /// A document with no layer has no `/OCProperties` and no `/Properties`,
    /// and a layer whose closure drew nothing writes nothing.
    #[test]
    fn nothing_is_written_that_was_not_asked_for() {
        let mut plain = DocumentBuilder::new();
        plain.add_page(20.0, 20.0, |page| page.fill_rect(0.0, 0.0, 1.0, 1.0, 0.0));
        let doc = opened(plain);
        let catalog = doc.catalog().expect("a catalog");
        assert!(catalog.get(doc.intern(b"OCProperties")).is_none());

        let mut builder = DocumentBuilder::new();
        let layer = builder.add_layer("Empty", true).expect("a layer");
        builder.add_page(20.0, 20.0, |page| {
            assert!(page.optional(layer, |_| {}));
            page.tagged(b"P", |page| {
                assert!(page.optional(layer, |_| {}));
                page.fill_rect(0.0, 0.0, 1.0, 1.0, 0.0);
            });
        });
        let text = content(&opened(builder));
        assert!(
            !text.contains("/OC"),
            "an empty layer wrote nothing: {text}"
        );
        assert_eq!(
            text.matches("BDC").count(),
            1,
            "and it did not split the element it sat in: {text}"
        );
    }

    /// A layer inside a structure element splits the element's sequence
    /// around itself, so every `/MCID` sequence stays innermost and each `EMC`
    /// closes what it should.
    #[test]
    fn a_layer_inside_an_element_splits_the_elements_sequence() {
        let mut builder = DocumentBuilder::new();
        let layer = builder.add_layer("Notes", true).expect("a layer");
        builder.add_page(20.0, 20.0, |page| {
            page.tagged(b"P", |page| {
                page.raw(b"1 0 0 1 0 0 cm");
                assert!(page.optional(layer, |page| page.raw(b"0 0 1 1 re f")));
                page.raw(b"2 0 0 2 0 0 cm");
            });
        });
        let text = content(&opened(builder));
        assert_eq!(
            text,
            "/P <</MCID 0>> BDC\n1 0 0 1 0 0 cm\nEMC\n\
             /OC /OC0 BDC\n/P <</MCID 1>> BDC\n0 0 1 1 re f\nEMC\nEMC\n\
             /P <</MCID 2>> BDC\n2 0 0 2 0 0 cm\nEMC\n\n"
        );
    }

    /// An element inside a layer nests inside it; an element inside a layer
    /// inside an element is the child element, inside the layer, with the
    /// parent's empty pieces taken back.
    #[test]
    fn an_element_inside_a_layer_nests_inside_it() {
        let mut builder = DocumentBuilder::new();
        let layer = builder.add_layer("Notes", true).expect("a layer");
        builder.add_page(20.0, 20.0, |page| {
            assert!(page.optional(layer, |page| {
                page.tagged(b"P", |page| page.raw(b"0 0 1 1 re f"));
            }));
            page.tagged(b"Div", |page| {
                assert!(page.optional(layer, |page| {
                    page.tagged(b"Span", |page| page.raw(b"1 1 1 1 re f"));
                }));
            });
        });
        let doc = opened(builder);
        let text = content(&doc);
        assert_eq!(
            text,
            "/OC /OC0 BDC\n/P <</MCID 0>> BDC\n0 0 1 1 re f\nEMC\nEMC\n\
             /OC /OC0 BDC\n/Span <</MCID 1>> BDC\n1 1 1 1 re f\nEMC\nEMC\n\n"
        );
        assert!(balanced(&text));
    }

    /// **What is drawn between a begin and an end is what a closure draws**,
    /// byte for byte: layers in one another, inside elements and round them,
    /// with sequences of associated files among them.
    #[test]
    fn a_begun_layer_is_written_as_a_closures_is() {
        let file = |name: &str| {
            let kind = FileRelationship::Data;
            vec![NewAssociatedFile::new(
                name,
                "text/plain",
                kind,
                b"notes".to_vec(),
            )]
        };
        let made = |draw: &dyn Fn(&mut PageBuilder, [LayerId; 2])| {
            let mut builder = DocumentBuilder::with_version(2, 0);
            let [one, two] = ["One", "Two"].map(|name| builder.add_layer(name, true));
            let layers = [one.expect("a layer"), two.expect("a layer")];
            builder.add_page(20.0, 20.0, |page| draw(page, layers));
            builder.finish()
        };
        let closures = made(&|page, [one, two]| {
            assert!(page.optional(one, |page| {
                page.raw(b"0 0 1 1 re f");
                page.tagged(b"P", |page| {
                    page.raw(b"1 1 1 1 re f");
                    assert!(page.optional(two, |page| page.raw(b"2 2 1 1 re f")));
                    page.raw(b"3 3 1 1 re f");
                });
            }));
            page.tagged(b"Div", |page| {
                assert!(page.with_associated_files(file("a.txt"), |page| {
                    assert!(page.optional(one, |page| page.raw(b"4 4 1 1 re f")));
                    assert!(page.with_associated_files(file("b.txt"), |_| {}));
                }));
                assert!(page.optional(two, |_| {}));
                assert!(!page.with_associated_files(Vec::new(), |page| page.raw(b"5 5 1 1 re f")));
            });
        });
        let pairs = made(&|page, [one, two]| {
            assert!(page.begin_optional(one));
            page.raw(b"0 0 1 1 re f");
            page.open_tag(&Tag::new(b"P"));
            page.raw(b"1 1 1 1 re f");
            assert!(page.begin_optional(two));
            page.raw(b"2 2 1 1 re f");
            assert!(page.end_optional());
            page.raw(b"3 3 1 1 re f");
            assert!(page.close_tag());
            assert!(page.end_optional());
            page.open_tag(&Tag::new(b"Div"));
            assert!(page.begin_associated_files(file("a.txt")));
            assert!(page.begin_optional(one));
            page.raw(b"4 4 1 1 re f");
            assert!(page.end_optional());
            assert!(page.begin_associated_files(file("b.txt")));
            assert!(page.end_associated_files());
            assert!(page.end_associated_files());
            assert!(page.begin_optional(two) && page.end_optional());
            assert!(!page.begin_associated_files(Vec::new()));
            page.raw(b"5 5 1 1 re f");
            assert!(!page.end_associated_files(), "it was refused");
            assert!(page.close_tag());
        });
        assert_eq!(
            String::from_utf8_lossy(&pairs),
            String::from_utf8_lossy(&closures)
        );
        assert!(content(&crate::written_support::authored("pairs", pairs)).contains("/AF /AF0 BDC"));
    }

    /// What is begun ends in the order it was begun: an end reaches no scope of
    /// the other kind, none outside a closure, and none where none is open; an
    /// element opened outside a layer is not closed in it, one opened in it is
    /// closed when it ends, and what is open as the page is pushed is ended.
    #[test]
    fn a_scope_ends_what_is_in_it_and_nothing_else() {
        let mut builder = DocumentBuilder::new();
        let layer = builder.add_layer("Notes", true).expect("a layer");
        let mut other = DocumentBuilder::new();
        let foreign = other.add_layer("Other", true).expect("a layer");
        builder.add_page(20.0, 20.0, |page| {
            assert!(!page.end_optional() && !page.end_associated_files());
            page.open_tag(&Tag::new(b"P"));
            assert!(page.begin_optional(layer));
            assert!(!page.close_tag(), "it was opened outside the layer");
            assert!(!page.end_associated_files(), "a layer is no such sequence");
            page.open_tag(&Tag::new(b"Span"));
            page.raw(b"0 0 1 1 re f");
            page.tagged(b"Code", |page| {
                assert!(!page.end_optional(), "it was begun outside the closure");
                assert!(page.begin_optional(layer));
                page.raw(b"1 1 1 1 re f");
            });
            assert!(page.end_optional());
            page.raw(b"2 2 1 1 re f");
            assert!(page.close_tag());
            assert!(!page.begin_optional(foreign));
            page.raw(b"3 3 1 1 re f");
            assert!(!page.end_optional() && !page.end_optional());
            assert!(page.begin_optional(layer));
            page.open_tag(&Tag::new(b"H1"));
            page.raw(b"4 4 1 1 re f");
        });
        builder.add_page(20.0, 20.0, |page| page.raw(b"5 5 1 1 re f"));
        let doc = opened(builder);
        let text = content(&doc);
        assert_eq!(
            text,
            "/OC /OC0 BDC\n/Span <</MCID 0>> BDC\n0 0 1 1 re f\nEMC\n\
             /OC /OC0 BDC\n/Code <</MCID 1>> BDC\n1 1 1 1 re f\nEMC\nEMC\nEMC\n\
             /P <</MCID 2>> BDC\n2 2 1 1 re f\nEMC\n3 3 1 1 re f\n\
             /OC /OC0 BDC\n/H1 <</MCID 3>> BDC\n4 4 1 1 re f\nEMC\nEMC\n\n"
        );
        let pages = crate::pages::collect(&doc);
        let second = crate::pages::content_bytes(&doc, &pages[1]);
        assert_eq!(second, b"5 5 1 1 re f\n\n", "nothing of it goes on there");
    }

    /// A stated span begun outside a layer is not ended in it, where its `EMC`
    /// would end the layer, and is open still when the layer has ended.
    #[test]
    fn a_stated_span_is_not_ended_inside_a_layer_begun_in_it() {
        let mut builder = DocumentBuilder::new();
        let layer = builder.add_layer("Notes", true).expect("a layer");
        builder.add_page(20.0, 20.0, |page| {
            assert!(page.begin_stated("said"));
            assert!(page.begin_optional(layer));
            assert!(!page.begin_stated("refused"));
            page.raw(b"0 0 1 1 re f");
            assert!(!page.end_stated() && !page.end_stated());
            assert!(page.end_optional());
            assert!(page.end_stated());
        });
        let text = content(&opened(builder));
        assert!(balanced(&text), "{text}");
        assert!(
            text.ends_with("/OC /OC0 BDC\n0 0 1 1 re f\nEMC\nEMC\n\n"),
            "{text}"
        );
    }

    /// A layer a page cannot name is refused, and its closure is not run —
    /// content drawn outside the layer it was meant for would show when the
    /// layer is hidden.
    #[test]
    fn a_layer_the_page_cannot_name_is_refused_and_draws_nothing() {
        let mut other = DocumentBuilder::new();
        let _ = other.add_layer("A", true);
        let foreign = other.add_layer("B", true).expect("a layer");

        let mut builder = DocumentBuilder::new();
        let early = builder.begin_page(20.0, 20.0);
        let late = builder.add_layer("Late", true).expect("a layer");
        let mut page = early;
        let mut ran = false;
        assert!(!page.optional(late, |_| ran = true));
        assert!(!ran, "the closure of a refused layer is not run");
        builder.push_page(page);
        builder.add_page(20.0, 20.0, |page| {
            assert!(!page.optional(foreign, |page| page.raw(b"0 0 1 1 re f")));
        });
        let doc = opened(builder);
        let pages = crate::pages::collect(&doc);
        let text =
            String::from_utf8_lossy(&crate::pages::content_bytes(&doc, &pages[1])).into_owned();
        assert!(!text.contains("re f"), "{text}");
    }

    /// A layer from another builder is refused **even where this builder
    /// holds a layer at the same position** — each builder's first layer is
    /// its zeroth, so a handle that was only an index would draw the content
    /// into whichever of this builder's layers shares it, here a hidden one.
    #[test]
    fn a_layer_from_another_builder_is_refused_at_an_index_this_one_holds() {
        let mut other = DocumentBuilder::new();
        let foreign = other.add_layer("Foreign", true).expect("a layer");
        let mut builder = DocumentBuilder::new();
        let mine = builder.add_layer("Mine", false).expect("a layer");
        assert_ne!(foreign, mine, "two builders' first layers are two layers");
        builder.add_page(20.0, 20.0, |page| {
            let mut ran = false;
            assert!(!page.optional(foreign, |_| ran = true));
            assert!(!ran, "the closure of a refused layer is not run");
            assert!(page.optional(mine, |page| page.raw(b"0 0 1 1 re f")));
        });
        let doc = opened(builder);
        assert_eq!(content(&doc), "/OC /OC0 BDC\n0 0 1 1 re f\nEMC\n\n");
        // And the handle still works on the builder that made it.
        other.add_page(20.0, 20.0, |page| {
            assert!(page.optional(foreign, |page| page.raw(b"0 0 1 1 re f")));
        });
    }

    /// ISO 19005-1 6.1.13: a part 1 document has no optional content, and a
    /// layer is refused by that clause.
    #[test]
    fn a_part_one_document_refuses_a_layer() {
        let mut builder = DocumentBuilder::archival(ArchivalProfile {
            part: ArchivalPart::One,
            level: Some(ArchivalLevel::B),
            destination_profile: vec![0; 128],
            destination_space: DeviceSpace::Rgb,
            output_condition: "sRGB".to_string(),
            language: None,
        });
        assert_eq!(builder.add_layer("Refused", true), None);
        assert_eq!(builder.refusals(), &[ArchivalRefusal::OptionalContent]);
        assert_eq!(ArchivalRefusal::OptionalContent.clause(), "6.1.13");
    }
}

#[cfg(test)]
mod cie_tests {
    //! CIE-based spaces on write (8.6.5.2–8.6.5.4): what the builder puts in
    //! the file. What the file *draws*, and what the reader reads back, is
    //! `crates/tinker-pdf/tests/writer_cie.rs`.

    use super::*;
    use crate::CosDocument;

    const D50: [f64; 3] = [0.9642, 1.0, 0.8249];

    /// A dictionary key and the numbers under it.
    type Entry = (Vec<u8>, Vec<f64>);

    fn opened(builder: DocumentBuilder) -> CosDocument {
        crate::written_support::authored("a built document", builder.finish())
    }

    fn content(doc: &CosDocument) -> String {
        let pages = crate::pages::collect(doc);
        let bytes = crate::pages::content_bytes(doc, pages.first().expect("a page"));
        String::from_utf8_lossy(&bytes).into_owned()
    }

    /// The space page 0's `/ColorSpace` names `name`: its family, and each
    /// key of its dictionary with the numbers under it, sorted by key.
    fn space(doc: &CosDocument, name: &[u8]) -> (Vec<u8>, Vec<Entry>) {
        let pages = crate::pages::collect(doc);
        let resources = pages[0].resources.as_ref().expect("resources");
        let table = doc.resolve_key(resources, doc.intern(b"ColorSpace"));
        let entry = doc.resolve_key(table.as_dict().expect("/ColorSpace"), doc.intern(name));
        let items = entry.as_array().expect("a space array");
        assert_eq!(items.len(), 2, "the family and its dictionary");
        let family = items[0]
            .as_name()
            .and_then(|n| doc.name_bytes(n))
            .expect("a family name")
            .to_vec();
        let dict = doc.resolve(&items[1]);
        let mut keys: Vec<Entry> = dict
            .as_dict()
            .expect("a parameter dictionary")
            .iter()
            .map(|(key, value)| {
                let numbers = match doc.resolve(value).as_array() {
                    Some(items) => items.iter().filter_map(Object::as_number).collect(),
                    None => value.as_number().into_iter().collect(),
                };
                (doc.name_bytes(*key).expect("a key").to_vec(), numbers)
            })
            .collect();
        keys.sort_by(|a, b| a.0.cmp(&b.0));
        (family, keys)
    }

    /// Each family with `/WhitePoint` always and every other parameter only
    /// where it is not Table 63–65's default — so a space at its defaults
    /// says its white and nothing more, and one that is not says each
    /// parameter that differs.
    #[test]
    fn a_cie_space_writes_its_white_and_what_differs_from_the_defaults() {
        let mut builder = DocumentBuilder::new();
        let plain = [
            CieSpace::CalGray {
                white: D50,
                black: [0.0; 3],
                gamma: 1.0,
            },
            CieSpace::CalRgb {
                white: D50,
                black: [0.0; 3],
                gamma: [1.0; 3],
                matrix: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0],
            },
            CieSpace::Lab {
                white: D50,
                black: [0.0; 3],
                range: [-100.0, 100.0, -100.0, 100.0],
            },
        ];
        let full = [
            CieSpace::CalGray {
                white: D50,
                black: [0.01, 0.01, 0.01],
                gamma: 2.2,
            },
            CieSpace::CalRgb {
                white: D50,
                black: [0.0; 3],
                gamma: [1.8, 2.0, 2.2],
                matrix: [0.4, 0.2, 0.0, 0.4, 0.7, 0.1, 0.2, 0.1, 0.7],
            },
            CieSpace::Lab {
                white: D50,
                black: [0.0; 3],
                range: [-128.0, 127.0, -128.0, 127.0],
            },
        ];
        let names: [&[u8]; 6] = [b"G0", b"R0", b"L0", b"G1", b"R1", b"L1"];
        for (name, space) in names.iter().zip(plain.iter().chain(full.iter())) {
            assert!(builder.add_cie_color_space(name, space), "{space:?}");
        }
        builder.add_page(20.0, 20.0, |page| {
            for name in names {
                assert!(page.set_fill_cie(name, &[]));
            }
        });
        let doc = opened(builder);
        let white = (b"WhitePoint".to_vec(), D50.to_vec());
        assert_eq!(
            space(&doc, b"G0"),
            (b"CalGray".to_vec(), vec![white.clone()])
        );
        assert_eq!(
            space(&doc, b"R0"),
            (b"CalRGB".to_vec(), vec![white.clone()])
        );
        assert_eq!(space(&doc, b"L0"), (b"Lab".to_vec(), vec![white.clone()]));
        assert_eq!(
            space(&doc, b"G1"),
            (
                b"CalGray".to_vec(),
                vec![
                    (b"BlackPoint".to_vec(), vec![0.01; 3]),
                    (b"Gamma".to_vec(), vec![2.2]),
                    white.clone(),
                ]
            )
        );
        assert_eq!(
            space(&doc, b"R1"),
            (
                b"CalRGB".to_vec(),
                vec![
                    (b"Gamma".to_vec(), vec![1.8, 2.0, 2.2]),
                    (
                        b"Matrix".to_vec(),
                        vec![0.4, 0.2, 0.0, 0.4, 0.7, 0.1, 0.2, 0.1, 0.7]
                    ),
                    white.clone(),
                ]
            )
        );
        assert_eq!(
            space(&doc, b"L1"),
            (
                b"Lab".to_vec(),
                vec![
                    (b"Range".to_vec(), vec![-128.0, 127.0, -128.0, 127.0]),
                    white,
                ]
            )
        );
    }

    /// The setters write the space's own operand count, each component
    /// clamped to the space's own range: 0..1 for `/CalGray` and `/CalRGB`,
    /// and for `/Lab` `L*` to 0..100 and `a*`, `b*` to its `/Range` — not
    /// 0..1, which would turn every `/Lab` colour into near-black. Missing
    /// components are zero, extra ones dropped, and the stroking setter uses
    /// Table 74's capitals.
    #[test]
    fn a_cie_colour_is_written_with_the_spaces_count_and_ranges() {
        let mut builder = DocumentBuilder::new();
        assert!(builder.add_cie_color_space(
            b"G",
            &CieSpace::CalGray {
                white: D50,
                black: [0.0; 3],
                gamma: 1.0,
            }
        ));
        assert!(builder.add_cie_color_space(
            b"L",
            &CieSpace::Lab {
                white: D50,
                black: [0.0; 3],
                range: [-128.0, 127.0, -50.0, 50.0],
            }
        ));
        builder.add_page(20.0, 20.0, |page| {
            assert!(page.set_fill_cie(b"G", &[1.5, 0.3]));
            assert!(page.set_stroke_cie(b"L", &[150.0, -200.0, 20.0, 9.0]));
            assert!(page.set_fill_cie(b"L", &[f64::NAN]));
            assert!(!page.set_fill_cie(b"X", &[0.5]), "nothing is under X");
        });
        let text = content(&opened(builder));
        assert!(text.contains("/G cs\n1 sc\n"), "{text}");
        assert!(text.contains("/L CS\n100 -128 20 SC\n"), "{text}");
        assert!(text.contains("/L cs\n0 0 0 sc\n"), "{text}");
    }

    /// Re-registering a name as another kind of space forgets the first:
    /// a CIE space under a name an ICC profile held takes the setters and the
    /// images it does, and an ICC profile under a CIE name takes them back.
    #[test]
    fn a_name_means_the_space_registered_under_it_last() {
        let mut builder = DocumentBuilder::new();
        let gray = CieSpace::CalGray {
            white: D50,
            black: [0.0; 3],
            gamma: 1.0,
        };
        assert!(builder.add_icc_color_space(b"CS", b"not read here", 3));
        assert!(builder.add_cie_color_space(b"CS", &gray));
        builder.add_page(20.0, 20.0, |page| {
            assert!(!page.set_fill_icc(b"CS", &[0.5, 0.5, 0.5]));
            assert!(page.set_fill_cie(b"CS", &[0.5]));
        });
        assert!(builder.add_icc_color_space(b"CS", b"not read here", 3));
        builder.add_page(20.0, 20.0, |page| {
            assert!(!page.set_fill_cie(b"CS", &[0.5]));
            assert!(page.set_fill_icc(b"CS", &[0.5, 0.5, 0.5]));
        });
    }

    /// The tables are held to what the file **says**, not to the numbers
    /// handed over: the writer prints a real to six places, so a white `X`
    /// or `Z` or a gamma under half a millionth is written as 0, which Tables
    /// 63–65 forbid, and a `/Range` pair a ten-millionth apart is written as
    /// one number twice. Each is refused; the same values a printable
    /// distance from those edges register, and are written as themselves.
    #[test]
    fn a_value_the_file_would_write_as_forbidden_is_refused() {
        let gray = |white: [f64; 3], gamma: f64| CieSpace::CalGray {
            white,
            black: [0.0; 3],
            gamma,
        };
        let lab = |range: [f64; 4]| CieSpace::Lab {
            white: D50,
            black: [0.0; 3],
            range,
        };
        assert!(!gray([1e-7, 1.0, 0.8249], 1.0).is_valid(), "white X");
        assert!(!gray([0.9642, 1.0, 4e-7], 1.0).is_valid(), "white Z");
        assert!(!gray(D50, 1e-7).is_valid(), "gamma");
        assert!(!lab([0.1, 0.100_000_01, -1.0, 1.0]).is_valid(), "a* range");
        assert!(!CieSpace::CalRgb {
            white: D50,
            black: [0.0; 3],
            gamma: [1.0, 2e-7, 1.0],
            matrix: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0],
        }
        .is_valid());

        let mut builder = DocumentBuilder::new();
        let small = gray([0.000_005, 1.0, 0.000_007], 0.000_003);
        assert!(small.is_valid());
        assert!(builder.add_cie_color_space(b"CS", &small));
        builder.add_page(20.0, 20.0, |page| {
            assert!(page.set_fill_cie(b"CS", &[0.5]));
        });
        let (_, keys) = space(&opened(builder), b"CS");
        assert!(
            keys.contains(&(b"Gamma".to_vec(), vec![0.000_003]))
                && keys.contains(&(b"WhitePoint".to_vec(), vec![0.000_005, 1.0, 0.000_007])),
            "{keys:?}"
        );
    }
}
