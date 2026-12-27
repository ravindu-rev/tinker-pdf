//! BMP — the Windows device-independent bitmap, as a *container* decoder.
//!
//! No PDF stream is ever a BMP file, so this is not a `/Filter` and does not
//! appear in [`crate::Filter`]. It is here for `png.rs`'s and `tiff.rs`'s
//! reason: a comic archive hands out image files rather than PDF streams, and
//! the tier-4 archive row names BMP as one of the formats a page arrived in
//! and became a placeholder for.
//!
//! # What was written from
//!
//! There is no single BMP standard. The layouts are Microsoft's Win32
//! documentation of `BITMAPFILEHEADER`, `BITMAPCOREHEADER`,
//! `BITMAPINFOHEADER`, `BITMAPV4HEADER` and `BITMAPV5HEADER`, and of the
//! `biCompression` values `BI_RGB`, `BI_RLE8`, `BI_RLE4`, `BI_BITFIELDS`,
//! `BI_ALPHABITFIELDS`, `BI_JPEG` and `BI_PNG`, and MS-WMF's of the three
//! `BI_CMYK` values (2.1.1.7). IBM's OS/2 2.x header is the same first forty
//! bytes under different compression numbers, as the Encyclopedia of Graphics
//! File Formats describes it ("OS/2 Bitmap"). Everything below cites the
//! structure and field it reads rather than a page number, because there are no
//! pages.
//!
//! # The decisions a BMP forces, each taken once and written down
//!
//! - **Rows are stored bottom-up** unless `biHeight` is negative, and every
//!   row is padded to a four-byte boundary (`biSizeImage`'s own formula).
//!   The raster handed back is top row first, like every other decoder here.
//! - **An indexed image stays indexed.** 1-, 2-, 4- and 8-bit pictures come
//!   back as a palette and one index a pixel, never expanded, which is
//!   `cbz.rs`'s whole cost argument applied to the format that is most often
//!   indexed. The palette is padded with black out to `2^biBitCount` entries,
//!   so an index past the table the file supplied addresses black rather than
//!   nothing, and [`Warning::BmpPaletteIndexOutOfRange`] says one was used —
//!   `png.rs`'s ruling-2 bargain exactly.
//! - **The fourth byte of a 32-bit `BI_RGB` pixel is not alpha.** Microsoft's
//!   `BITMAPINFOHEADER` text says of 32 bits a pixel that "the high byte in
//!   each DWORD is not used", and a reader that treats it as opacity makes
//!   every picture from a writer that left garbage there transparent toward
//!   whatever the garbage says. Alpha is read **only** from an alpha mask:
//!   `BI_BITFIELDS` under a V3, V4 or V5 header that carries one, or
//!   `BI_ALPHABITFIELDS`. Some browsers guess otherwise from the pixel values;
//!   a guess is not a reading of the file.
//! - **`BI_BITFIELDS` masks are scaled, not truncated.** A 5-bit field is
//!   mapped to eight bits by `v x 255 / 31` rounded to nearest — the
//!   definition, rather than bit replication, which agrees with it for some
//!   widths and not others ([`crate::raster`]). `BI_RGB` at 16 bits is the
//!   5-5-5 masks the documentation names as its default.
//! - **`BI_JPEG` and `BI_PNG` are a file in the pixels' place**, `biSizeImage`
//!   bytes of it, and the picture is that file's, of its size and top row first
//!   whatever the sign of `biHeight`. This crate's own decoders read it. A grey
//!   picture is an indexed one of a grey table, and sixteen bits a sample are
//!   scaled to nearest into the eight a bitmap has.
//! - **The `BI_CMYK` values are of ink**: 32 bits a pixel, or an index into a
//!   table of the same four bytes, with black first, then yellow, magenta and
//!   cyan, the order of `BM_CMYKQUADS` in the table of bitmap formats that
//!   Microsoft's `BMFORMAT` page has, which is to a CMYK bitmap what
//!   `BM_xRGBQUADS` is to `BI_RGB`'s. They are handed out as they are stored, in
//!   the order cyan, magenta, yellow, black.
//! - **OS/2 2.x numbers two codings of its own where Windows has the bit fields
//!   and the JPEG**, 3 and 4. A header of a length only OS/2 writes says so
//!   itself, and in one that either may have written the depth does: Huffman 1D
//!   is of one bit a pixel and RLE24 of 24, and bit fields are of neither.
//!   Huffman 1D is T.4's one-dimensional coding, most significant bit first, its
//!   white runs index 0 and its black ones index 1. RLE24 is the coding of the
//!   other two run lengths with three bytes to a pixel, blue first as the
//!   uncompressed 24 bits are.
//! - **An RLE "delta" or early end-of-line leaves pixels undefined**, and the
//!   documentation says nothing about what they are. They are index 0 here, or
//!   black, with [`Warning::BmpRleUndefinedPixels`], because a colour chosen quietly
//!   is a colour a reader cannot tell from one the file stated. A run that
//!   reaches past the end of its row is clipped there rather than wrapped,
//!   with [`Warning::BmpRleOverrun`].
//!
//! # What is refused, by name
//!
//! [`BmpError`] carries each: a `biCompression` no documentation has, a depth
//! that its coding does not have, and among those a 64-bit pixel, which is a
//! scRGB fixed-point number nothing here maps to a display value. Each is
//! refused rather than guessed at, for `png.rs`'s reason: a decoder that answers
//! a header it does not understand with a plausible raster produces a page
//! indistinguishable from a correct one.

