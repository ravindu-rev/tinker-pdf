//! A fax's coded data wrapped whole in a TIFF 6.0 file — the writer half of
//! [`super`], for the one kind of image it is asked to carry out of a PDF
//! stream unchanged (`docs/design/image-files.md`, FT-29).
//!
//! A CCITT stream is a coding with no container: T.4 and T.6 say how rows are
//! coded and say nothing of how wide a row is, how many there are or which
//! bit value is black. A TIFF says all of it in its directory (§10, §11), so
//! the stream goes in unchanged as the file's one strip and the directory
//! carries the parameters, mapped as the reader's own map runs backwards —
//! [`super::TiffScan::ccitt`] reads a fax's directory into the same
//! [`CcittParams`] this writer is handed:
//!
//! | The parameters | The directory |
//! | --- | --- |
//! | `k` negative | `Compression` 4 (§11, T.6), `T6Options` 0 |
//! | `k` 0, `byte_align` true, `end_of_line` false | `Compression` 2 (§10, modified Huffman: each row byte-aligned, no EOL) |
//! | `k` 0 otherwise, or positive | `Compression` 3 (§11, T.4), `T4Options` bit 0 set where `k` is positive (two-dimensional coding), bit 2 where `byte_align` is true and no EOL in the data ends inside a byte |
//! | `black_is_1` | `PhotometricInterpretation` 1 (`BlackIsZero`) where true, 0 (`WhiteIsZero`) where false |
//! | `columns` | `ImageWidth`, which must equal the image's width |
//! | `rows`, or the image's height where `rows` is 0 | `ImageLength` and `RowsPerStrip` |
//!
//! The polarity row is the reader's: a fax's runs decode with a coded black
//! as a 1 bit, and `WhiteIsZero` shows a 1 as black, which is what a
//! `black_is_1` of false asks — black where the bit is 0 once decoded — so
//! the picture is the same on both sides of the map. Bit 2 of `T4Options` says
//! that every EOL ends on a byte boundary, the fill before it (§11), where
//! `byte_align` has a row, and so the EOL before it, start on one: the data say
//! which of the two their encoder took it for, and a decoder of a file without
//! the bit finds an EOL wherever it is. `end_of_block` says how
//! a decoder meets the end of the data, not what it shows, and is not
//! written: `RowsPerStrip` bounds the strip.
//!
//! # The file
//!
//! Little-endian (`II`, p.13), one image file directory at offset 8 with its
//! entries in ascending tag order (p.15) and no next directory, the two
//! `RATIONAL`s after it and the strip after them, every offset even:
//! `ImageWidth`, `ImageLength`, `BitsPerSample` 1, `Compression`,
//! `PhotometricInterpretation`, `FillOrder` 1 (each byte's most significant
//! bit first, the order the CCITT decoder reads), one `StripOffsets`, `RowsPerStrip`,
//! one `StripByteCounts`, `XResolution` and `YResolution`, `T4Options` or
//! `T6Options` for compression 3 or 4, and `ResolutionUnit` 2, inches —
//! every field Section 3 asks of a bilevel image.
//!
//! The resolution is samples an inch along each axis as a caller measures
//! it, written as a `RATIONAL` over 1000; 72 where the caller has none, or one
//! no `RATIONAL` over 1000 states — not finite, or rounding to no whole
//! number of thousandths from 1 to `2^32 - 1`.
//!
//! # What is refused
//!
//! A parameter set a TIFF cannot state, by name ([`TiffFaxError`]):
//! two-dimensional coding (`k` negative) with byte-aligned rows or with an
//! EOL before each row, which `T6Options` has no bit for; a `columns` that is
//! not the image's width, since `ImageWidth` is one number; no rows or no
//! columns; and a strip past what a classic TIFF's 32-bit offsets address.

use crate::CcittParams;

/// A fax to wrap in a TIFF: its coded data and what says how to read it.
#[derive(Clone, Copy, Debug)]
pub struct TiffFax<'a> {
    /// The coded data, exactly as the CCITT decoder takes it: the file's one
    /// strip, byte for byte.
    pub data: &'a [u8],
    /// How the data is coded. `end_of_block` is not written; the rest decide
    /// the directory as the module header's table says.
    pub params: CcittParams,
    /// The image's width in samples, which `params.columns` must equal.
    pub width: u32,
    /// The image's height in rows: the file's rows where `params.rows` is 0.
    pub height: u32,
    /// Samples an inch along the image's x and y axes, or `None` for 72.
    pub resolution: Option<[f64; 2]>,
}

