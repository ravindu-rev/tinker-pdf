//! PWG Raster output (FO-09c; PWG 5102.4-2012, *PWG Raster Format*, the
//! `image/pwg-raster` a driverless printer takes): the pages of a stream one
//! after another, each a header of 1 796 octets and a bitmap whose lines are
//! coded by runs (`docs/features/rendering.md`, "PWG Raster output").
//!
//! [`PwgRaster`] is a stream held in memory, which takes pages that are drawn:
//! a [`Bitmap`], a page of one bit a pixel ([`Bilevel`]) or the plates of a
//! page ([`Separations`]). [`PwgSink`] writes one into a [`Write`] as the bands
//! of a page rendered in bands arrive ([`crate::Page::render_into`]). Both have
//! the page's [`PwgPage`] beside it, which has every field of the header
//! (4.3, Table 1) that is not read off the bitmap itself, and both hold it to
//! what the bitmap is before anything is written: a header that says of its
//! page what isn't so is refused with a [`PwgError`].
//!
//! # How a bitmap becomes a page
//!
//! Each row is made into the samples the page's [`PwgType`] says: what the
//! bitmap's alpha leaves open is paper, a wide bitmap's samples are taken whole
//! or by their top bytes, and a colour is re-expressed as
//! [`Bitmap::converted`] would. Then it is turned round where the page is the
//! back of a sheet and the printer takes backs so (4.3.2.8), and coded (4.4):
//! rows alike are one line with a count, and in a line the pixels that repeat
//! are a run and the others stand as they are.

use std::io::{self, Write};

use tinker_pdf_color::encodings::{srgb_to_adobe_rgb, Encoding};
use tinker_pdf_color::icc::Profile;
use tinker_pdf_raster::halftone::row_bytes;
use tinker_pdf_raster::toolbox::{self, Layout};
use tinker_pdf_raster::{Canvas, Color};

use crate::netpbm::{top_bytes, Converter};
use crate::{
    Band, BandSink, BandedPage, Bilevel, Bitmap, BitmapSpace, NetpbmKind, PixelFormat, PixelRegion,
    Plate, PlateKind, Screening, Separations,
};

/// The word every stream begins with (4.2): `RaS2`.
const SYNCHRONIZATION: &[u8; 4] = b"RaS2";

/// The octets of a page's header (4.3, Table 1).
const HEADER: usize = 1796;

/// The characters a `CString` holds before the NUL that ends it (4.3.1.2).
const TEXT: usize = 63;

/// The octets of vendor data a header has room for: 516 to 1603 (Table 1).
const VENDOR: usize = 1088;

// ---- what a page says ---------------------------------------------------------

/// What a sample of a page's bitmap is: the header's `ColorSpace` (4.3.1.4,
/// Table 3).
///
/// Whether what a printer lists asks for inks or for light:
///
/// ```
/// use tinker_pdf::{PwgColorSpace, PwgType};
///
/// let is_of_ink = |keyword: &str| {
///     let samples = PwgType::from_keyword(keyword)?;
///     let is_ink = |space| matches!(space, PwgColorSpace::Black | PwgColorSpace::Cmyk);
///     Some(is_ink(samples.color_space) || matches!(samples.color_space, PwgColorSpace::Device(_)))
/// };
/// assert_eq!(["srgb_8", "cmyk_8", "nothing_9"].map(is_of_ink), [Some(false), Some(true), None]);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PwgColorSpace {
    /// `Black`: device black, an amount of ink, or of what
    /// [`PwgPage::alternate_primary`] names in its place.
    Black,
    /// `Sgray`: the grey of sRGB, 0 black.
    Sgray,
    /// `Srgb`: sRGB's red, green and blue.
    Srgb,
    /// `AdobeRgb`: red, green and blue of Adobe RGB (1998).
    AdobeRgb,
    /// `Rgb`: a device's own red, green and blue.
    Rgb,
    /// `Cmyk`: amounts of cyan, magenta, yellow and black ink.
    Cmyk,
    /// `Device1` to `Device15`: amounts of as many colorants.
    Device(u8),
}

impl PwgColorSpace {
    /// The header's value (Table 3).
    fn value(self) -> u32 {
        match self {
            PwgColorSpace::Rgb => 1,
            PwgColorSpace::Black => 3,
            PwgColorSpace::Cmyk => 6,
            PwgColorSpace::Sgray => 18,
            PwgColorSpace::Srgb => 19,
            PwgColorSpace::AdobeRgb => 20,
            PwgColorSpace::Device(colorants) => 47 + u32::from(colorants),
        }
    }

    /// The header's `NumColors` (Table 12).
    fn colors(self) -> u32 {
        match self {
            PwgColorSpace::Black | PwgColorSpace::Sgray => 1,
            PwgColorSpace::Srgb | PwgColorSpace::AdobeRgb | PwgColorSpace::Rgb => 3,
            PwgColorSpace::Cmyk => 4,
            PwgColorSpace::Device(colorants) => u32::from(colorants),
        }
    }

    /// Whether more of a sample is more ink, so that paper is 0.
    fn is_ink(self) -> bool {
        matches!(
            self,
            PwgColorSpace::Black | PwgColorSpace::Cmyk | PwgColorSpace::Device(_)
        )
    }
}

/// The colour space and the depth of a page's samples: one of the pairs a
/// printer lists in `pwg-raster-document-type-supported` (5.1.3, Table 12).
///
/// The best of what a printer takes that a program has pages for:
///
/// ```
/// use tinker_pdf::{PixelFormat, PwgType};
///
/// let listed = ["sgray_1", "sgray_8", "srgb_8", "device4_8"]; // As the printer says it.
/// let types = listed.iter().filter_map(|keyword| PwgType::from_keyword(keyword));
/// let colour = types.into_iter().find(|of| of.pixel_format() == Some(PixelFormat::Rgb8));
/// assert_eq!(colour.and_then(PwgType::keyword).as_deref(), Some("srgb_8"));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PwgType {
    /// What a sample is.
    pub color_space: PwgColorSpace,
    /// The bits of one: 8 or 16, or 1 for `Black` and `Sgray`.
    pub bits_per_color: u8,
}

impl PwgType {
    /// The type a printer's keyword names, as `srgb_8`, `sgray_1` or
    /// `device4_16` (9.3); `None` for one the standard doesn't have.
    #[must_use]
    pub fn from_keyword(keyword: &str) -> Option<PwgType> {
        let (space, bits) = keyword.split_once('_')?;
        let color_space = match space {
            "black" => PwgColorSpace::Black,
            "sgray" => PwgColorSpace::Sgray,
            "srgb" => PwgColorSpace::Srgb,
            "adobe-rgb" => PwgColorSpace::AdobeRgb,
            "rgb" => PwgColorSpace::Rgb,
            "cmyk" => PwgColorSpace::Cmyk,
            _ => PwgColorSpace::Device(space.strip_prefix("device")?.parse().ok()?),
        };
        let named = PwgType {
            color_space,
            bits_per_color: bits.parse().ok()?,
        };
        // A number that is written in another way, as `device04_8`, names none.
        (named.keyword().as_deref() == Some(keyword)).then_some(named)
    }

    /// The keyword a printer lists this type by; `None` where the standard has
    /// no such type.
    #[must_use]
    pub fn keyword(self) -> Option<String> {
        if !self.is_listed() {
            return None;
        }
        let space = match self.color_space {
            PwgColorSpace::Black => "black".to_owned(),
            PwgColorSpace::Sgray => "sgray".to_owned(),
            PwgColorSpace::Srgb => "srgb".to_owned(),
            PwgColorSpace::AdobeRgb => "adobe-rgb".to_owned(),
            PwgColorSpace::Rgb => "rgb".to_owned(),
            PwgColorSpace::Cmyk => "cmyk".to_owned(),
            PwgColorSpace::Device(colorants) => format!("device{colorants}"),
        };
        Some(format!("{space}_{}", self.bits_per_color))
    }

    /// The format to render a page in for this type
    /// ([`crate::RenderOptions::format`]; one of ink asks for
    /// [`crate::RenderOptions::allow_cmyk`] too): the one whose samples are
    /// written as they are, or for one bit the grey that is halftoned. `None`
    /// for the plates of a device, which [`crate::Page::separations`] draws,
    /// and for a type the standard doesn't have.
    #[must_use]
    pub fn pixel_format(self) -> Option<PixelFormat> {
        if !self.is_listed() {
            return None;
        }
        let wide = self.bits_per_color == 16;
        Some(match self.color_space {
            PwgColorSpace::Black | PwgColorSpace::Sgray if wide => PixelFormat::Gray16,
            PwgColorSpace::Black | PwgColorSpace::Sgray => PixelFormat::Gray8,
            PwgColorSpace::Srgb | PwgColorSpace::AdobeRgb | PwgColorSpace::Rgb if wide => {
                PixelFormat::Rgb16
            }
            PwgColorSpace::Srgb | PwgColorSpace::AdobeRgb | PwgColorSpace::Rgb => PixelFormat::Rgb8,
            PwgColorSpace::Cmyk if wide => PixelFormat::CmykA16,
            PwgColorSpace::Cmyk => PixelFormat::CmykA8,
            PwgColorSpace::Device(_) => return None,
        })
    }

    /// Whether Table 12 has it.
    fn is_listed(self) -> bool {
        let depth = match self.color_space {
            PwgColorSpace::Black | PwgColorSpace::Sgray => {
                matches!(self.bits_per_color, 1 | 8 | 16)
            }
            _ => matches!(self.bits_per_color, 8 | 16),
        };
        let colorants = match self.color_space {
            PwgColorSpace::Device(colorants) => (1..=15).contains(&colorants),
            _ => true,
        };
        depth && colorants
    }

    /// The header's `BitsPerPixel` (Table 12).
    fn bits_per_pixel(self) -> u32 {
        u32::from(self.bits_per_color) * self.color_space.colors()
    }

    /// The octets of what a line is coded by (4.4): a pixel, or eight of them
    /// where a pixel is a bit.
    fn unit(self) -> usize {
        (self.bits_per_pixel() / 8).max(1) as usize
    }
}

/// When a printer does a thing that finishes a page: the header's `CutMedia`
/// and `Jog` (4.3.1.14, Table 8).
///
/// A roll of labels, cut when the last of them is out:
///
/// ```
/// use tinker_pdf::{PwgPage, PwgType, PwgWhen};
///
/// let mut label = PwgPage::new(PwgType::from_keyword("sgray_8").ok_or("no such type")?, 300);
/// assert_eq!(label.cut_media, PwgWhen::Never);
/// label.cut_media = PwgWhen::AfterJob;
/// # assert_ne!(label, PwgPage::new(label.samples, 300));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PwgWhen {
    /// Never.
    #[default]
    Never,
    /// After the document.
    AfterDocument,
    /// After the job.
    AfterJob,
    /// After each copy.
    AfterSet,
    /// After the page.
    AfterPage,
}

