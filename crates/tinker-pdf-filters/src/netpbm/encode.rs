//! The Netpbm *writer* (FO-01) — the other direction of [`super`], from the
//! same format descriptions, whose revisions `THIRDPARTY.md` records.
//!
//! # What is written
//!
//! The raw form of each member, at eight bits a sample, its header the
//! description's *minimal subset*: the magic number and a newline, the width
//! and the height separated by a space and a newline, and the maxval and a
//! newline where the member has one — "if you want to produce an image that as
//! many programs as possible can read, you should stick to the following
//! subset". A PAM header is its lines in the order the description lists
//! them, each ending in a newline, the tuple type the one that names the
//! samples.
//!
//! | [`NetpbmSamples`] | Header | Raster |
//! | --- | --- | --- |
//! | `Pbm` | `P4`, width, height | `ceil(width / 8)` bytes a row, most significant bit first, `1` black, the bits past the width clear |
//! | `Pgm` | `P5`, width, height, 255 | a grey byte a pixel, zero black |
//! | `Ppm` | `P6`, width, height, 255 | red, green and blue, a byte each |
//! | `Pam(colour)` | `P7`, `WIDTH`, `HEIGHT`, `DEPTH` the colour's components, `MAXVAL 255`, `TUPLTYPE` | the colour's samples, a byte each |
//! | `Pkm` | `P7`, `WIDTH`, `HEIGHT`, `DEPTH 4`, `MAXVAL 1`, `TUPLTYPE CMYK` | cyan, magenta, yellow and black, a byte each, 0 no ink and 1 ink |
//!
//! The tuple types are the description's for the visual ones — `GRAYSCALE`,
//! `RGB`, each with `_ALPHA` — and `CMYK` and `CMYK_ALPHA` for ink, the
//! names [`super`] reads them by. The opacity plane is the description's:
//! the planes before it "describe the foreground color", so they are never
//! premultiplied.
//!
//! **The portable inkmap** is written as the one-bit CMYK PAM of the PDF
//! library's guide `THIRDPARTY.md` names, under the tuple type [`super`]
//! reads it by. Its other producer's file is an RGB PPM, which `Ppm` writes.
//!
//! Every member is written at a maxval of 255, or of 1 for the inkmap, so a
//! sample is a byte: a sixteen-bit raster has no layout here, as it has none
//! in `png::encode` (`docs/design/sixteen-bit.md`, "Non-goals").

use super::NetpbmColour;

/// What a raster's rows hold, and so which member of the family is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetpbmSamples {
    /// PBM, `P4`: one bit a pixel, packed eight to a byte, most significant
    /// first, a set bit black.
    Pbm,
    /// PGM, `P5`: one grey byte a pixel, zero black.
    Pgm,
    /// PPM, `P6`: red, green and blue, a byte each.
    Ppm,
    /// PAM, `P7`: the colour's samples, a byte each, under the tuple type
    /// that names them.
    Pam(NetpbmColour),
    /// The portable inkmap, a PAM of one-bit CMYK: cyan, magenta, yellow and
    /// black, a byte each, a zero byte no ink and any other ink, written as
    /// the samples 0 and 1.
    Pkm,
}

impl NetpbmSamples {
    /// The bytes one row of `width` pixels takes, in the raster handed over
    /// and in the file alike. In `u64`, so a width 32 bits hold cannot
    /// overflow it on a 32-bit target.
    #[must_use]
    pub fn row_bytes(self, width: u32) -> u64 {
        let width = u64::from(width);
        match self {
            Self::Pbm => width.div_ceil(8),
            Self::Pgm => width,
            Self::Ppm => width * 3,
            Self::Pam(colour) => width * u64::from(colour.components()),
            Self::Pkm => width * 4,
        }
    }
}

/// Why a raster could not be written as a Netpbm file.
///
/// Each is a caller's description of its own buffer failing to describe a
/// picture — the reader refuses a file with no pixels as
/// [`super::NetpbmError::BadDimensions`], so a writer that wrote one would
/// write what this crate cannot read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetpbmEncodeError {
    /// A zero width or height.
    BadDimensions { width: u32, height: u32 },
    /// A row stride that does not reach the end of a row: the rows would
    /// overlap.
    ShortStride { stride: usize, row_bytes: u64 },
    /// Fewer bytes than `stride x (height - 1) + row_bytes`; the last row is
    /// charged at its own length, since a caller may stop at its last pixel.
    ShortData { have: usize, need: u64 },
}

impl core::fmt::Display for NetpbmEncodeError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::BadDimensions { width, height } => {
                write!(f, "image dimensions {width} x {height}")
            }
            Self::ShortStride { stride, row_bytes } => {
                write!(f, "stride of {stride} bytes for a row of {row_bytes}")
            }
            Self::ShortData { have, need } => {
                write!(f, "{have} bytes of raster, {need} needed")
            }
        }
    }
}

impl std::error::Error for NetpbmEncodeError {}

/// A raster to write as a Netpbm file, and where its rows begin.
#[derive(Clone, Copy, Debug)]
pub struct NetpbmSource<'a> {
    pub width: u32,
    pub height: u32,
    /// What the rows hold.
    pub samples: NetpbmSamples,
    /// Bytes from the start of one row to the start of the next: at least
    /// [`NetpbmSamples::row_bytes`], more for a padded buffer, whose padding
    /// is not written.
    pub stride: usize,
    pub data: &'a [u8],
}