use crate::jpeg::{JpegColor, JpegError};
use crate::png::{PngColour, PngError};
use crate::raster::{scale_to_8, ImagePixels};
use crate::{ccitt, jpeg, png, CcittParams, Limits, Warning, Warnings};

// --- the budget ---------------------------------------------------------

/// Samples in the **output** raster — `width x height x` one for an indexed
/// image, three or four for a direct one — checked with a saturating multiply
/// before any buffer exists.
///
/// | | Samples |
/// | --- | --- |
/// | The most any fixture in this crate spends | 32 768 — bmpsuite's 127 x 64 at four components, rounded up |
/// | A comic page: 2000 x 3000 with an alpha mask | 24 000 000 |
/// | **This cap** | **67 108 864** |
///
/// The same `1 << 26` as [`crate::MAX_PNG_SAMPLES`] and
/// [`crate::MAX_TIFF_SAMPLES`], for the same arithmetic: it is the ceiling a
/// decoded comic page already lives under whichever container it came in, and
/// a BMP has no pass-through route that would let it spend less.
///
/// **Reachable**: `biWidth` and `biHeight` are signed 32-bit fields, so a
/// fifty-four byte header can ask for 2^62 samples, and
/// `an_image_past_the_sample_cap_is_refused_before_it_allocates` builds one.
pub const MAX_BMP_SAMPLES: u64 = 1 << 26;

// --- the header ---------------------------------------------------------

/// `BITMAPFILEHEADER` is fourteen bytes and the info header starts there.
const FILE_HEADER: usize = 14;

/// `biSize` values Windows defines: `BITMAPINFOHEADER`, the two undocumented
/// V2 and V3 extensions that add the colour masks inside the header, and
/// `BITMAPV4HEADER` and `BITMAPV5HEADER`.
const WINDOWS_HEADERS: [u32; 5] = [40, 52, 56, 108, 124];

/// `BITMAPCOREHEADER`, OS/2 1.x's twelve bytes with 16-bit dimensions.
const CORE_HEADER: u32 = 12;

/// OS/2 2.x's header is 64 bytes, and writers truncated it to any length from
/// 16 that keeps whole fields.
const OS2_V2_MIN: u32 = 16;
const OS2_V2_MAX: u32 = 64;

const BI_RGB: u32 = 0;
const BI_RLE8: u32 = 1;
const BI_RLE4: u32 = 2;
const BI_BITFIELDS: u32 = 3;
const BI_JPEG: u32 = 4;
const BI_PNG: u32 = 5;
const BI_ALPHABITFIELDS: u32 = 6;
const BI_CMYK: u32 = 11;
const BI_CMYKRLE8: u32 = 12;
const BI_CMYKRLE4: u32 = 13;

/// OS/2 2.x's `ulCompression`, under numbers that Windows has for two others.
const BCA_HUFFMAN1D: u32 = 3;
const BCA_RLE24: u32 = 4;

// --- the refusals -------------------------------------------------------

/// Why a bitmap was refused outright.
///
/// Damage that costs *pixels* — a truncated pixel array, an RLE stream that
/// stops early — is a [`Warning`] and leaves a partial raster (ruling 2);
/// these are the conditions that would make a raster mean something else.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BmpError {
    /// The file does not begin `BM`, or is too short to hold the fourteen-byte
    /// file header and an info header's size field.
    NotBmp,
    /// The info header is cut off before its own declared end.
    TruncatedHeader,
    /// A `biSize` that is none of the header layouts above.
    UnsupportedHeader(u32),
    /// A width that is not positive, or a height of zero, or either past what
    /// 32 bits can say.
    BadDimensions { width: i64, height: i64 },
    /// A `biBitCount` outside {1, 2, 4, 8, 16, 24, 32}, or one its compression
    /// cannot carry (`BI_RLE8` at anything but 8, `BI_RLE4` at anything but 4,
    /// bit fields at an indexed depth, ink at 2, 16 or 24, OS/2's Huffman 1D and
    /// RLE24 at anything but 1 and 24). 64 is scRGB and is here too.
    UnsupportedBitDepth(u16),
    /// A `biCompression` that is none of those above, by its own number.
    UnsupportedCompression(u32),
    /// `BI_JPEG`, and the JPEG in the pixels' place is refused.
    Jpeg(JpegError),
    /// `BI_PNG`, and the PNG in the pixels' place is refused.
    Png(PngError),
    /// A colour mask that is not one contiguous run of bits, or three colour
    /// masks that are all zero. Shifting a split mask produces numbers, and
    /// the numbers are not colours.
    BadBitfields,
    /// An indexed image with no colour table at all: every index addresses
    /// nothing, so there is no picture — as distinct from a damaged one.
    NoPalette,
    /// `bfOffBits` points inside the headers or past the end of the file.
    BadDataOffset(u32),
    /// [`MAX_BMP_SAMPLES`] would be spent. Refused before any buffer exists.
    TooManySamples { samples: u64, max: u64 },
    /// The raster would be larger than the caller's own
    /// [`Limits::max_output`].
    ExceedsOutputLimit { bytes: u64, limit: usize },
}