/// The sides of a sheet that are printed on: the header's `Duplex` and
/// `Tumble` (4.3.3.2, Table 10).
///
/// The sides that a job asks for, by the words of the protocol that it came by:
///
/// ```
/// use tinker_pdf::PwgSides;
///
/// let sides = |keyword: &str| match keyword {
///     "two-sided-long-edge" => PwgSides::TwoSidedLongEdge,
///     "two-sided-short-edge" => PwgSides::TwoSidedShortEdge,
///     _ => PwgSides::OneSided,
/// };
/// assert_eq!(sides("two-sided-short-edge"), PwgSides::TwoSidedShortEdge);
/// assert_eq!(sides("one-sided"), PwgSides::default());
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PwgSides {
    /// One side.
    #[default]
    OneSided,
    /// Both, turned over about the long edge, as a book's.
    TwoSidedLongEdge,
    /// Both, turned over about the short edge, as a notepad's.
    TwoSidedShortEdge,
}

/// How a printer takes the bitmap of a sheet's back: its
/// `pwg-raster-document-sheet-back` (5.1.1). With [`PwgSides`] it decides the
/// header's `CrossFeedTransform` and `FeedTransform` (4.3.2.8, Table 9), and
/// the bitmap is turned round so.
///
/// A sheet of two pages for a printer that takes the back of it upside down:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, PixelFormat, PwgRaster, RenderOptions};
/// use tinker_pdf::{PwgPage, PwgSheetBack, PwgSides, PwgType};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| page.raw(b"0 0 100 100 re f"));
/// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
/// # let options = RenderOptions { format: PixelFormat::Gray8, ..RenderOptions::default() };
/// # let page = page.render(&options);
/// let mut front = PwgPage::new(PwgType::from_keyword("sgray_8").ok_or("no such type")?, 72);
/// front.sides = PwgSides::TwoSidedLongEdge;
/// let mut back = front.clone();
/// back.back = Some(PwgSheetBack::Rotated);
///
/// let mut sheet = PwgRaster::new(2);
/// sheet.add(&page, &front)?;
/// let first = sheet.take();
/// sheet.add(&page, &back)?;
/// assert_ne!(sheet.finish()?, first, "the same page, turned round");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PwgSheetBack {
    /// `normal`: as a front.
    Normal,
    /// `manual-tumble`: turned round by half a turn where the sheet is turned
    /// over about its short edge.
    ManualTumble,
    /// `rotated`: turned round by half a turn where the sheet is turned over
    /// about its long edge.
    Rotated,
    /// `flipped`: its rows from the last where the sheet is turned over about
    /// its long edge, and its pixels from the right about the short one.
    Flipped,
}

/// The edge of the paper that goes into the printer first: the header's
/// `LeadingEdge` (4.3.2.3, Table 4). A bitmap's first row lies along it.
///
/// A page that is wider than it is long, which goes in by its long edge:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, PixelFormat, PwgRaster, RenderOptions};
/// use tinker_pdf::{PwgEdge, PwgError, PwgPage, PwgType};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
/// # let options = RenderOptions { format: PixelFormat::Gray8, ..RenderOptions::default() };
/// # let bitmap = page.render(&options);
/// let mut page = PwgPage::new(PwgType::from_keyword("sgray_8").ok_or("no such type")?, 72);
/// page.leading_edge = Some(PwgEdge::ShortEdgeFirst);
/// let refused = PwgRaster::new(1).add(&bitmap, &page);
/// assert_eq!(refused, Err(PwgError::LeadingEdge(PwgEdge::ShortEdgeFirst)));
/// page.leading_edge = Some(PwgEdge::LongEdgeFirst);
/// PwgRaster::new(1).add(&bitmap, &page)?;
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PwgEdge {
    /// The short one.
    ShortEdgeFirst,
    /// The long one.
    LongEdgeFirst,
}

/// Where the paper comes from: the header's `MediaPosition` (4.3.1.7,
/// Table 5).
///
/// The tray that a person chose, of those that the standard names and those that it numbers:
///
/// ```
/// use tinker_pdf::PwgMediaPosition;
///
/// let position = |tray: &str| match tray.strip_prefix("tray-").map(str::parse) {
///     Some(Ok(number)) => PwgMediaPosition::Tray(number),
///     _ if tray == "envelope" => PwgMediaPosition::Envelope,
///     _ => PwgMediaPosition::Auto,
/// };
/// assert_eq!(position("tray-3"), PwgMediaPosition::Tray(3));
/// assert_eq!(position("whichever"), PwgMediaPosition::default());
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PwgMediaPosition {
    /// What the printer selects by itself.
    #[default]
    Auto,
    /// The main source.
    Main,
    /// The alternate one.
    Alternate,
    /// The one of a large capacity.
    LargeCapacity,
    /// The manual feed.
    Manual,
    /// The feed for envelopes.
    Envelope,
    /// The source of discs.
    Disc,
    /// The source of photographic paper.
    Photo,
    /// The source of Hagaki cards.
    Hagaki,
    /// The main roll.
    MainRoll,
    /// The alternate roll.
    AlternateRoll,
    /// The source at the top.
    Top,
    /// The one in the middle.
    Middle,
    /// The one at the bottom.
    Bottom,
    /// The one at the side.
    Side,
    /// The one at the left.
    Left,
    /// The one at the right.
    Right,
    /// The one in the centre.
    Center,
    /// The one at the rear.
    Rear,
    /// The by-pass tray.
    ByPassTray,
    /// A tray by its number, 1 to 20.
    Tray(u8),
    /// A roll by its number, 1 to 10.
    Roll(u8),
}

impl PwgMediaPosition {
    /// The header's value; `None` for a tray or a roll of a number the
    /// standard has no value for.
    fn value(self) -> Option<u32> {
        Some(match self {
            PwgMediaPosition::Auto => 0,
            PwgMediaPosition::Main => 1,
            PwgMediaPosition::Alternate => 2,
            PwgMediaPosition::LargeCapacity => 3,
            PwgMediaPosition::Manual => 4,
            PwgMediaPosition::Envelope => 5,
            PwgMediaPosition::Disc => 6,
            PwgMediaPosition::Photo => 7,
            PwgMediaPosition::Hagaki => 8,
            PwgMediaPosition::MainRoll => 9,
            PwgMediaPosition::AlternateRoll => 10,
            PwgMediaPosition::Top => 11,
            PwgMediaPosition::Middle => 12,
            PwgMediaPosition::Bottom => 13,
            PwgMediaPosition::Side => 14,
            PwgMediaPosition::Left => 15,
            PwgMediaPosition::Right => 16,
            PwgMediaPosition::Center => 17,
            PwgMediaPosition::Rear => 18,
            PwgMediaPosition::ByPassTray => 19,
            PwgMediaPosition::Tray(number @ 1..=20) => 19 + u32::from(number),
            PwgMediaPosition::Roll(number @ 1..=10) => 39 + u32::from(number),
            PwgMediaPosition::Tray(_) | PwgMediaPosition::Roll(_) => return None,
        })
    }
}

/// Which way up a page is read: the header's `Orientation` (4.3.1.8,
/// Table 6).
///
/// A slide, which is read with its long side at the top:
///
/// ```
/// use tinker_pdf::PwgOrientation;
///
/// let orientation = |width: u32, height: u32| match width > height {
///     true => PwgOrientation::Landscape,
///     false => PwgOrientation::Portrait,
/// };
/// assert_eq!(orientation(1600, 900), PwgOrientation::Landscape);
/// assert_eq!(orientation(2480, 3508), PwgOrientation::default());
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PwgOrientation {
    /// As it lies.
    #[default]
    Portrait,
    /// Turned by a quarter, against the clock.
    Landscape,
    /// Turned by a half.
    ReversePortrait,
    /// Turned by a quarter, with the clock.
    ReverseLandscape,
}

/// How well a page is printed: the header's `PrintQuality` (4.3.1.9,
/// Table 7).
///
/// A draft for whoever only wants to see where the lines end:
///
/// ```
/// use tinker_pdf::{PwgPage, PwgQuality, PwgType};
///
/// let page = |is_draft: bool| -> Option<PwgPage> {
///     let resolution = if is_draft { 150 } else { 600 };
///     let mut page = PwgPage::new(PwgType::from_keyword("sgray_8")?, resolution);
///     page.quality = if is_draft { PwgQuality::Draft } else { PwgQuality::High };
///     Some(page)
/// };
/// let draft = page(true).ok_or("no such type")?;
/// assert_eq!((draft.quality, draft.feed_resolution), (PwgQuality::Draft, 150));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PwgQuality {
    /// As the printer does by itself.
    #[default]
    Default,
    /// Draft.
    Draft,
    /// Normal.
    Normal,
    /// High.
    High,
}

/// The part of a page that has something on it: the header's `ImageBoxLeft`,
/// `ImageBoxTop`, `ImageBoxRight` and `ImageBoxBottom` (4.3.2.9).
///
/// A page with a stamp in its corner, for a printer that goes no farther than there is something
/// to print:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, PixelFormat, RenderOptions};
/// use tinker_pdf::{PwgImageBox, PwgPage, PwgRaster, PwgType};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| page.raw(b"0 80 20 20 re f"));
/// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
/// # let options = RenderOptions { format: PixelFormat::Gray8, ..RenderOptions::default() };
/// # let bitmap = page.render(&options);
/// let written = |image_box| -> Result<Vec<u8>, Box<dyn std::error::Error>> {
///     let mut page = PwgPage::new(PwgType::from_keyword("sgray_8").ok_or("no such type")?, 72);
///     page.image_box = image_box;
///     let mut stream = PwgRaster::new(1);
///     stream.add(&bitmap, &page)?;
///     Ok(stream.finish()?)
/// };
/// assert_ne!(written(PwgImageBox::Measured)?, written(PwgImageBox::Unknown)?);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum PwgImageBox {
    /// Not said.
    #[default]
    Unknown,
    /// Found: the least rectangle that has every pixel in it that isn't paper.
    /// Of a page that has none, not said. A [`PwgSink`] holds the page's coded
    /// lines until its last band for it, since the header stands before them.
    Measured,
    /// This rectangle of the bitmap, as it is handed over.
    Stated(PixelRegion),
}