/// Writes a whole Netpbm file: the header, then every row.
///
/// # Errors
/// Any [`NetpbmEncodeError`]; nothing is written then.
pub fn netpbm_encode(source: &NetpbmSource<'_>) -> Result<Vec<u8>, NetpbmEncodeError> {
    let NetpbmSource {
        width,
        height,
        samples,
        stride,
        data,
    } = *source;
    if width == 0 || height == 0 {
        return Err(NetpbmEncodeError::BadDimensions { width, height });
    }
    check_rows(samples, width, height, stride, data)?;
    let head = header(width, height, samples);
    let mut out = Vec::new();
    // The file is the header and the rows, exactly: reserved once where it
    // can be, grown as it is written where it cannot.
    let total = samples
        .row_bytes(width)
        .saturating_mul(u64::from(height))
        .saturating_add(head.len() as u64);
    if let Ok(total) = usize::try_from(total) {
        let _ = out.try_reserve_exact(total);
    }
    out.extend_from_slice(&head);
    write_rows(samples, width, height, stride, data, &mut out);
    Ok(out)
}

/// The header of a `width` by `height` raster of `samples`: the minimal
/// subset each description gives, or a PAM's lines in the description's
/// order, each ending in a newline.
fn header(width: u32, height: u32, samples: NetpbmSamples) -> Vec<u8> {
    let text = match samples {
        NetpbmSamples::Pbm => format!("P4\n{width} {height}\n"),
        NetpbmSamples::Pgm => format!("P5\n{width} {height}\n255\n"),
        NetpbmSamples::Ppm => format!("P6\n{width} {height}\n255\n"),
        NetpbmSamples::Pam(colour) => {
            pam_header(width, height, colour.components(), 255, tuple_type(colour))
        }
        NetpbmSamples::Pkm => pam_header(width, height, 4, 1, "CMYK"),
    };
    text.into_bytes()
}

/// "The header begins with the ASCII characters "P7" followed by newline",
/// then a line each, and `ENDHDR` last.
fn pam_header(width: u32, height: u32, depth: u32, maxval: u32, tuple_type: &str) -> String {
    format!(
        "P7\nWIDTH {width}\nHEIGHT {height}\nDEPTH {depth}\nMAXVAL {maxval}\n\
         TUPLTYPE {tuple_type}\nENDHDR\n"
    )
}

/// The tuple type that names a colour's samples: the description's six
/// visual ones and the two ink ones [`super`] reads.
const fn tuple_type(colour: NetpbmColour) -> &'static str {
    match colour {
        NetpbmColour::Grey => "GRAYSCALE",
        NetpbmColour::GreyAlpha => "GRAYSCALE_ALPHA",
        NetpbmColour::Rgb => "RGB",
        NetpbmColour::Rgba => "RGB_ALPHA",
        NetpbmColour::Cmyk => "CMYK",
        NetpbmColour::CmykAlpha => "CMYK_ALPHA",
    }
}

/// [`NetpbmEncodeError::ShortStride`] and [`NetpbmEncodeError::ShortData`]
/// for `rows` rows that do not describe themselves, compared in `u64` before
/// anything is converted: a row of a width 32 bits hold overflows a 32-bit
/// `usize`, and an overflowed length is a slice rather than a refusal
/// (ruling 1). A stride is a `usize`, so a row past it is caught by the
/// stride comparison itself.
fn check_rows(
    samples: NetpbmSamples,
    width: u32,
    rows: u32,
    stride: usize,
    data: &[u8],
) -> Result<(), NetpbmEncodeError> {
    let row_bytes = samples.row_bytes(width);
    if (stride as u64) < row_bytes {
        return Err(NetpbmEncodeError::ShortStride { stride, row_bytes });
    }
    let need = (stride as u64)
        .saturating_mul(u64::from(rows).saturating_sub(1))
        .saturating_add(row_bytes);
    if rows > 0 && (data.len() as u64) < need {
        return Err(NetpbmEncodeError::ShortData {
            have: data.len(),
            need,
        });
    }
    Ok(())
}

/// Appends `rows` rows of `samples`, `stride` bytes apart in `data`, to
/// `out` as the file stores them: a PBM row with the bits past the width
/// cleared, an inkmap's samples as 0 and 1, every other row as it is.
/// [`check_rows`] has passed, so every row is in `data`; one that is not is
/// written as zeros all the same (ruling 1).
fn write_rows(
    samples: NetpbmSamples,
    width: u32,
    rows: u32,
    stride: usize,
    data: &[u8],
    out: &mut Vec<u8>,
) {
    // Below the stride, which is a `usize`, by the check.
    let row_bytes = samples.row_bytes(width) as usize;
    // The bits of a PBM row's last byte that are pixels: the rest are clear.
    let kept = width % 8;
    let last_mask = if kept == 0 { 0xFF } else { !(0xFFu8 >> kept) };
    for y in 0..rows as usize {
        let at = y.saturating_mul(stride);
        let Some(row) = at.checked_add(row_bytes).and_then(|end| data.get(at..end)) else {
            out.resize(out.len() + row_bytes, 0);
            continue;
        };
        match samples {
            NetpbmSamples::Pkm => out.extend(row.iter().map(|&ink| u8::from(ink != 0))),
            NetpbmSamples::Pbm => {
                out.extend_from_slice(row);
                if let Some(last) = out.last_mut() {
                    *last &= last_mask;
                }
            }
            NetpbmSamples::Pgm | NetpbmSamples::Ppm | NetpbmSamples::Pam(_) => {
                out.extend_from_slice(row);
            }
        }
    }
}