impl core::fmt::Display for BmpError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::NotBmp => f.write_str("not a BMP: no BM file header"),
            Self::TruncatedHeader => f.write_str("the BMP info header is cut off"),
            Self::UnsupportedHeader(size) => write!(f, "BMP info header of {size} bytes"),
            Self::BadDimensions { width, height } => {
                write!(f, "BMP dimensions {width} x {height}")
            }
            Self::UnsupportedBitDepth(bits) => write!(f, "BMP biBitCount {bits}"),
            Self::UnsupportedCompression(c) => write!(f, "BMP biCompression {c}"),
            Self::Jpeg(error) => write!(f, "the JPEG in a BMP: {error}"),
            Self::Png(error) => write!(f, "the PNG in a BMP: {error}"),
            Self::BadBitfields => f.write_str("BMP colour masks that are not colour masks"),
            Self::NoPalette => f.write_str("an indexed BMP with no colour table"),
            Self::BadDataOffset(at) => write!(f, "BMP pixel data offset {at}"),
            Self::TooManySamples { samples, max } => {
                write!(f, "{samples} samples, ceiling is {max}")
            }
            Self::ExceedsOutputLimit { bytes, limit } => {
                write!(f, "{bytes} bytes of raster, caller's ceiling is {limit}")
            }
        }
    }
}

impl std::error::Error for BmpError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Jpeg(error) => Some(error),
            Self::Png(error) => Some(error),
            _ => None,
        }
    }
}

// --- what comes out -----------------------------------------------------

/// One decoded bitmap.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BmpImage {
    pub width: u32,
    pub height: u32,
    /// Indexed for 1, 2, 4 and 8 bits a pixel and for a grey JPEG or PNG; RGB,
    /// RGBA or ink for the rest. A BMP has no transparent index, so an indexed
    /// one's is always `None`.
    pub pixels: ImagePixels,
    /// False when the pixel array or the RLE stream ended before the image
    /// did — [`crate::Decoded::complete`]'s contract.
    pub complete: bool,
    /// Typed leniency records (ruling 10), deduplicated.
    pub warnings: Vec<Warning>,
}

/// How the pixel array is coded, once the header has been read.
#[derive(Clone, Copy)]
enum Coding {
    Rgb,
    Rle8,
    Rle4,
    /// OS/2 2.x's run lengths of three bytes a pixel.
    Rle24,
    /// OS/2 2.x's Huffman 1D.
    Huffman,
    /// Red, green, blue and alpha masks, alpha zero for none.
    Bitfields([u32; 4]),
    /// A JPEG file, or a PNG file, for the pixels.
    Jpeg,
    Png,
}

/// Everything the header said.
struct Header {
    width: usize,
    height: usize,
    bottom_up: bool,
    bits: u16,
    coding: Coding,
    /// Whether a pixel, or an entry of the colour table, is of ink.
    cmyk: bool,
    /// Where the colour table starts and how wide one entry is.
    table_at: usize,
    entry: usize,
    /// `biClrUsed`, zero when the header has none.
    colours_used: u32,
    data_at: usize,
    /// `biSizeImage`, zero when the header has none.
    size_image: usize,
}

// --- the entry point ----------------------------------------------------

/// File header, info header, colour table, and the pixels.
///
/// # Errors
/// Any [`BmpError`].
pub fn bmp_decode(bytes: &[u8], limits: &Limits) -> Result<BmpImage, BmpError> {
    bmp_decode_counted(bytes, limits).0
}

/// [`bmp_decode`], and the steps it took (`docs/design/resource-exhaustion.md`,
/// "The counters"): each row read, each run or escape of an RLE stream, and
/// each byte of the picture returned.
pub fn bmp_decode_counted(bytes: &[u8], limits: &Limits) -> (Result<BmpImage, BmpError>, u64) {
    let mut steps = 0u64;
    let image = decode_with(bytes, limits, &mut steps);
    (image, steps)
}