/// What a vendor of printers puts into a header: `VendorIdentifier`,
/// `VendorLength` and `VendorData` (4.3.2.11).
///
/// What a printer's own driver tells it beside what the standard has, and no more of it than
/// there is room for:
///
/// ```
/// # use tinker_pdf::{Bitmap, Document, DocumentBuilder, RenderOptions};
/// use tinker_pdf::{PwgError, PwgPage, PwgRaster, PwgType, PwgVendor};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
/// # let bitmap: Bitmap = page.render(&RenderOptions::default());
/// let mut page = PwgPage::new(PwgType::from_keyword("srgb_8").ok_or("no such type")?, 72);
/// page.vendor = Some(PwgVendor { identifier: 0x04B8, data: vec![1; 16] });
/// PwgRaster::new(1).add(&bitmap, &page)?;
/// page.vendor = Some(PwgVendor { identifier: 0x04B8, data: vec![1; 2000] });
/// assert_eq!(PwgRaster::new(1).add(&bitmap, &page), Err(PwgError::VendorData(2000)));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PwgVendor {
    /// The vendor's number, as the USB's.
    pub identifier: u16,
    /// Its data, 1 088 octets at most.
    pub data: Vec<u8>,
}

/// **What the header of a page of PWG Raster says** (4.3, Table 1), beside
/// what is read off the page's bitmap: its `Width`, `Height` and
/// `BytesPerLine`. Every other field is one of these, or for `TotalPageCount`
/// the stream's.
///
/// [`PwgPage::new`] has every field at what the standard calls the default, so
/// that the printer or the job decides. What a field says of the bitmap itself
/// is checked against it when the page is written.
///
/// Two copies on heavy paper, printed on both sides:
///
/// ```
/// use tinker_pdf::{PwgPage, PwgSides, PwgType};
///
/// let samples = PwgType::from_keyword("srgb_8").ok_or("no such type")?;
/// let mut page = PwgPage::new(samples, 600);
/// page.copies = 2;
/// page.sides = PwgSides::TwoSidedLongEdge;
/// page.page_size_name = "iso_a4_210x297mm".to_string();
/// page.media_weight = 160;
/// assert_eq!((page.cross_feed_resolution, page.feed_resolution), (600, 600));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct PwgPage {
    /// What the samples are: `ColorSpace`, `BitsPerColor`, `BitsPerPixel` and
    /// `NumColors`.
    pub samples: PwgType,
    /// `HWResolution`'s first: the pixels to an inch along a row.
    pub cross_feed_resolution: u32,
    /// `HWResolution`'s second: the rows to an inch.
    pub feed_resolution: u32,
    /// How a bitmap becomes bits, for a type that has one bit a sample. A
    /// [`Bilevel`] is halftoned already.
    pub screening: Screening,
    /// `Duplex` and `Tumble`.
    pub sides: PwgSides,
    /// For a page on the back of a sheet, how the printer takes one:
    /// `CrossFeedTransform` and `FeedTransform`. `None` for a front.
    pub back: Option<PwgSheetBack>,
    /// `PageSize`: the page's width and length in points, as the bitmap lies;
    /// `None` for what the bitmap comes to at its resolution, and twice 0 for
    /// the media the printer has by default.
    pub page_size: Option<[u32; 2]>,
    /// `PageSizeName`: the paper by the name PWG 5101.1 gives it, as
    /// `iso_a4_210x297mm`; empty for the printer's default. A name that says a
    /// size has to say the bitmap's.
    pub page_size_name: String,
    /// `LeadingEdge`; `None` for the edge the bitmap's rows lie along.
    pub leading_edge: Option<PwgEdge>,
    /// `Orientation`.
    pub orientation: PwgOrientation,
    /// `MediaColor`; empty for the default.
    pub media_color: String,
    /// `MediaType`; empty for the default.
    pub media_type: String,
    /// `MediaPosition`.
    pub media_position: PwgMediaPosition,
    /// `MediaWeightMetric`, in grams for a square metre; 0 for the default.
    pub media_weight: u32,
    /// `NumCopies`; 0 for the default.
    pub copies: u32,
    /// `CutMedia`.
    pub cut_media: PwgWhen,
    /// `Jog`: when the pages in the output bin are set off from each other.
    pub jog: PwgWhen,
    /// `InsertSheet`: whether a blank sheet goes before the page.
    pub insert_sheet: bool,
    /// `PrintQuality`.
    pub quality: PwgQuality,
    /// `PrintContentOptimize`, as `photo` or `text`; empty for the default.
    pub print_content_optimize: String,
    /// `RenderingIntent`, as `perceptual` or `relative-bpc`; empty for the
    /// default.
    pub rendering_intent: String,
    /// `ImageBoxLeft`, `ImageBoxTop`, `ImageBoxRight` and `ImageBoxBottom`.
    pub image_box: PwgImageBox,
    /// `AlternatePrimary`: the sRGB colour that a page of one colour is
    /// printed in, black if nothing is said.
    pub alternate_primary: [u8; 3],
    /// `VendorIdentifier`, `VendorLength` and `VendorData`.
    pub vendor: Option<PwgVendor>,
}

impl PwgPage {
    /// A page of `samples` at `resolution` pixels to an inch both ways, on one
    /// side of a sheet, and everything else at its default.
    #[must_use]
    pub fn new(samples: PwgType, resolution: u32) -> PwgPage {
        PwgPage {
            samples,
            cross_feed_resolution: resolution,
            feed_resolution: resolution,
            screening: Screening::OrderedDither,
            sides: PwgSides::default(),
            back: None,
            page_size: None,
            page_size_name: String::new(),
            leading_edge: None,
            orientation: PwgOrientation::default(),
            media_color: String::new(),
            media_type: String::new(),
            media_position: PwgMediaPosition::default(),
            media_weight: 0,
            copies: 0,
            cut_media: PwgWhen::default(),
            jog: PwgWhen::default(),
            insert_sheet: false,
            quality: PwgQuality::default(),
            print_content_optimize: String::new(),
            rendering_intent: String::new(),
            image_box: PwgImageBox::default(),
            alternate_primary: [0; 3],
            vendor: None,
        }
    }

    /// `CrossFeedTransform` and `FeedTransform` (4.3.2.8, Table 9), each
    /// whether it is reversed.
    fn turned(&self) -> (bool, bool) {
        match (self.sides, self.back) {
            (PwgSides::OneSided, _) | (_, None | Some(PwgSheetBack::Normal)) => (false, false),
            (PwgSides::TwoSidedLongEdge, Some(PwgSheetBack::Flipped)) => (false, true),
            (PwgSides::TwoSidedLongEdge, Some(PwgSheetBack::ManualTumble)) => (false, false),
            (PwgSides::TwoSidedLongEdge, Some(PwgSheetBack::Rotated)) => (true, true),
            (PwgSides::TwoSidedShortEdge, Some(PwgSheetBack::Flipped)) => (true, false),
            (PwgSides::TwoSidedShortEdge, Some(PwgSheetBack::ManualTumble)) => (true, true),
            (PwgSides::TwoSidedShortEdge, Some(PwgSheetBack::Rotated)) => (false, false),
        }
    }
}

/// Why a page was not written into a stream of PWG Raster, or a stream not
/// finished. Nothing of the page is in the stream.
///
/// What is wrong with a stream that a printer would wait for the rest of:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, RenderOptions};
/// use tinker_pdf::{PwgError, PwgPage, PwgRaster, PwgType};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
/// # let bitmap = page.render(&RenderOptions::default());
/// let page = PwgPage::new(PwgType::from_keyword("srgb_8").ok_or("no such type")?, 72);
/// let mut stream = PwgRaster::new(2);
/// stream.add(&bitmap, &page)?;
/// let told = match stream.finish() {
///     Err(PwgError::Pages { stated, written }) => format!("{written} of {stated} pages"),
///     Err(other) => other.to_string(),
///     Ok(_) => "done".to_string(),
/// };
/// assert_eq!(told, "1 of 2 pages");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum PwgError {
    /// The standard has no such type of samples (Table 12).
    ///
    /// Remedy: name a type of samples of the standard's Table 12.
    Type(PwgType),
    /// The page has no pixels, or fewer than it says, or lines longer than a
    /// header can say.
    ///
    /// Remedy: give a whole bitmap that has pixels.
    Picture,
    /// The page's samples aren't of the type its header has, and aren't made
    /// into it: a bitmap of eight bits for one of sixteen, a destination's
    /// values for a space they aren't values of, plates of other colorants.
    ///
    /// Remedy: render the page in the format that the type of samples is of, or
    /// name the type of the bitmap.
    Samples(PwgType),
    /// A resolution of nothing.
    ///
    /// Remedy: give a resolution of 1 or more to the inch.
    Resolution,
    /// The size that is stated, in points or by a media name, isn't the
    /// bitmap's at its resolution, which is `bitmap`.
    ///
    /// Remedy: state the size that the bitmap has at that resolution, or render
    /// the page at that size.
    PageSize {
        /// What the bitmap comes to, in points.
        bitmap: [u32; 2],
    },
    /// The edge that is stated isn't the one the bitmap's rows lie along.
    ///
    /// Remedy: state the edge that the bitmap's rows lie along, or render the
    /// page turned.
    LeadingEdge(PwgEdge),
    /// The image box that is stated has nothing in it, or isn't inside the
    /// bitmap.
    ///
    /// Remedy: give a box inside the bitmap that has an area, or none.
    ImageBox(PixelRegion),
    /// A colour to print in place of black, for a page of several colours.
    ///
    /// Remedy: leave the colour out for a page that has colours.
    AlternatePrimary([u8; 3]),
    /// A text longer than 63 characters, or with one that isn't ASCII's or is
    /// NUL: which field.
    ///
    /// Remedy: write 63 characters of ASCII at the most.
    Text(&'static str),
    /// A tray or a roll of a number the standard has no value for.
    ///
    /// Remedy: name a tray that the standard has a value for.
    MediaPosition(PwgMediaPosition),
    /// More vendor data than a header has room for: how many octets.
    ///
    /// Remedy: send less of the vendor's data.
    VendorData(usize),
    /// The stream has another number of pages than its headers say.
    ///
    /// Remedy: write as many pages as the header says, or say none.
    Pages {
        /// What the headers say.
        stated: u32,
        /// How many pages there are.
        written: u32,
    },
}