/// Why a fax could not be wrapped in a TIFF: a parameter set its directory
/// cannot state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TiffFaxError {
    /// Two-dimensional coding (`k` negative) with each row byte-aligned, or
    /// with an EOL before each row: compression 4 carries `T6Options`, whose
    /// only defined bit is uncompressed mode, so neither can be said.
    G4Framing { byte_align: bool, end_of_line: bool },
    /// A `columns` that is not the image's width: `ImageWidth` is one number,
    /// and the image's rows are its width long.
    ColumnsNotWidth { columns: u32, width: u32 },
    /// No columns or no rows: `ImageWidth` and `ImageLength` are at least 1.
    BadDimensions { width: u32, rows: u32 },
    /// A strip whose end lies past `2^32 - 1`, which no `LONG` offset reaches.
    TooLong { bytes: usize },
}

impl core::fmt::Display for TiffFaxError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::G4Framing {
                byte_align,
                end_of_line,
            } => write!(
                f,
                "two-dimensional coding with byte-aligned rows ({byte_align}) or an \
                 end-of-line before each ({end_of_line}), which T6Options cannot state"
            ),
            Self::ColumnsNotWidth { columns, width } => {
                write!(f, "{columns} columns for an image {width} wide")
            }
            Self::BadDimensions { width, rows } => write!(f, "a fax of {width} x {rows}"),
            Self::TooLong { bytes } => {
                write!(f, "a strip of {bytes} bytes, past a classic TIFF's offsets")
            }
        }
    }
}

impl std::error::Error for TiffFaxError {}

/// `ImageWidth`, the first tag written, and the others in ascending order.
const IMAGE_WIDTH: u16 = 256;
const IMAGE_LENGTH: u16 = 257;
const BITS_PER_SAMPLE: u16 = 258;
const COMPRESSION: u16 = 259;
const PHOTOMETRIC: u16 = 262;
const FILL_ORDER: u16 = 266;
const STRIP_OFFSETS: u16 = 273;
const ROWS_PER_STRIP: u16 = 278;
const STRIP_BYTE_COUNTS: u16 = 279;
const X_RESOLUTION: u16 = 282;
const Y_RESOLUTION: u16 = 283;
const T4_OPTIONS: u16 = 292;
const T6_OPTIONS: u16 = 293;
const RESOLUTION_UNIT: u16 = 296;

/// p.15's field types this file uses.
const SHORT: u16 = 3;
const LONG: u16 = 4;
const RATIONAL: u16 = 5;

/// What a caller's resolution is written as where it has none: 72 an inch.
const DEFAULT_RESOLUTION: (u32, u32) = (72_000, 1000);