fn decode_with(bytes: &[u8], limits: &Limits, steps: &mut u64) -> Result<BmpImage, BmpError> {
    let header = read_header(bytes)?;
    let mut w = Warnings::default();

    let embedded = matches!(header.coding, Coding::Jpeg | Coding::Png);
    let indexed = header.bits <= 8 && !embedded;
    let alpha = matches!(header.coding, Coding::Bitfields(masks) if masks[3] != 0);
    let components = if indexed {
        1usize
    } else if alpha || header.cmyk {
        4
    } else {
        3
    };
    let samples = (header.width as u64)
        .saturating_mul(header.height as u64)
        .saturating_mul(components as u64);
    let most = limits.samples(MAX_BMP_SAMPLES);
    if samples > most {
        return Err(BmpError::TooManySamples { samples, max: most });
    }
    if samples > limits.max_output as u64 {
        return Err(BmpError::ExceedsOutputLimit {
            bytes: samples,
            limit: limits.max_output,
        });
    }
    // Under `MAX_BMP_SAMPLES`, so this fits a `usize` on every target.
    let pixels_n = header.width * header.height;
    let data = bytes.get(header.data_at..).unwrap_or(&[]);

    let mut size = (header.width as u32, header.height as u32);
    let (pixels, complete) = if embedded {
        let read = picture(data, &header, limits, &mut w);
        *steps = w.steps();
        let (own, pixels, complete) = read?;
        size = own;
        (pixels, complete)
    } else if indexed {
        let palette = read_palette(bytes, &header)?;
        let mut indices = vec![0u8; pixels_n];
        let complete = match header.coding {
            Coding::Rle8 | Coding::Rle4 => rle(data, &header, &mut indices, &mut w),
            Coding::Huffman => huffman(data, &header, &mut indices, &mut w),
            _ => packed_indices(data, &header, &mut indices, &mut w),
        };
        let black: &[u8] = if header.cmyk {
            &[0, 0, 0, 255]
        } else {
            &[0; 3]
        };
        let entries = palette.len() / black.len();
        if indices.iter().any(|&i| usize::from(i) >= entries) {
            w.push(Warning::BmpPaletteIndexOutOfRange);
        }
        let mut palette = palette;
        // Padded with black to the depth's own table size, so that every index
        // the depth can express addresses an entry.
        let full = 1usize << header.bits;
        for _ in entries..full {
            palette.extend_from_slice(black);
        }
        let pixels = match header.cmyk {
            true => ImagePixels::IndexedCmyk { palette, indices },
            false => ImagePixels::Indexed {
                palette,
                indices,
                transparent: None,
            },
        };
        (pixels, complete)
    } else if matches!(header.coding, Coding::Rle24) {
        let mut samples = vec![0u8; pixels_n * 3];
        let complete = rle(data, &header, &mut samples, &mut w);
        (ImagePixels::Rgb(samples), complete)
    } else {
        let masks = match header.coding {
            Coding::Bitfields(masks) => masks,
            // `BI_RGB`'s defaults, from the `BITMAPINFOHEADER` text: 5-5-5 at
            // 16 bits and 8-8-8 with an unused byte at 32. Twenty-four bits
            // is three bytes in B, G, R order, which these masks also say.
            _ if header.bits == 16 => [0x7C00, 0x03E0, 0x001F, 0],
            // Cyan is the high byte, and black the low one.
            _ if header.cmyk => [0xFF00_0000, 0x00FF_0000, 0x0000_FF00, 0x0000_00FF],
            _ => [0x00FF_0000, 0x0000_FF00, 0x0000_00FF, 0],
        };
        let (samples, complete) = direct(data, &header, masks, components, &mut w);
        let pixels = match (header.cmyk, alpha) {
            (true, _) => ImagePixels::Cmyk(samples),
            (_, true) => ImagePixels::Rgba(samples),
            (_, false) => ImagePixels::Rgb(samples),
        };
        (pixels, complete)
    };

    w.step_len(pixels.data().len());
    *steps = w.steps();
    Ok(BmpImage {
        width: size.0,
        height: size.1,
        pixels,
        complete,
        warnings: w.into_vec(),
    })
}