impl core::fmt::Display for PwgError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let named = |samples: &PwgType| {
            samples.keyword().unwrap_or_else(|| {
                format!(
                    "{:?} at {} bits",
                    samples.color_space, samples.bits_per_color
                )
            })
        };
        match self {
            PwgError::Type(samples) => {
                write!(f, "PWG Raster has no samples of {}", named(samples))
            }
            PwgError::Picture => f.write_str("the page is no picture a header can describe"),
            PwgError::Samples(samples) => {
                write!(f, "the page's samples are not those of {}", named(samples))
            }
            PwgError::Resolution => f.write_str("a resolution of no pixels to an inch"),
            PwgError::PageSize {
                bitmap: [width, length],
            } => write!(
                f,
                "the size that is stated is not the bitmap's, {width} by {length} points"
            ),
            PwgError::LeadingEdge(edge) => write!(
                f,
                "the bitmap's rows lie along another edge than {}",
                match edge {
                    PwgEdge::ShortEdgeFirst => "the short one",
                    PwgEdge::LongEdgeFirst => "the long one",
                }
            ),
            PwgError::ImageBox(region) => write!(
                f,
                "the image box {} {} {} {} is not one of the bitmap",
                region.x, region.y, region.width, region.height
            ),
            PwgError::AlternatePrimary([r, g, b]) => write!(
                f,
                "a page of several colours is not printed in #{r:02x}{g:02x}{b:02x}"
            ),
            PwgError::Text(field) => {
                write!(f, "{field} is not a text of up to {TEXT} ASCII characters")
            }
            PwgError::MediaPosition(position) => {
                write!(f, "PWG Raster has no value for {position:?}")
            }
            PwgError::VendorData(octets) => {
                write!(
                    f,
                    "{octets} octets of vendor data, past the {VENDOR} there is room for"
                )
            }
            PwgError::Pages { stated, written } => {
                write!(
                    f,
                    "the stream has {written} pages and its headers say {stated}"
                )
            }
        }
    }
}

impl std::error::Error for PwgError {}

// ---- the header ---------------------------------------------------------------

/// A page's description held to its bitmap: what is left to be found out is
/// the image box.
struct Checked<'a> {
    page: &'a PwgPage,
    width: u32,
    height: u32,
    bytes_per_line: u32,
    page_size: [u32; 2],
    leading_edge: PwgEdge,
    position: u32,
}

impl<'a> Checked<'a> {
    /// `page` for a bitmap of `width` by `height` pixels.
    fn new(page: &'a PwgPage, width: u32, height: u32) -> Result<Checked<'a>, PwgError> {
        let samples = page.samples;
        if !samples.is_listed() {
            return Err(PwgError::Type(samples));
        }
        if width == 0 || height == 0 {
            return Err(PwgError::Picture);
        }
        let (across, down) = (page.cross_feed_resolution, page.feed_resolution);
        if across == 0 || down == 0 {
            return Err(PwgError::Resolution);
        }
        // 4.3.2.6.
        let bits = u64::from(width) * u64::from(samples.bits_per_pixel());
        let bytes_per_line = u32::try_from(bits.div_ceil(8)).map_err(|_| PwgError::Picture)?;
        for (field, text) in [
            ("MediaColor", &page.media_color),
            ("MediaType", &page.media_type),
            ("PrintContentOptimize", &page.print_content_optimize),
            ("RenderingIntent", &page.rendering_intent),
            ("PageSizeName", &page.page_size_name),
        ] {
            let plain = text.bytes().all(|b| b.is_ascii() && b != 0);
            if text.len() > TEXT || !plain {
                return Err(PwgError::Text(field));
            }
        }
        let sides = [
            Side {
                pixels: width,
                resolution: across,
            },
            Side {
                pixels: height,
                resolution: down,
            },
        ];
        let bitmap = sides.map(Side::points);
        let wrong = Err(PwgError::PageSize { bitmap });
        let page_size = match page.page_size {
            None => bitmap,
            Some([0, 0]) => [0, 0],
            Some(stated) => {
                let agrees = |(side, stated): (Side, u32)| side.is(f64::from(stated));
                if !sides.into_iter().zip(stated).all(agrees) {
                    return wrong;
                }
                stated
            }
        };
        if let Some([one, other]) = named_size(&page.page_size_name) {
            let [cross, feed] = sides;
            let lies = (cross.is(one) && feed.is(other)) || (cross.is(other) && feed.is(one));
            if !lies {
                return wrong;
            }
        }
        // The first row lies along the edge that goes in first, so the edge is
        // the short one where the bitmap is taller than it is wide.
        let (cross, feed) = (
            u64::from(width) * u64::from(down),
            u64::from(height) * u64::from(across),
        );
        let leading_edge = match page.leading_edge {
            None if cross > feed => PwgEdge::LongEdgeFirst,
            None => PwgEdge::ShortEdgeFirst,
            Some(edge) => {
                let lies = match edge {
                    PwgEdge::ShortEdgeFirst => cross <= feed,
                    PwgEdge::LongEdgeFirst => cross >= feed,
                };
                if !lies {
                    return Err(PwgError::LeadingEdge(edge));
                }
                edge
            }
        };
        if let PwgImageBox::Stated(region) = page.image_box {
            let ends = |at: u32, size: u32, limit: u32| {
                size > 0 && at.checked_add(size).is_some_and(|end| end <= limit)
            };
            if !ends(region.x, region.width, width) || !ends(region.y, region.height, height) {
                return Err(PwgError::ImageBox(region));
            }
        }
        if page.alternate_primary != [0; 3] && samples.color_space.colors() != 1 {
            return Err(PwgError::AlternatePrimary(page.alternate_primary));
        }
        let position = page
            .media_position
            .value()
            .ok_or(PwgError::MediaPosition(page.media_position))?;
        if let Some(vendor) = &page.vendor {
            if vendor.data.len() > VENDOR {
                return Err(PwgError::VendorData(vendor.data.len()));
            }
        }
        Ok(Checked {
            page,
            width,
            height,
            bytes_per_line,
            page_size,
            leading_edge,
            position,
        })
    }

    /// The image box that is written, `[left, top, right, bottom]`, from the
    /// one found among the rows as they were handed over.
    fn image_box(&self, found: Option<PixelRegion>) -> [u32; 4] {
        let region = match self.page.image_box {
            PwgImageBox::Unknown => None,
            PwgImageBox::Measured => found,
            PwgImageBox::Stated(region) => Some(region),
        };
        let Some(PixelRegion {
            x,
            y,
            width,
            height,
        }) = region
        else {
            return [0; 4];
        };
        // Of the bitmap as it is written (4.3.2.9).
        let turn = |reversed: bool, at: u32, size: u32, whole: u32| {
            let end = at.saturating_add(size);
            if reversed {
                (whole.saturating_sub(end), whole.saturating_sub(at))
            } else {
                (at, end)
            }
        };
        let (cross, feed) = self.page.turned();
        let (left, right) = turn(cross, x, width, self.width);
        let (top, bottom) = turn(feed, y, height, self.height);
        [left, top, right, bottom]
    }

    /// The header (Table 1) in a stream of `total` pages.
    fn header(&self, total: u32, image_box: [u32; 4]) -> Vec<u8> {
        let page = self.page;
        let samples = page.samples;
        let mut header = Header(vec![0; HEADER]);
        header.text(0, "PwgRaster");
        header.text(64, &page.media_color);
        header.text(128, &page.media_type);
        header.text(192, &page.print_content_optimize);
        header.number(268, page.cut_media as u32);
        header.number(272, u32::from(page.sides != PwgSides::OneSided));
        header.number(276, page.cross_feed_resolution);
        header.number(280, page.feed_resolution);
        header.number(300, u32::from(page.insert_sheet));
        header.number(304, page.jog as u32);
        header.number(308, self.leading_edge as u32);
        header.number(324, self.position);
        header.number(328, page.media_weight);
        header.number(340, page.copies);
        header.number(344, page.orientation as u32);
        let [width, length] = self.page_size;
        header.number(352, width);
        header.number(356, length);
        header.number(368, u32::from(page.sides == PwgSides::TwoSidedShortEdge));
        header.number(372, self.width);
        header.number(376, self.height);
        header.number(384, u32::from(samples.bits_per_color));
        header.number(388, samples.bits_per_pixel());
        header.number(392, self.bytes_per_line);
        // 396, `ColorOrder`: chunky, the one there is, is 0 (Table 2).
        header.number(400, samples.color_space.value());
        header.number(420, samples.color_space.colors());
        header.number(452, total);
        let (cross, feed) = page.turned();
        let way = |reversed: bool| if reversed { -1i32 as u32 } else { 1 };
        header.number(456, way(cross));
        header.number(460, way(feed));
        for (at, edge) in (464..).step_by(4).zip(image_box) {
            header.number(at, edge);
        }
        let [r, g, b] = page.alternate_primary;
        header.number(480, u32::from_be_bytes([0, r, g, b]));
        header.number(
            484,
            match page.quality {
                PwgQuality::Default => 0,
                PwgQuality::Draft => 3,
                PwgQuality::Normal => 4,
                PwgQuality::High => 5,
            },
        );
        if let Some(vendor) = &page.vendor {
            header.number(508, u32::from(vendor.identifier));
            header.number(512, vendor.data.len() as u32);
            header.octets(516, &vendor.data);
        }
        header.text(1668, &page.rendering_intent);
        header.text(1732, &page.page_size_name);
        header.0
    }
}

/// A header being filled in, every field of it 0 before.
struct Header(Vec<u8>);

impl Header {
    fn octets(&mut self, at: usize, octets: &[u8]) {
        for (slot, octet) in self.0.iter_mut().skip(at).zip(octets) {
            *slot = *octet;
        }
    }

    fn number(&mut self, at: usize, value: u32) {
        self.octets(at, &value.to_be_bytes());
    }

    /// A `CString`: `text`, whose length and characters are checked, and the
    /// NULs that are there.
    fn text(&mut self, at: usize, text: &str) {
        self.octets(at, text.as_bytes());
    }
}

/// One side of a bitmap: its pixels and how many of them go to an inch.
#[derive(Clone, Copy)]
struct Side {
    pixels: u32,
    resolution: u32,
}

impl Side {
    /// The side in whole points, the nearest, and no less than one.
    fn points(self) -> u32 {
        let twice = 2 * u64::from(self.resolution);
        let points = (u64::from(self.pixels) * 144 + u64::from(self.resolution)) / twice;
        u32::try_from(points).unwrap_or(u32::MAX).max(1)
    }