/// Wraps a fax's coded data whole in a one-strip TIFF 6.0 file, its directory
/// the fax's parameters as the module header maps them.
///
/// # Errors
/// [`TiffFaxError`] for a parameter set the directory cannot state.
pub fn tiff_fax(fax: &TiffFax<'_>) -> Result<Vec<u8>, TiffFaxError> {
    let params = &fax.params;
    if params.k < 0 && (params.byte_align || params.end_of_line) {
        return Err(TiffFaxError::G4Framing {
            byte_align: params.byte_align,
            end_of_line: params.end_of_line,
        });
    }
    if params.columns != fax.width {
        return Err(TiffFaxError::ColumnsNotWidth {
            columns: params.columns,
            width: fax.width,
        });
    }
    let rows = if params.rows == 0 {
        fax.height
    } else {
        params.rows
    };
    if fax.width == 0 || rows == 0 {
        return Err(TiffFaxError::BadDimensions {
            width: fax.width,
            rows,
        });
    }

    // The table in the module header, top to bottom.
    let (compression, options) = if params.k < 0 {
        (4, Some((T6_OPTIONS, 0)))
    } else if params.k == 0 && params.byte_align && !params.end_of_line {
        (2, None)
    } else {
        let two_dimensional = u32::from(params.k > 0);
        let is_filled = params.byte_align && !ends_a_line_inside_a_byte(fax.data);
        let aligned = u32::from(is_filled) << 2;
        (3, Some((T4_OPTIONS, two_dimensional | aligned)))
    };
    let photometric = u32::from(params.black_is_1);
    let (x, y) = match fax.resolution {
        Some([x, y]) => (rational(x), rational(y)),
        None => (DEFAULT_RESOLUTION, DEFAULT_RESOLUTION),
    };

    let entries: usize = if options.is_some() { 13 } else { 12 };
    let rationals = 8 + 2 + 12 * entries + 4;
    let strip = rationals + 16;
    let end = strip
        .checked_add(fax.data.len())
        .and_then(|end| u32::try_from(end).ok())
        .ok_or(TiffFaxError::TooLong {
            bytes: fax.data.len(),
        })?;
    // `end` fits, so every offset and count before it does.
    let strip_at = strip as u32;
    let bytes = end - strip_at;

    let mut fields: Vec<(u16, u16, u32)> = vec![
        (IMAGE_WIDTH, LONG, fax.width),
        (IMAGE_LENGTH, LONG, rows),
        (BITS_PER_SAMPLE, SHORT, 1),
        (COMPRESSION, SHORT, compression),
        (PHOTOMETRIC, SHORT, photometric),
        (FILL_ORDER, SHORT, 1),
        (STRIP_OFFSETS, LONG, strip_at),
        (ROWS_PER_STRIP, LONG, rows),
        (STRIP_BYTE_COUNTS, LONG, bytes),
        (X_RESOLUTION, RATIONAL, rationals as u32),
        (Y_RESOLUTION, RATIONAL, rationals as u32 + 8),
    ];
    if let Some((tag, value)) = options {
        fields.push((tag, LONG, value));
    }
    fields.push((RESOLUTION_UNIT, SHORT, 2));

    let mut out = Vec::with_capacity(strip + fax.data.len());
    out.extend_from_slice(b"II");
    out.extend_from_slice(&42u16.to_le_bytes());
    out.extend_from_slice(&8u32.to_le_bytes());
    out.extend_from_slice(&(fields.len() as u16).to_le_bytes());
    for (tag, kind, value) in fields {
        out.extend_from_slice(&tag.to_le_bytes());
        out.extend_from_slice(&kind.to_le_bytes());
        out.extend_from_slice(&1u32.to_le_bytes());
        // p.15: a value of four bytes or fewer sits in the entry itself,
        // left-justified; a RATIONAL's eight do not, and the entry holds
        // their offset.
        match kind {
            SHORT => {
                out.extend_from_slice(&(value as u16).to_le_bytes());
                out.extend_from_slice(&[0, 0]);
            }
            _ => out.extend_from_slice(&value.to_le_bytes()),
        }
    }
    out.extend_from_slice(&0u32.to_le_bytes());
    for (numerator, denominator) in [x, y] {
        out.extend_from_slice(&numerator.to_le_bytes());
        out.extend_from_slice(&denominator.to_le_bytes());
    }
    out.extend_from_slice(fax.data);
    Ok(out)
}

/// Whether an EOL of `data` ends inside a byte: eleven zeros or more, which no
/// row's codes have in them, and a one (T.4 4.1.2).
fn ends_a_line_inside_a_byte(data: &[u8]) -> bool {
    let mut zeros = 0usize;
    for &byte in data {
        if byte == 0 {
            zeros = zeros.saturating_add(8);
            continue;
        }
        if zeros.saturating_add(byte.leading_zeros() as usize) >= 11 && byte != 1 {
            return true;
        }
        zeros = byte.trailing_zeros() as usize;
    }
    false
}

/// Samples an inch as a `RATIONAL` over 1000, or 72's where no whole number
/// of thousandths from 1 to `2^32 - 1` states it. One multiplication and
/// IEEE 754's `round`, so every target writes the same numerator (ruling 4).
fn rational(per_inch: f64) -> (u32, u32) {
    let thousandths = (per_inch * 1000.0).round();
    if thousandths.is_finite() && (1.0..=f64::from(u32::MAX)).contains(&thousandths) {
        (thousandths as u32, 1000)
    } else {
        DEFAULT_RESOLUTION
    }
}