/// The JPEG or the PNG that is in the pixels' place, by this crate's decoder of
/// it and within its bounds and the bitmap's: its size, its pixels, and whether
/// they are all there.
fn picture(
    data: &[u8],
    header: &Header,
    limits: &Limits,
    w: &mut Warnings,
) -> Result<((u32, u32), ImagePixels, bool), BmpError> {
    // `biSizeImage`: "the size of the JPEG or PNG image buffer".
    let data = match header.size_image {
        0 => data,
        size => data.get(..size).unwrap_or(data),
    };
    let most = usize::try_from(limits.samples(MAX_BMP_SAMPLES)).unwrap_or(usize::MAX);
    let most = limits.max_output.min(most);
    // A grey sample is an index into a table of all the greys there are.
    let grey = |indices| ImagePixels::Indexed {
        palette: (0..=255u8).flat_map(|level| [level; 3]).collect(),
        indices,
        transparent: None,
    };
    if matches!(header.coding, Coding::Jpeg) {
        let (image, steps) = jpeg::decode_counted(data, most);
        w.step_by(steps);
        let image = image.map_err(BmpError::Jpeg)?;
        let pixels = match image.color {
            JpegColor::Gray => grey(image.data),
            JpegColor::Rgb => ImagePixels::Rgb(image.data),
            JpegColor::Cmyk => ImagePixels::Cmyk(image.data),
            // Adobe's marker has 255 be no ink (T.872 6.5.3).
            JpegColor::CmykInverted => {
                ImagePixels::Cmyk(image.data.iter().map(|ink| 255 - ink).collect())
            }
        };
        for &warning in &image.warnings {
            w.push(warning);
        }
        let whole = !image.warnings.contains(&Warning::TruncatedInput);
        return Ok(((image.width, image.height), pixels, whole));
    }
    let (image, steps) = png::png_decode_counted(data, &Limits::new(most));
    w.step_by(steps);
    let image = image.map_err(BmpError::Png)?;
    for &warning in &image.warnings {
        w.push(warning);
    }
    let samples = match image.bits_per_component {
        16 => {
            let wide = image.data.chunks_exact(2);
            let nearest = |s: &[u8]| scale_to_8(u32::from(s[0]) << 8 | u32::from(s[1]), 65_535);
            wide.map(nearest).collect()
        }
        _ => image.data,
    };
    let pixels = match image.colour {
        PngColour::Grey => grey(samples),
        PngColour::GreyAlpha => {
            let pairs = samples.chunks_exact(2);
            ImagePixels::Rgba(pairs.flat_map(|s| [s[0], s[0], s[0], s[1]]).collect())
        }
        PngColour::Rgb => ImagePixels::Rgb(samples),
        PngColour::Rgba => ImagePixels::Rgba(samples),
    };
    Ok(((image.width, image.height), pixels, image.complete))
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    let s = bytes.get(at..at.checked_add(2)?)?;
    Some(u16::from_le_bytes([*s.first()?, *s.get(1)?]))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    let s = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes([
        *s.first()?,
        *s.get(1)?,
        *s.get(2)?,
        *s.get(3)?,
    ]))
}

/// Which family of info header a `biSize` announces.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Layout {
    /// `BITMAPCOREHEADER`.
    Core,
    /// One of [`WINDOWS_HEADERS`].
    Windows,
    /// OS/2 2.x's, whole or cut to its first fields.
    Os2,
}

impl Layout {
    fn of(size: u32) -> Option<Layout> {
        if size == CORE_HEADER {
            Some(Layout::Core)
        } else if WINDOWS_HEADERS.contains(&size) {
            Some(Layout::Windows)
        } else if (OS2_V2_MIN..=OS2_V2_MAX).contains(&size) {
            Some(Layout::Os2)
        } else {
            None
        }
    }
}

/// The width, the height and the `biBitCount` of the info header `layout`, or
/// `None` where the bytes end before them.
fn shape(bytes: &[u8], layout: Layout) -> Option<(i64, i64, u16)> {
    if layout == Layout::Core {
        // `BITMAPCOREHEADER`: unsigned 16-bit dimensions, so always bottom-up.
        let width = u16_at(bytes, FILE_HEADER + 4)?;
        let height = u16_at(bytes, FILE_HEADER + 6)?;
        let bits = u16_at(bytes, FILE_HEADER + 10)?;
        Some((i64::from(width), i64::from(height), bits))
    } else {
        let width = u32_at(bytes, FILE_HEADER + 4)? as i32;
        let height = u32_at(bytes, FILE_HEADER + 8)? as i32;
        let bits = u16_at(bytes, FILE_HEADER + 14)?;
        Some((i64::from(width), i64::from(height), bits))
    }
}

/// Whether `bytes` begin as a bitmap does, by more than the two letters its
/// signature is: for a caller that has not been told that they are a picture.
///
/// `BM` is also how a text begins, so the info header after it is asked as
/// well: a `biSize` of one of the layouts this module knows, which no text has
/// there since three of its four bytes are zeros, a width and a height that are
/// some, and a `biBitCount` that `BITMAPINFOHEADER` defines — 0, for a JPEG or a
/// PNG inside the bitmap, among them, and scRGB's 64, a bitmap that
/// [`bmp_decode`] refuses by name. What it says of any other field is
/// [`bmp_decode`]'s to judge. No byte past the thirtieth is read, so the head of
/// a file answers for all of it.
#[must_use]
pub fn is_bmp(bytes: &[u8]) -> bool {
    if !bytes.starts_with(b"BM") {
        return false;
    }
    let layout = u32_at(bytes, FILE_HEADER).and_then(Layout::of);
    let shape = layout.and_then(|layout| shape(bytes, layout));
    shape.is_some_and(|(width, height, bits)| {
        width > 0 && height != 0 && matches!(bits, 0 | 1 | 2 | 4 | 8 | 16 | 24 | 32 | 64)
    })
}