    /// Whether the side is `points` long: within a point, which a size in
    /// whole points is rounded by, and the pixel a render rounds by.
    fn is(self, points: f64) -> bool {
        let pixel = 72.0 / f64::from(self.resolution);
        (f64::from(self.pixels) * pixel - points).abs() <= 1.0 + pixel
    }
}

/// The two sides in points that a media size's name says (PWG 5101.1, 5.1):
/// the last part of `iso_a4_210x297mm`. `None` for a name that says none, and
/// for one that says something else than a sheet's size: a roll's width, a
/// disc's diameters, a choice of names, a limit (5.1.8).
fn named_size(name: &str) -> Option<[f64; 2]> {
    let mut parts = name.splitn(3, '_');
    let (class, size, sides) = (parts.next()?, parts.next()?, parts.next()?);
    let limit = size.split('.').next()?;
    if matches!(class, "roll" | "disc" | "choice") || matches!(limit, "min" | "max" | "current") {
        return None;
    }
    let (sides, points) = match (sides.strip_suffix("in"), sides.strip_suffix("mm")) {
        (Some(sides), _) => (sides, 72.0),
        (_, Some(sides)) => (sides, 72.0 / 25.4),
        _ => return None,
    };
    let (width, length) = sides.split_once('x')?;
    let read = |side: &str| -> Option<f64> {
        let plain = side.bytes().all(|b| b.is_ascii_digit() || b == b'.');
        let value: f64 = side.parse().ok().filter(|_| plain)?;
        (value > 0.0).then_some(value * points)
    };
    Some([read(width)?, read(length)?])
}

// ---- the samples --------------------------------------------------------------

/// The rows of a bitmap made into samples of a type, one at a time.
struct Rows {
    samples: PwgType,
    /// The rows as they are handed over: one of them.
    layout: Layout,
    /// Whether the components are a destination's values, written as they are.
    device: bool,
    /// The halftone of a type that has one bit a sample.
    halftone: Option<Converter>,
    /// The last colour that was taken into Adobe RGB, and what it came to: a
    /// page has long runs of one.
    last: Option<([u32; 3], [u32; 3])>,
}

impl Rows {
    /// Rows of `samples` from a bitmap of `layout`'s format and width whose
    /// components are `space`'s.
    fn new(page: &PwgPage, layout: &Layout, space: &BitmapSpace) -> Result<Rows, PwgError> {
        let samples = page.samples;
        let wrong = PwgError::Samples(samples);
        let format = layout.format.narrow();
        let wide = layout.format.is_wide();
        let light = !matches!(format, PixelFormat::CmykA8);
        if matches!(format, PixelFormat::Plates { .. })
            || matches!(samples.color_space, PwgColorSpace::Device(_))
            // Sixteen bits are written of a bitmap that has them, and Lab has
            // none here: no render hands it back.
            || (samples.bits_per_color == 16 && (!wide || format == PixelFormat::LabA8))
        {
            return Err(wrong);
        }
        if let BitmapSpace::Device {
            data_space,
            profile,
        } = space
        {
            let grey = matches!(format, PixelFormat::Gray8 | PixelFormat::GrayA8);
            let held = match (data_space, samples.color_space) {
                (b"GRAY", PwgColorSpace::Black) => grey,
                (b"GRAY", PwgColorSpace::Sgray) => grey && is_of(Encoding::Srgb, profile),
                (b"RGB ", PwgColorSpace::Rgb) => light && !grey,
                (b"RGB ", PwgColorSpace::Srgb) => light && !grey && is_of(Encoding::Srgb, profile),
                (b"RGB ", PwgColorSpace::AdobeRgb) => {
                    light && !grey && is_of(Encoding::AdobeRgb, profile)
                }
                (b"CMYK", PwgColorSpace::Cmyk) => !light,
                _ => false,
            };
            if !held {
                return Err(wrong);
            }
        }
        // One row of them, with nothing between it and the next.
        let row = (layout.width as usize).checked_mul(layout.format.pixel_bytes());
        let layout = Layout {
            height: 1,
            stride: row.ok_or(PwgError::Picture)?,
            ..*layout
        };
        let grey = Layout {
            format: PixelFormat::Gray8,
            width: layout.width,
            height: 1,
            stride: layout.width as usize,
            premultiplied: false,
        };
        let halftone = (samples.bits_per_color == 1)
            .then(|| Converter::new(NetpbmKind::Pbm(page.screening), &grey, &BitmapSpace::Srgb))
            .flatten();
        Ok(Rows {
            samples,
            layout,
            device: matches!(space, BitmapSpace::Device { .. }),
            halftone,
            last: None,
        })
    }

    /// The next row, `data` beginning at its first octet, as the page has it;
    /// `None` where the row isn't all there.
    fn next(&mut self, data: &[u8]) -> Option<Vec<u8>> {
        let one = self.layout;
        let data = data.get(..one.stride)?;
        // Down to eight bits first where they are what is written: the top
        // bytes of a wide render are the narrow one's.
        let deep = self.samples.bits_per_color == 16;
        let (narrow, bytes);
        let (layout, data) = if one.format.is_wide() && !deep {
            (narrow, bytes) = top_bytes(&one, data)?;
            (&narrow, bytes.as_slice())
        } else {
            (&one, data)
        };
        // Lab has no paper of its own to stand on: its light has.
        let lab;
        let (layout, data) = if layout.format == PixelFormat::LabA8 {
            lab = toolbox::convert(layout, data, PixelFormat::Rgba8, false)?;
            (&lab.0, lab.1.as_slice())
        } else {
            (layout, data)
        };
        let (from, row) = on_paper(layout, data);
        let space = self.samples.color_space;
        let to = match space {
            PwgColorSpace::Black | PwgColorSpace::Sgray => PixelFormat::Gray8,
            PwgColorSpace::Srgb | PwgColorSpace::AdobeRgb | PwgColorSpace::Rgb => PixelFormat::Rgb8,
            PwgColorSpace::Cmyk => PixelFormat::CmykA8,
            PwgColorSpace::Device(_) => return None,
        };
        let mut row = across(row, layout.width, from, to, deep);
        match space {
            _ if self.halftone.is_some() => {
                let grey = Layout {
                    format: PixelFormat::Gray8,
                    width: layout.width,
                    height: 1,
                    stride: row.len(),
                    premultiplied: false,
                };
                let bits = self.halftone.as_mut()?.next(&grey, &row)?.data.into_owned();
                return Some(bits_of(space, bits));
            }
            // Ink is what the light leaves out.
            PwgColorSpace::Black => row.iter_mut().for_each(|octet| *octet = !*octet),
            PwgColorSpace::AdobeRgb if !self.device => self.encode_adobe(&mut row, deep),
            _ => {}
        }
        Some(row)
    }

    /// A row of sRGB, at eight bits or sixteen, as Adobe RGB (1998).
    fn encode_adobe(&mut self, row: &mut [u8], deep: bool) {
        let depth = Depth::of(deep);
        for pixel in row.chunks_exact_mut(3 * depth.octets) {
            let from = [0, 1, 2].map(|i| depth.sample(pixel, i));
            let to = match self.last {
                Some((held, made)) if held == from => made,
                _ => {
                    let scaled = from.map(|v| f64::from(v) / f64::from(depth.most));
                    srgb_to_adobe_rgb(scaled).map(|v| (v * f64::from(depth.most) + 0.5) as u32)
                }
            };
            self.last = Some((from, to));
            for (i, value) in to.into_iter().enumerate() {
                depth.set(pixel, i, value);
            }
        }
    }
}

/// Whether a sample has eight bits or sixteen, and how one stands in a row.
#[derive(Clone, Copy)]
struct Depth {
    octets: usize,
    most: u32,
}

impl Depth {
    fn of(deep: bool) -> Depth {
        if deep {
            Depth {
                octets: 2,
                most: 65_535,
            }
        } else {
            Depth {
                octets: 1,
                most: 255,
            }
        }
    }

    /// The sample at `i`, the more significant octet first.
    fn sample(self, pixel: &[u8], i: usize) -> u32 {
        pixel
            .iter()
            .skip(i * self.octets)
            .take(self.octets)
            .fold(0, |value, octet| value << 8 | u32::from(*octet))
    }