fn read_header(bytes: &[u8]) -> Result<Header, BmpError> {
    if !bytes.starts_with(b"BM") {
        return Err(BmpError::NotBmp);
    }
    let data_offset = u32_at(bytes, 10).ok_or(BmpError::NotBmp)?;
    let size = u32_at(bytes, FILE_HEADER).ok_or(BmpError::NotBmp)?;

    let layout = Layout::of(size).ok_or(BmpError::UnsupportedHeader(size))?;
    let core = layout == Layout::Core;
    let os2 = layout == Layout::Os2;
    let header_end = FILE_HEADER
        .checked_add(size as usize)
        .ok_or(BmpError::TruncatedHeader)?;
    if bytes.len() < header_end {
        return Err(BmpError::TruncatedHeader);
    }
    let field = |offset: usize| u32_at(bytes, FILE_HEADER + offset);

    let (width, height, bits) = shape(bytes, layout).ok_or(BmpError::TruncatedHeader)?;
    // OS/2 2.x lets a writer stop the header before `ulCompression`, and what it
    // did not write is zero. `BITMAPCOREHEADER` has no such field.
    let compression = if size >= 20 {
        field(16).ok_or(BmpError::TruncatedHeader)?
    } else {
        BI_RGB
    };

    // `biHeight`: "If biHeight is negative, the bitmap is a top-down DIB".
    if width <= 0 || height == 0 {
        return Err(BmpError::BadDimensions { width, height });
    }
    let bottom_up = height > 0;
    let rows = height.unsigned_abs();
    let (Ok(width_px), Ok(height_px)) = (usize::try_from(width), usize::try_from(rows)) else {
        return Err(BmpError::BadDimensions { width, height });
    };

    // Where both of the two may have written the header: a JPEG has no depth but
    // its own, and says at once what it is.
    let either = size <= OS2_V2_MAX;
    let data_at = data_offset as usize;
    let is_jpeg = bytes
        .get(data_at..)
        .is_some_and(|data| data.starts_with(&[0xFF, 0xD8]));

    let mut extra = 0usize;
    let coding = match compression {
        BI_RGB | BI_CMYK => Coding::Rgb,
        BI_RLE8 | BI_CMYKRLE8 => Coding::Rle8,
        BI_RLE4 | BI_CMYKRLE4 => Coding::Rle4,
        BCA_HUFFMAN1D if os2 || (either && bits == 1) => Coding::Huffman,
        BCA_RLE24 if os2 || (either && bits == 24 && !is_jpeg) => Coding::Rle24,
        BI_JPEG => Coding::Jpeg,
        BI_PNG => Coding::Png,
        BI_BITFIELDS | BI_ALPHABITFIELDS => {
            let alpha_too = compression == BI_ALPHABITFIELDS;
            let masks = if size >= 52 {
                // V2 and later carry the masks inside the header itself.
                [
                    field(40).unwrap_or(0),
                    field(44).unwrap_or(0),
                    field(48).unwrap_or(0),
                    if size >= 56 {
                        field(52).unwrap_or(0)
                    } else {
                        0
                    },
                ]
            } else {
                // `BITMAPINFOHEADER` followed by three DWORD masks, or four
                // for `BI_ALPHABITFIELDS`; the colour table starts after them.
                extra = if alpha_too { 16 } else { 12 };
                let at = header_end;
                [
                    u32_at(bytes, at).ok_or(BmpError::TruncatedHeader)?,
                    u32_at(bytes, at + 4).ok_or(BmpError::TruncatedHeader)?,
                    u32_at(bytes, at + 8).ok_or(BmpError::TruncatedHeader)?,
                    if alpha_too {
                        u32_at(bytes, at + 12).ok_or(BmpError::TruncatedHeader)?
                    } else {
                        0
                    },
                ]
            };
            if masks[..3].iter().all(|&m| m == 0) || masks.iter().any(|&m| !contiguous(m)) {
                return Err(BmpError::BadBitfields);
            }
            Coding::Bitfields(masks)
        }
        other => return Err(BmpError::UnsupportedCompression(other)),
    };

    let cmyk = matches!(compression, BI_CMYK | BI_CMYKRLE8 | BI_CMYKRLE4);
    let depth_ok = match coding {
        Coding::Rgb if cmyk => matches!(bits, 1 | 4 | 8 | 32),
        Coding::Rgb => matches!(bits, 1 | 2 | 4 | 8 | 16 | 24 | 32),
        Coding::Rle8 => bits == 8,
        Coding::Rle4 => bits == 4,
        Coding::Rle24 => bits == 24,
        Coding::Huffman => bits == 1,
        Coding::Bitfields(_) => matches!(bits, 16 | 24 | 32),
        // "The number of bits-per-pixel is specified or is implied by the JPEG
        // or PNG format."
        Coding::Jpeg | Coding::Png => true,
    };
    if !depth_ok {
        return Err(BmpError::UnsupportedBitDepth(bits));
    }

    let table_at = header_end + extra;
    if data_at < header_end || data_at > bytes.len() {
        return Err(BmpError::BadDataOffset(data_offset));
    }

    Ok(Header {
        width: width_px,
        height: height_px,
        bottom_up,
        bits,
        coding,
        cmyk,
        table_at,
        entry: if core { 3 } else { 4 },
        colours_used: if core || size < 36 {
            0
        } else {
            field(32).unwrap_or(0)
        },
        data_at,
        size_image: if core || size < 24 {
            0
        } else {
            field(20).unwrap_or(0) as usize
        },
    })
}

/// One run of set bits, or none at all.
const fn contiguous(mask: u32) -> bool {
    if mask == 0 {
        return true;
    }
    let shifted = mask >> mask.trailing_zeros();
    shifted & shifted.wrapping_add(1) == 0
}

/// The colour table, as RGB triples, or as the four inks of each entry.
///
/// `biClrUsed` entries, or `2^biBitCount` when it is zero — and never more
/// than the depth can index nor more than lie between the header and
/// `bfOffBits`, which is where the table must end.
fn read_palette(bytes: &[u8], header: &Header) -> Result<Vec<u8>, BmpError> {
    let depth_max = 1usize << header.bits;
    let declared = match header.colours_used {
        0 => depth_max,
        n => (n as usize).min(depth_max),
    };
    let room = header.data_at.saturating_sub(header.table_at) / header.entry;
    let entries = declared.min(room);
    if entries == 0 {
        return Err(BmpError::NoPalette);
    }
    let mut palette = Vec::with_capacity(entries * 4);
    for index in 0..entries {
        let at = header.table_at + index * header.entry;
        let Some(entry) = bytes.get(at..at + header.entry) else {
            break;
        };
        match (entry, header.cmyk) {
            (&[black, yellow, magenta, cyan], true) => {
                palette.extend_from_slice(&[cyan, magenta, yellow, black]);
            }
            // `RGBQUAD` and `RGBTRIPLE` both store blue first.
            (&[blue, green, red, ..], _) => palette.extend_from_slice(&[red, green, blue]),
            _ => break,
        }
    }
    if palette.is_empty() {
        return Err(BmpError::NoPalette);
    }
    Ok(palette)
}

/// Bytes one stored row occupies: `biSizeImage`'s own formula, rounded up to
/// a whole DWORD.
fn stride(width: usize, bits: u16) -> usize {
    width.saturating_mul(usize::from(bits)).saturating_add(31) / 32 * 4
}

/// The raster row a stored row lands on.
const fn target_row(header: &Header, stored: usize) -> usize {
    if header.bottom_up {
        header.height - 1 - stored
    } else {
        stored
    }
}

/// 1, 2, 4 and 8 bits a pixel, uncompressed. Returns whether every row was
/// present.
fn packed_indices(data: &[u8], header: &Header, out: &mut [u8], w: &mut Warnings) -> bool {
    let stride = stride(header.width, header.bits);
    let bits = usize::from(header.bits);
    let mut complete = true;
    for stored in 0..header.height {
        w.step_by(1);
        let start = stored.saturating_mul(stride);
        let row = data.get(start..).unwrap_or(&[]);
        let row = row.get(..stride).unwrap_or(row);
        let y = target_row(header, stored);
        for x in 0..header.width {
            let bit = x * bits;
            let Some(&byte) = row.get(bit / 8) else {
                complete = false;
                break;
            };
            // Most significant bits first, as every packed format here is.
            let shift = 8 - (bit % 8) - bits;
            let index = (byte >> shift) & ((1u16 << bits) - 1) as u8;
            if let Some(slot) = out.get_mut(y * header.width + x) {
                *slot = index;
            }
        }
    }
    if !complete {
        w.push(Warning::TruncatedInput);
    }
    complete
}

/// 16, 24 and 32 bits a pixel, under the masks the header gave or the
/// defaults `BI_RGB` and `BI_CMYK` imply: the first `components` of them, a
/// sample each. Returns whether every row was present, too.
fn direct(
    data: &[u8],
    header: &Header,
    masks: [u32; 4],
    components: usize,
    w: &mut Warnings,
) -> (Vec<u8>, bool) {
    let stride = stride(header.width, header.bits);
    let bytes_per_pixel = usize::from(header.bits / 8);
    let mut out = vec![0u8; header.width * header.height * components];
    let shifts = masks.map(|m| if m == 0 { 0 } else { m.trailing_zeros() });
    let maxima = [0, 1, 2, 3].map(|i| masks[i].checked_shr(shifts[i]).unwrap_or(0));
    let mut complete = true;

    for stored in 0..header.height {
        w.step_by(1);
        let start = stored.saturating_mul(stride);
        let row = data.get(start..).unwrap_or(&[]);
        let y = target_row(header, stored);
        for x in 0..header.width {
            let at = x * bytes_per_pixel;
            let Some(px) = row.get(at..at + bytes_per_pixel) else {
                complete = false;
                break;
            };
            let value = px
                .iter()
                .rev()
                .fold(0u32, |acc, &b| (acc << 8) | u32::from(b));
            let base = (y * header.width + x) * components;
            let Some(slot) = out.get_mut(base..base + components) else {
                continue;
            };
            for (c, sample) in slot.iter_mut().enumerate() {
                *sample = scale_to_8((value & masks[c]) >> shifts[c], maxima[c]);
            }
        }
    }
    if !complete {
        w.push(Warning::TruncatedInput);
    }
    (out, complete)
}