    fn set(self, pixel: &mut [u8], i: usize, value: u32) {
        let [_, _, high, low] = value.min(self.most).to_be_bytes();
        let octets = if self.octets == 2 {
            [high, low]
        } else {
            [low, 0]
        };
        let slots = pixel.iter_mut().skip(i * self.octets).take(self.octets);
        for (slot, octet) in slots.zip(octets) {
            *slot = octet;
        }
    }
}

/// A row with nothing left open: each pixel laid on paper by its alpha, which
/// is dropped, its light red first. Hands back the format the samples are of,
/// at eight bits: `Gray8`, `Rgb8`, or `CmykA8` for four inks and no alpha.
fn on_paper(layout: &Layout, data: &[u8]) -> (PixelFormat, Vec<u8>) {
    let format = layout.format.narrow();
    let depth = Depth::of(layout.format.is_wide());
    let (to, order): (_, &[usize]) = match format {
        PixelFormat::Gray8 | PixelFormat::GrayA8 => (PixelFormat::Gray8, &[0]),
        PixelFormat::Bgr8 | PixelFormat::Bgra8 => (PixelFormat::Rgb8, &[2, 1, 0]),
        PixelFormat::CmykA8 => (PixelFormat::CmykA8, &[0, 1, 2, 3]),
        _ => (PixelFormat::Rgb8, &[0, 1, 2]),
    };
    let ink = format == PixelFormat::CmykA8;
    let most = depth.most;
    let mut out = vec![0; layout.width as usize * order.len() * depth.octets];
    let pixels = data.chunks_exact(layout.format.pixel_bytes());
    for (pixel, laid) in pixels.zip(out.chunks_exact_mut(order.len() * depth.octets)) {
        let alpha = if format.has_alpha() {
            depth.sample(pixel, order.len())
        } else {
            most
        };
        for (i, from) in order.iter().enumerate() {
            let sample = depth.sample(pixel, *from);
            // What covers the paper, of the ink or of the light it takes away.
            let taken = if ink { sample } else { most - sample };
            let taken = if alpha == most {
                taken
            } else if !layout.premultiplied {
                ((u64::from(taken) * u64::from(alpha) + u64::from(most / 2)) / u64::from(most))
                    as u32
            } else if ink {
                sample
            } else {
                // `s·a` is the light that is there, and `1 − a` the paper's.
                alpha.saturating_sub(sample)
            };
            depth.set(laid, i, if ink { taken } else { most - taken });
        }
    }
    (to, out)
}

/// A row of opaque samples of `from` as samples of `to`, each one of
/// `on_paper`'s three formats, re-expressed as [`Canvas::extract`] does.
fn across(row: Vec<u8>, width: u32, from: PixelFormat, to: PixelFormat, deep: bool) -> Vec<u8> {
    if from == to {
        return row;
    }
    let depth = Depth::of(deep);
    let wide = |format: PixelFormat| match (format, deep) {
        (PixelFormat::Gray8, true) => PixelFormat::Gray16,
        (PixelFormat::Rgb8, true) => PixelFormat::Rgb16,
        (PixelFormat::CmykA8, true) => PixelFormat::CmykA16,
        (format, _) => format,
    };
    // Four inks have an alpha beside them in a canvas.
    let inks = 4 * depth.octets;
    let mut canvas = Canvas::new(width, 1, wide(from), Color::WHITE);
    if from == PixelFormat::CmykA8 {
        let pixels = canvas.data.chunks_exact_mut(inks + depth.octets);
        for (pixel, inked) in pixels.zip(row.chunks_exact(inks)) {
            for (slot, octet) in pixel.iter_mut().zip(inked) {
                *slot = *octet;
            }
        }
    } else {
        canvas.data = row;
    }
    let made = canvas.extract((0, 0), width, 1, wide(to)).data;
    if to != PixelFormat::CmykA8 {
        return made;
    }
    let mut row = Vec::with_capacity(width as usize * inks);
    for pixel in made.chunks_exact(inks + depth.octets) {
        row.extend(pixel.iter().take(inks));
    }
    row
}

/// A row of bits, 1 black, as `space` has them: device black's are, and those
/// of sRGB's grey are the other way about, the bits past the last pixel white
/// in both.
fn bits_of(space: PwgColorSpace, mut bits: Vec<u8>) -> Vec<u8> {
    if space == PwgColorSpace::Sgray {
        bits.iter_mut().for_each(|octet| *octet = !*octet);
    }
    bits
}

/// Whether the values of a destination of `profile` are those of `encoding`.
fn is_of(encoding: Encoding, profile: &[u8]) -> bool {
    Profile::parse(profile).is_ok_and(|profile| encoding.is_of(&profile))
}

// ---- the lines ----------------------------------------------------------------

/// The lines of a page coded as they come (4.4), those that are finished held
/// until they are taken.
struct Lines {
    /// The octets a run counts by.
    unit: usize,
    /// Pixels across, and the bits of one.
    width: usize,
    bits: usize,
    /// Whether a row is written from its right end, and the rows from the last.
    turned: (bool, bool),
    /// The row that is repeated so far, and how often.
    row: Vec<u8>,
    count: u32,
    /// Each line that is finished: how many rows are alike, and where its
    /// codes end in `coded`.
    lines: Vec<(u32, usize)>,
    coded: Vec<u8>,
    /// What isn't paper, of the rows as they were handed over: the rows from
    /// the first that has something, and the pixels.
    found: Option<Found>,
    /// Whether that is asked, and what paper is.
    paper: Option<u8>,
    rows: u32,
}

/// The rows and the pixels something was found in, each from the first to
/// after the last.
#[derive(Clone, Copy)]
struct Found {
    top: u32,
    bottom: u32,
    left: u32,
    right: u32,
}

impl Lines {
    fn new(page: &PwgPage, width: u32) -> Lines {
        let samples = page.samples;
        let paper = if samples.color_space.is_ink() {
            0
        } else {
            0xFF
        };
        Lines {
            unit: samples.unit(),
            width: width as usize,
            bits: samples.bits_per_pixel() as usize,
            turned: page.turned(),
            row: Vec::new(),
            count: 0,
            lines: Vec::new(),
            coded: Vec::new(),
            found: None,
            paper: (page.image_box == PwgImageBox::Measured).then_some(paper),
            rows: 0,
        }
    }

    /// Whether the lines can be written as they are finished: in the order
    /// they come, under a header that says no more than is known.
    fn is_streamed(&self) -> bool {
        !self.turned.1 && self.paper.is_none()
    }

    /// The next row.
    fn push(&mut self, mut row: Vec<u8>) {
        if let Some(paper) = self.paper {
            if let Some((left, right)) = self.inked(&row, paper) {
                let found = self.found.get_or_insert(Found {
                    top: self.rows,
                    bottom: 0,
                    left,
                    right,
                });
                found.bottom = self.rows + 1;
                found.left = found.left.min(left);
                found.right = found.right.max(right);
            }
        }
        self.rows = self.rows.saturating_add(1);
        if self.turned.0 {
            row = self.mirrored(&row);
        }
        if self.count > 0 && self.row == row {
            self.count += 1;
            return;
        }
        self.close();
        self.row = row;
        self.count = 1;
    }

    /// The first pixel of a row that isn't `paper`, and the one after the last.
    fn inked(&self, row: &[u8], paper: u8) -> Option<(u32, u32)> {
        let is = |octet: &u8| *octet != paper;
        let (first, last) = (row.iter().position(is)?, row.iter().rposition(is)?);
        let (left, right) = if self.bits == 1 {
            let marked = |at: usize| row.get(at).map_or(0, |octet| octet ^ paper);
            (
                first * 8 + marked(first).leading_zeros() as usize,
                last * 8 + 8 - marked(last).trailing_zeros() as usize,
            )
        } else {
            (first / self.unit, last / self.unit + 1)
        };
        Some((left as u32, right.min(self.width) as u32))
    }

    /// A row from its right end.
    fn mirrored(&self, row: &[u8]) -> Vec<u8> {
        if self.bits > 1 {
            return row
                .chunks_exact(self.unit)
                .rev()
                .flatten()
                .copied()
                .collect();
        }
        // The bits past the last pixel, which are paper, stay past it.
        let mut out = row.to_vec();
        for x in 0..self.width {
            let from = self.width - 1 - x;
            let bit = row
                .get(from / 8)
                .is_some_and(|b| b & (0x80 >> (from % 8)) != 0);
            if let Some(slot) = out.get_mut(x / 8) {
                let mask = 0x80u8 >> (x % 8);
                *slot = if bit { *slot | mask } else { *slot & !mask };
            }
        }
        out
    }

    /// Codes the row that is held.
    fn close(&mut self) {
        if self.count == 0 {
            return;
        }
        coded_row(&self.row, self.unit, &mut self.coded);
        self.lines.push((self.count, self.coded.len()));
        self.count = 0;
    }

    /// Takes what is finished: every line in the order it is written, one of
    /// more than 256 rows as several.
    fn take(&mut self, out: &mut Vec<u8>) {
        let mut from = 0;
        let mut placed = Vec::with_capacity(self.lines.len());
        for (count, end) in self.lines.drain(..) {
            placed.push((count, from..end));
            from = end;
        }
        if self.turned.1 {
            placed.reverse();
        }
        for (mut count, codes) in placed {
            let codes = self.coded.get(codes).unwrap_or_default();
            while count > 0 {
                let rows = count.min(256);
                out.push((rows - 1) as u8);
                out.extend_from_slice(codes);
                count -= rows;
            }
        }
        self.coded.clear();
    }

    /// What was found that isn't paper.
    fn measured(&self) -> Option<PixelRegion> {
        self.found.map(|found| PixelRegion {
            x: found.left,
            y: found.top,
            width: found.right - found.left,
            height: found.bottom - found.top,
        })
    }
}

/// The codes of one row (4.4): 1 to 128 pixels alike as their number less one
/// and the pixel, and 2 to 128 that aren't as 257 less their number and the
/// pixels. Two alike among others that aren't stay with them where a pixel is
/// one octet, since the run would be no shorter.
fn coded_row(row: &[u8], unit: usize, out: &mut Vec<u8>) {
    let pixel = |i: usize| row.get(i * unit..(i + 1) * unit);
    let pixels = row.len() / unit;
    // How many pixels from `i` on are alike, up to the most one code counts.
    let alike = |i: usize| {
        let first = pixel(i);
        (i + 1..pixels.min(i + 128))
            .take_while(|at| pixel(*at) == first)
            .count()
            + 1
    };
    let worth = if unit == 1 { 3 } else { 2 };
    let mut at = 0;
    while at < pixels {
        let run = alike(at);
        let mut end = at + run;
        let mut literal = false;
        if run < worth {
            while end < pixels && end - at < 128 {
                let next = alike(end);
                if next >= worth {
                    break;
                }
                end = (end + next).min(at + 128);
                literal = true;
            }
        }
        let count = end - at;
        let codes = if literal {
            out.push((257 - count) as u8);
            row.get(at * unit..end * unit)
        } else {
            out.push((count - 1) as u8);
            pixel(at)
        };
        out.extend_from_slice(codes.unwrap_or_default());
        at = end;
    }
}

// ---- the stream ---------------------------------------------------------------

/// **A stream of PWG Raster** in memory (4.1): the word it begins with and then
/// each page that is added, its header and its bitmap. A stream of no page is
/// one.
///
/// A page that is refused leaves the stream as it was, so that another may be
/// added in its place.
///
/// ```
/// use tinker_pdf::{Document, PwgPage, PwgRaster, PwgType, RenderOptions};
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// # let bytes = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/simple-text.pdf"))?;
/// let document = Document::open(bytes)?;
/// let samples = PwgType::from_keyword("sgray_8").ok_or("no such type")?;
///
/// let mut stream = PwgRaster::new(1);
/// let mut render = RenderOptions::at_dpi(300.0);
/// render.format = samples.pixel_format().ok_or("a page of plates")?;
/// let page = document.page(0).ok_or("no first page")?.render(&render);
/// stream.add(&page, &PwgPage::new(samples, 300))?;
/// let file = stream.finish()?;
/// assert_eq!(&file[..4], b"RaS2");
/// # Ok(())
/// # }
/// ```
#[derive(Clone, Debug)]
pub struct PwgRaster {
    total: u32,
    pages: u32,
    out: Vec<u8>,
}

impl PwgRaster {
    /// A stream of `total_pages` pages, which each header states as
    /// `TotalPageCount` (4.3.2.7) and [`PwgRaster::finish`] holds it to: 0
    /// where the number isn't known.
    #[must_use]
    pub fn new(total_pages: u32) -> PwgRaster {
        PwgRaster {
            total: total_pages,
            pages: 0,
            out: SYNCHRONIZATION.to_vec(),
        }
    }