/// OS/2 2.x's Huffman 1D: a fax's rows (T.4 4.1.1), an end-of-line before each
/// or none, with index 0 for white.
fn huffman(data: &[u8], header: &Header, out: &mut [u8], w: &mut Warnings) -> bool {
    let stride = header.width.div_ceil(8);
    let params = CcittParams {
        k: 0,
        columns: header.width as u32,
        rows: header.height as u32,
        black_is_1: true,
        byte_align: false,
        end_of_line: false,
        // The header has the number of the rows, whatever ends them.
        end_of_block: false,
    };
    let most = stride.saturating_mul(header.height);
    let ((rows, warnings), steps) = ccitt::decode_counted(data, &params, most);
    w.step_by(steps);
    for (stored, row) in rows.chunks_exact(stride).enumerate().take(header.height) {
        let at = target_row(header, stored) * header.width;
        let Some(row_out) = out.get_mut(at..at + header.width) else {
            continue;
        };
        for (x, index) in row_out.iter_mut().enumerate() {
            *index = row.get(x / 8).map_or(0, |byte| byte >> (7 - x % 8) & 1);
        }
    }
    let whole = !warnings.contains(&Warning::TruncatedInput) && rows.len() >= most;
    for warning in warnings {
        w.push(warning);
    }
    whole
}

/// `BI_RLE8`, `BI_RLE4` and OS/2's RLE24: a count and a value, with a count of
/// zero introducing one of four escapes.
///
/// `out` has a byte for each pixel's index, or three for its colour. Returns
/// whether the stream was read to its end-of-bitmap marker without being cut
/// off.
fn rle(data: &[u8], header: &Header, out: &mut [u8], w: &mut Warnings) -> bool {
    let (four, wide) = match header.coding {
        Coding::Rle4 => (true, false),
        Coding::Rle24 => (false, true),
        _ => (false, false),
    };
    // Bytes a pixel has in `out`, and in the value of a run.
    let size = if wide { 3 } else { 1 };
    // The `k`th pixel of the values that begin at `at`.
    let value_at = |at: usize, k: usize| -> Option<[u8; 3]> {
        if wide {
            let &[blue, green, red] = data.get(at + 3 * k..at + 3 * k + 3)? else {
                return None;
            };
            return Some([red, green, blue]);
        }
        let byte = *data.get(at + if four { k / 2 } else { k })?;
        // The high nibble is the first of the two.
        let index = match (four, k % 2) {
            (true, 0) => byte >> 4,
            (true, _) => byte & 0x0F,
            (false, _) => byte,
        };
        Some([index, 0, 0])
    };
    // `x` across the row and `y` in *stored* rows, bottom first.
    let (mut x, mut y) = (0usize, 0usize);
    let mut at = 0usize;
    let mut written = 0usize;
    let mut overrun = false;
    let mut ended = false;
    let mut cut = false;

    let mut put = |x: usize, y: usize, value: [u8; 3], written: &mut usize, overrun: &mut bool| {
        if x < header.width && y < header.height {
            let at = (target_row(header, y) * header.width + x) * size;
            if let (Some(slot), Some(value)) = (out.get_mut(at..at + size), value.get(..size)) {
                slot.copy_from_slice(value);
                *written += 1;
            }
        } else {
            *overrun = true;
        }
    };

    while y < header.height {
        w.step_by(1);
        let (Some(&count), Some(&value)) = (data.get(at), data.get(at + 1)) else {
            cut = at < data.len();
            break;
        };
        if count > 0 {
            // An encoded run. RLE4 alternates the high and low nibbles of the
            // one byte, starting with the high.
            for k in 0..usize::from(count) {
                let Some(v) = value_at(at + 1, if four { k % 2 } else { 0 }) else {
                    cut = true;
                    break;
                };
                put(x, y, v, &mut written, &mut overrun);
                x = x.saturating_add(1);
            }
            if cut {
                break;
            }
            at += 1 + size;
            continue;
        }
        at += 2;
        match value {
            // End of line.
            0 => {
                x = 0;
                y += 1;
            }
            // End of bitmap.
            1 => {
                ended = true;
                break;
            }
            // Delta: the next two bytes move the cursor right and up.
            2 => {
                let (Some(&dx), Some(&dy)) = (data.get(at), data.get(at + 1)) else {
                    cut = true;
                    break;
                };
                at += 2;
                x = x.saturating_add(usize::from(dx));
                y = y.saturating_add(usize::from(dy));
            }
            // Absolute mode: `value` literal pixels, padded to a whole word.
            n => {
                let n = usize::from(n);
                let len = if four { n.div_ceil(2) } else { n * size };
                for k in 0..n {
                    let Some(v) = value_at(at, k) else {
                        cut = true;
                        break;
                    };
                    put(x, y, v, &mut written, &mut overrun);
                    x = x.saturating_add(1);
                }
                if cut {
                    break;
                }
                at += len + (len & 1);
            }
        }
    }

    if overrun {
        w.push(Warning::BmpRleOverrun);
    }
    if cut {
        w.push(Warning::TruncatedInput);
    } else if !ended && y < header.height {
        // The stream stopped with rows still to come and no marker saying so.
        w.push(Warning::EarlyEod);
    }
    if written < header.width * header.height {
        w.push(Warning::BmpRleUndefinedPixels);
    }
    !cut && (ended || y >= header.height)
}

#[cfg(test)]
mod tests;