    /// Adds a page that is drawn. Its samples are the ones
    /// [`PwgPage::samples`] says: those of the bitmap where it has them, as it
    /// does when it was rendered in [`PwgType::pixel_format`], and else each
    /// colour as [`Bitmap::converted`] re-expresses it; `AdobeRgb` from the
    /// light of sRGB; and one bit from the bitmap's grey, halftoned by
    /// [`PwgPage::screening`] as [`Bitmap::to_netpbm`] halftones it. What the
    /// bitmap's alpha leaves open is white paper.
    ///
    /// # Errors
    /// Where the header would say what isn't so of the bitmap, or of a value
    /// the standard doesn't have. Sixteen bits are not made of eight, and the
    /// values of a destination ([`BitmapSpace::Device`]) are written as they
    /// are for their own space: `Rgb`, `Cmyk` and `Black`, and `Srgb`,
    /// `AdobeRgb` and `Sgray` where the destination's profile is of that very
    /// encoding.
    pub fn add(&mut self, bitmap: &Bitmap, page: &PwgPage) -> Result<(), PwgError> {
        let layout = Layout {
            format: bitmap.format,
            width: bitmap.width,
            height: bitmap.height,
            stride: bitmap.stride,
            premultiplied: bitmap.premultiplied,
        };
        let checked = Checked::new(page, bitmap.width, bitmap.height)?;
        let mut rows = Rows::new(page, &layout, &bitmap.space)?;
        if bitmap.stride < rows.layout.stride {
            return Err(PwgError::Picture);
        }
        self.page(&checked, |y| {
            let at = (y as usize).checked_mul(bitmap.stride)?;
            rows.next(bitmap.data.get(at..)?)
        })
    }

    /// Adds a page of one bit a pixel ([`crate::Page::render_bilevel`]), as
    /// `Black` or as `Sgray`.
    ///
    /// # Errors
    /// As [`PwgRaster::add`]; any other type is one the page isn't of.
    ///
    /// A long document for a printer that has black alone, sent as it is made:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder, PwgPage, PwgRaster, PwgType, RenderOptions};
    /// use tinker_pdf::Screening;
    ///
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |page| page.raw(b"0.5 g 0 0 100 100 re f"));
    /// # builder.add_page(200.0, 100.0, |page| page.raw(b"0 0 100 100 re f"));
    /// # let document = Document::open(builder.finish())?;
    /// # let mut printer: Vec<u8> = Vec::new();
    /// let page = PwgPage::new(PwgType::from_keyword("black_1").ok_or("no such type")?, 72);
    /// let mut stream = PwgRaster::new(document.page_count());
    /// for one in document.pages() {
    ///     let bits = one.render_bilevel(&RenderOptions::default(), Screening::ErrorDiffusion);
    ///     stream.add_bilevel(&bits, &page)?;
    ///     printer.extend(stream.take());
    /// }
    /// printer.extend(stream.finish()?);
    /// assert!(printer.starts_with(b"RaS2"));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn add_bilevel(&mut self, bilevel: &Bilevel, page: &PwgPage) -> Result<(), PwgError> {
        let checked = Checked::new(page, bilevel.width, bilevel.height)?;
        if page.samples.bits_per_color != 1 {
            return Err(PwgError::Samples(page.samples));
        }
        let octets = row_bytes(bilevel.width);
        let past = (octets * 8 - bilevel.width as usize) as u32;
        self.page(&checked, |y| {
            let at = (y as usize).checked_mul(bilevel.stride)?;
            let mut bits = bilevel.data.get(at..at.checked_add(octets)?)?.to_vec();
            if let Some(last) = bits.last_mut() {
                *last &= 0xFFu8.checked_shl(past).unwrap_or(0);
            }
            Some(bits_of(page.samples.color_space, bits))
        })
    }

    /// Adds the plates of a page ([`crate::Page::separations`]), each a
    /// colorant of the bitmap, in their order: as `Device` of as many
    /// colorants, or as `Cmyk` or `Black` where they are the plates of those
    /// inks, at eight bits.
    ///
    /// # Errors
    /// As [`PwgRaster::add`]; and for plates the type doesn't say.
    ///
    /// A page for a printer that takes plates, one for each of its four inks:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder, PwgPage, PwgRaster, PwgType};
    /// use tinker_pdf::SeparationOptions;
    ///
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |page| page.raw(b"1 0 0 0 k 0 0 100 100 re f"));
    /// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
    /// let plates = page.separations(&SeparationOptions::default());
    /// let samples = PwgType::from_keyword("cmyk_8").ok_or("no such type")?;
    /// let mut stream = PwgRaster::new(1);
    /// stream.add_separations(&plates, &PwgPage::new(samples, 72))?;
    /// assert!(stream.finish()?.starts_with(b"RaS2"));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn add_separations(
        &mut self,
        separations: &Separations,
        page: &PwgPage,
    ) -> Result<(), PwgError> {
        let checked = Checked::new(page, separations.width, separations.height)?;
        let plates = &separations.plates;
        let are = |names: &[&[u8]]| {
            let process = |plate: &Plate| plate.kind == PlateKind::Process;
            plates.iter().all(process)
                && plates
                    .iter()
                    .map(|plate| plate.name.as_slice())
                    .eq(names.iter().copied())
        };
        let held = match page.samples.color_space {
            PwgColorSpace::Device(colorants) => plates.len() == usize::from(colorants),
            PwgColorSpace::Cmyk => are(&[b"Cyan", b"Magenta", b"Yellow", b"Black"]),
            PwgColorSpace::Black => are(&[b"Black"]),
            _ => false,
        };
        if !held || page.samples.bits_per_color != 8 {
            return Err(PwgError::Samples(page.samples));
        }
        let width = separations.width as usize;
        self.page(&checked, |y| {
            let from = (y as usize).checked_mul(width)?;
            let place = from..from.checked_add(width)?;
            let mut row = vec![0; width.checked_mul(plates.len())?];
            for (i, plate) in plates.iter().enumerate() {
                let tints = plate.tints.get(place.clone())?;
                for (slot, tint) in row.iter_mut().skip(i).step_by(plates.len()).zip(tints) {
                    *slot = *tint;
                }
            }
            // Where a plate leaves the page open there is paper, with no ink.
            if let Some(alpha) = &separations.alpha {
                let pixels = row.chunks_exact_mut(plates.len());
                for (pixel, alpha) in pixels.zip(alpha.get(place)?) {
                    for tint in pixel {
                        *tint = ((u32::from(*tint) * u32::from(*alpha) + 127) / 255) as u8;
                    }
                }
            }
            Some(row)
        })
    }

    /// What was written since this was last asked, for whoever hands a long
    /// stream on as it is made; the rest is [`PwgRaster::finish`]'s.
    #[must_use]
    pub fn take(&mut self) -> Vec<u8> {
        core::mem::take(&mut self.out)
    }

    /// The stream, or what is left of it after [`PwgRaster::take`].
    ///
    /// # Errors
    /// [`PwgError::Pages`] where the headers say another number of pages than
    /// were added.
    pub fn finish(self) -> Result<Vec<u8>, PwgError> {
        if self.total != 0 && self.total != self.pages {
            return Err(PwgError::Pages {
                stated: self.total,
                written: self.pages,
            });
        }
        Ok(self.out)
    }

    /// Adds a page of rows, each made by `row`, or nothing where one can't be.
    fn page(
        &mut self,
        checked: &Checked<'_>,
        mut row: impl FnMut(u32) -> Option<Vec<u8>>,
    ) -> Result<(), PwgError> {
        let mut lines = Lines::new(checked.page, checked.width);
        for y in 0..checked.height {
            lines.push(row(y).ok_or(PwgError::Picture)?);
        }
        lines.close();
        let image_box = checked.image_box(lines.measured());
        self.out.extend(checked.header(self.total, image_box));
        lines.take(&mut self.out);
        self.pages = self.pages.saturating_add(1);
        Ok(())
    }
}

/// **A sink writing PWG Raster into `W`** as the bands of a page rendered in
/// bands arrive ([`crate::Page::render_into`]): the header when the page
/// begins and each line as soon as a row that differs ends it. The stream is
/// [`PwgRaster`]'s for the pages the bands make up, byte for byte.
///
/// It takes one page after another. [`PwgSink::describe`] says what the header
/// of the next one says, which is what the last one's did until then.
///
/// Between bands it keeps a row, and the halftone's state where a page is
/// halftoned. The coded lines of the whole page are kept where the header has
/// to say what is only known at its end ([`PwgImageBox::Measured`]) and where
/// the back of a sheet is written from its last row (4.3.2.8), and written with
/// the last band.
///
/// An error of [`PwgError`]'s is an [`io::Error`] of kind `InvalidInput` that
/// holds it, returned as the page begins, before anything of it is written.
///
/// Two large pages sent as they are drawn, the second of them on the back of the first:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, PixelFormat, PwgType, RenderOptions};
/// use tinker_pdf::{PwgPage, PwgSheetBack, PwgSides, PwgSink};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| page.raw(b"20 20 60 60 re f"));
/// # builder.add_page(200.0, 100.0, |page| page.raw(b"90 20 60 60 re f"));
/// # let document = Document::open(builder.finish())?;
/// # let options = RenderOptions { format: PixelFormat::Gray8, ..RenderOptions::default() };
/// # let printer = Vec::new();
/// let mut front = PwgPage::new(PwgType::from_keyword("sgray_8").ok_or("no such type")?, 72);
/// front.sides = PwgSides::TwoSidedLongEdge;
/// let mut back = front.clone();
/// back.back = Some(PwgSheetBack::Normal);
///
/// let mut sink = PwgSink::new(2, front, printer);
/// document.page(0).ok_or("no page")?.render_into(&options, 0, &mut sink)?;
/// sink.describe(back);
/// document.page(1).ok_or("no page")?.render_into(&options, 0, &mut sink)?;
/// assert!(sink.finish()?.starts_with(b"RaS2"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub struct PwgSink<W: Write> {
    page: PwgPage,
    total: u32,
    pages: u32,
    out: W,
    writing: Option<Writing>,
    chunk: Vec<u8>,
}

/// The page a [`PwgSink`] is in the middle of.
struct Writing {
    page: PwgPage,
    width: u32,
    height: u32,
    rows: Rows,
    lines: Lines,
}

impl<W: Write> PwgSink<W> {
    /// A sink writing a stream of `total_pages` pages into `out`, 0 where
    /// their number isn't known, the first of them described by `page`.
    pub fn new(total_pages: u32, page: PwgPage, out: W) -> PwgSink<W> {
        PwgSink {
            page,
            total: total_pages,
            pages: 0,
            out,
            writing: None,
            chunk: SYNCHRONIZATION.to_vec(),
        }
    }

    /// What the headers of the pages to come say.
    pub fn describe(&mut self, page: PwgPage) {
        self.page = page;
    }

    /// Ends the stream and hands back the writer it went into.
    ///
    /// # Errors
    /// What the writer says; and as [`PwgRaster::finish`], or for a page whose
    /// last band never came.
    pub fn finish(mut self) -> io::Result<W> {
        if self.writing.is_some() {
            return Err(refused(PwgError::Picture));
        }
        if self.total != 0 && self.total != self.pages {
            return Err(refused(PwgError::Pages {
                stated: self.total,
                written: self.pages,
            }));
        }
        self.drain()?;
        self.out.flush()?;
        Ok(self.out)
    }

    fn drain(&mut self) -> io::Result<()> {
        self.out.write_all(&self.chunk)?;
        self.chunk.clear();
        Ok(())
    }
}

impl<W: Write> core::fmt::Debug for PwgSink<W> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("PwgSink")
            .field("page", &self.page)
            .field("pages", &self.pages)
            .field("writing", &self.writing.is_some())
            .finish_non_exhaustive()
    }
}

/// What a sink says of a page it doesn't write.
fn refused(error: PwgError) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, error)
}

impl<W: Write> BandSink for PwgSink<W> {
    fn begin(&mut self, page: &BandedPage) -> io::Result<()> {
        let layout = Layout {
            format: page.format,
            width: page.width,
            height: page.height,
            stride: 0,
            premultiplied: page.premultiplied,
        };
        let checked = Checked::new(&self.page, page.width, page.height).map_err(refused)?;
        let rows = Rows::new(&self.page, &layout, &page.space).map_err(refused)?;
        let lines = Lines::new(&self.page, page.width);
        if lines.is_streamed() {
            let image_box = checked.image_box(None);
            self.chunk.extend(checked.header(self.total, image_box));
            self.drain()?;
        }
        self.writing = Some(Writing {
            page: self.page.clone(),
            width: page.width,
            height: page.height,
            rows,
            lines,
        });
        Ok(())
    }

    fn band(&mut self, band: &Band<'_>) -> io::Result<()> {
        let writing = self
            .writing
            .as_mut()
            .ok_or_else(|| refused(PwgError::Picture))?;
        for row in 0..band.rows as usize {
            let at = row.saturating_mul(band.stride);
            let data = band.data.get(at..).unwrap_or_default();
            let made = writing
                .rows
                .next(data)
                .ok_or_else(|| refused(PwgError::Picture))?;
            writing.lines.push(made);
            if writing.lines.is_streamed() {
                writing.lines.take(&mut self.chunk);
            }
        }
        self.drain()
    }

    fn end(&mut self) -> io::Result<()> {
        let mut writing = self
            .writing
            .take()
            .filter(|writing| writing.lines.rows == writing.height)
            .ok_or_else(|| refused(PwgError::Picture))?;
        writing.lines.close();
        if !writing.lines.is_streamed() {
            let checked =
                Checked::new(&writing.page, writing.width, writing.height).map_err(refused)?;
            let image_box = checked.image_box(writing.lines.measured());
            self.chunk.extend(checked.header(self.total, image_box));
        }
        writing.lines.take(&mut self.chunk);
        self.pages = self.pages.saturating_add(1);
        self.drain()?;
        self.out.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The keywords of 9.3, by the type each stands for in Table 12: its bits,
    /// the bits of a pixel, its colour space and its colours.
    #[test]
    fn every_keyword_of_the_standard_is_a_type() {
        let mut listed = vec![
            ("black_1".to_owned(), [1, 1, 3, 1]),
            ("sgray_1".to_owned(), [1, 1, 18, 1]),
        ];
        for bits in [8, 16] {
            for (name, space, colors) in [
                ("adobe-rgb", 20, 3),
                ("black", 3, 1),
                ("cmyk", 6, 4),
                ("rgb", 1, 3),
                ("sgray", 18, 1),
                ("srgb", 19, 3),
            ] {
                listed.push((
                    format!("{name}_{bits}"),
                    [bits, bits * colors, space, colors],
                ));
            }
            for colors in 1..=15 {
                let numbers = [bits, bits * colors, 47 + colors, colors];
                listed.push((format!("device{colors}_{bits}"), numbers));
            }
        }
        assert_eq!(listed.len(), 44, "Table 12 has so many");
        for (keyword, numbers) in listed {
            let samples = PwgType::from_keyword(&keyword).expect("it is one");
            assert_eq!(samples.keyword().as_deref(), Some(keyword.as_str()));
            let space = samples.color_space;
            let read = [
                u32::from(samples.bits_per_color),
                samples.bits_per_pixel(),
                space.value(),
                space.colors(),
            ];
            assert_eq!(read, numbers, "{keyword}");
            let plates = matches!(space, PwgColorSpace::Device(_));
            assert_eq!(samples.pixel_format().is_none(), plates);
        }
        for none in [
            "",
            "srgb",
            "srgb_",
            "srgb_1",
            "srgb_08",
            "Srgb_8",
            "cmyk_1",
            "device_8",
            "device0_8",
            "device16_8",
            "device01_8",
            "device+1_8",
            "lab_8",
            "sgray_2",
            "sgray_8_8",
        ] {
            assert_eq!(PwgType::from_keyword(none), None, "{none:?}");
        }
    }

    /// What a media size's name says in points (PWG 5101.1, 5.1.6), and the
    /// names that say no sheet's size.
    #[test]
    fn a_media_name_says_a_size() {
        let near = |name: &str, width: f64, length: f64| {
            let [w, l] = named_size(name).expect(name);
            assert!(
                (w - width).abs() < 0.01 && (l - length).abs() < 0.01,
                "{name}"
            );
        };
        near("iso_a4_210x297mm", 595.276, 841.89);
        near("na_letter_8.5x11in", 612.0, 792.0);
        near("custom_my-size.2_4x6in", 288.0, 432.0);
        for none in [
            "",
            "na_letter",
            "iso-a4",
            "roll_current.roll-1_36x240in",
            "roll_max_60x1800in",
            "custom_max_18x36in",
            "custom_min.tray-1_2x3in",
            "disc_standard_40x118mm",
            "choice_iso_a4_210x297mm_na_letter_8.5x11in",
            "iso_a4_210x297",
            "iso_a4_210mm",
            "iso_a4_0x297mm",
            "iso_a4_1e2x297mm",
            "iso_a4_-210x297mm",
            "iso_a4_210x297x1mm",
        ] {
            assert_eq!(named_size(none), None, "{none:?}");
        }
    }

    /// A side in whole points, the nearest, and what is that long.
    #[test]
    fn a_side_is_its_pixels_at_its_resolution() {
        let side = |pixels, resolution| Side { pixels, resolution };
        assert_eq!(side(2480, 300).points(), 595);
        assert_eq!(side(3508, 300).points(), 842);
        assert_eq!(side(1, 1200).points(), 1, "no side is of no length");
        assert_eq!(side(u32::MAX, 1).points(), u32::MAX);
        let a4 = side(2480, 300);
        assert!(a4.is(595.276) && a4.is(594.0) && a4.is(596.3));
        assert!(!a4.is(593.9) && !a4.is(596.5) && !a4.is(612.0));
    }

    /// Reads one line back (4.4): its rows' count, its row, and what it took.
    fn read_line(data: &[u8], unit: usize, length: usize) -> (usize, Vec<u8>, usize) {
        let (mut row, mut at) = (Vec::new(), 1);
        while row.len() < length {
            let code = usize::from(data[at]);
            at += 1;
            assert_ne!(code, 128, "no code of this coding");
            let (values, times) = if code < 128 {
                (1, code + 1)
            } else {
                (257 - code, 1)
            };
            for _ in 0..times {
                row.extend_from_slice(&data[at..at + values * unit]);
            }
            at += values * unit;
        }
        assert_eq!(row.len(), length);
        (usize::from(data[0]) + 1, row, at)
    }

    /// Rows of every length round the most a code counts, of pixels alike, of
    /// none that is, and of runs of each length between others, are read back;
    /// and none is longer than its pixels and a code for every 128 of them.
    #[test]
    fn a_row_reads_back_from_its_codes() {
        let patterns: [fn(usize) -> u8; 6] = [
            |_| 7,
            |x| (x % 251) as u8,
            |x| (x / 2 % 251) as u8,
            |x| (x / 3 % 251) as u8,
            |x| if x % 5 < 2 { 9 } else { (x % 241) as u8 },
            |x| if x % 200 < 131 { 0 } else { (x % 239) as u8 },
        ];
        for pattern in patterns {
            for unit in [1, 2, 3, 4, 6] {
                for pixels in [1, 2, 3, 4, 127, 128, 129, 130, 255, 256, 257, 400] {
                    let row: Vec<u8> = (0..pixels)
                        .flat_map(|x| (0..unit).map(move |i| pattern(x).wrapping_add(i as u8)))
                        .collect();
                    let mut codes = vec![0];
                    coded_row(&row, unit, &mut codes);
                    let (_, read, took) = read_line(&codes, unit, row.len());
                    assert!(read == row && took == codes.len(), "{unit} by {pixels}");
                    let most = row.len() + pixels.div_ceil(128) + 1;
                    assert!(codes.len() <= most, "{} past {most}", codes.len());
                }
            }
        }
    }

    /// More rows alike than one line counts are several, and a page that is
    /// written from its last row has its lines the other way about.
    #[test]
    fn rows_alike_are_one_line_up_to_256() {
        let samples = PwgType::from_keyword("sgray_8").expect("a type");
        let mut page = PwgPage::new(samples, 72);
        for back in [None, Some(PwgSheetBack::Flipped)] {
            page.sides = PwgSides::TwoSidedLongEdge;
            page.back = back;
            let mut lines = Lines::new(&page, 3);
            assert_eq!(lines.is_streamed(), back.is_none());
            for (count, value) in [(600, 1), (1, 2), (256, 3)] {
                for _ in 0..count {
                    lines.push(vec![value, value, 5]);
                }
            }
            lines.close();
            let mut out = Vec::new();
            lines.take(&mut out);
            let (mut at, mut read) = (0, Vec::new());
            while at < out.len() {
                let (count, row, took) = read_line(&out[at..], 1, 3);
                read.push((count, row[0]));
                at += took;
            }
            let expected = match back {
                None => vec![(256, 1), (256, 1), (88, 1), (1, 2), (256, 3)],
                Some(_) => vec![(256, 3), (1, 2), (256, 1), (256, 1), (88, 1)],
            };
            assert_eq!(read, expected);
        }
    }
}
