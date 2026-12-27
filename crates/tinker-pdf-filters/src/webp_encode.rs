//! WebP, written (RFC 9649): the lossless bitstream of §3 in the simple file of
//! §2.6, which carries alpha.
//!
//! Feature documentation: `docs/features/filters.md`.
//!
//! [`webp_encode_lossless`] writes an image in four moves:
//!
//! - **a plan**, which of §3.5's transforms it goes through (`transforms.rs`).
//!   Each of a few plans is tried by a quick parse of pieces from all over the
//!   image, and those that came cheapest are written whole;
//! - **a parse** into tokens, §3.6.2's literals, places in the colour cache and
//!   copies (`parse.rs`): a shortest path over all the pixels at what each
//!   token costs;
//! - **the codes** (`codes.rs`), a group of five for each part of the image whose
//!   symbols differ enough to pay for one (`groups.rs`, §3.7.2.2's meta prefix
//!   codes);
//! - and the bits (`vp8l.rs`). Predictors, multipliers, palettes and groups are
//!   sent as images themselves (§3.6.1), by the same parse and the same codes.
//!
//! **Every choice is made on a price in integers**: a count's logarithm, from a
//! table that integer arithmetic made (`prices.rs`). A file is a function of its
//! source and its options on every target (ruling 4).
//!
//! # Lossless
//!
//! A decode gives back every sample, the colour of a pixel no one sees for its
//! alpha of nought among them, which §3.1 says the format keeps. A caller who
//! has no use for those colours says so ([`WebpHidden::Cleared`]).
//!
//! # Bounds
//!
//! The source is a caller's raster and not a file, so nothing degrades: what is
//! no picture a WebP holds is refused by name ([`WebpEncodeError`]) before
//! anything is written, and no budget of samples is charged, for `png_encode`'s
//! reason. What is done for a pixel is bounded at each effort by constants
//! (`vp8l::Params`), whatever the picture shows: how many places a copy is
//! looked for at and how much of them is compared, how many modes, multipliers
//! and block sizes are weighed, how many times it is all gone over. What is held
//! beside the source and the file is six or seven 32-bit words a pixel.
//!
//! # What holds it
//!
//! The tests read every file back with this crate's decoder, which is held to
//! files another encoder wrote (`tests/image_fixtures.rs`): the round trip alone
//! would pass a misreading of the format the two directions share.
//! `tests/webp_sizes.tsv` has what the committed pictures come to at each effort,
//! beside what `png_encode` makes of them.

mod codes;
mod groups;
mod parse;
#[cfg(test)]
mod tests;
mod transforms;
mod vp8l;

use transforms::Raster;

/// §3.4: the longest side. A header has fourteen bits for each, less one.
const MAX_SIDE: u32 = 1 << 14;

/// What a [`WebpSource`] holds of each pixel, a byte a sample.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WebpSamples {
    /// One: grey.
    Grey,
    /// Two: grey and alpha.
    GreyAlpha,
    /// Three: red, green and blue.
    Rgb,
    /// Four: red, green, blue and alpha.
    Rgba,
}

impl WebpSamples {
    /// How many bytes a pixel is.
    #[must_use]
    pub const fn per_pixel(self) -> usize {
        match self {
            Self::Grey => 1,
            Self::GreyAlpha => 2,
            Self::Rgb => 3,
            Self::Rgba => 4,
        }
    }
}

/// An interleaved 8-bit raster, and where its rows begin.
///
/// Borrowed for [`crate::PngSource`]'s reason: the caller already holds the
/// pixels. An alpha is as RFC 9649 has it, not multiplied into the colour.
#[derive(Clone, Copy, Debug)]
pub struct WebpSource<'a> {
    pub width: u32,
    pub height: u32,
    /// What a pixel is. The format has red, green, blue and alpha of every one:
    /// a grey is written as all three of the colours, and a pixel without an
    /// alpha as opaque.
    pub samples: WebpSamples,
    /// Bytes from the start of one row to the start of the next. At least
    /// `width x samples.per_pixel()`; more means the buffer is padded and the
    /// tail of each row is not read.
    pub stride: usize,
    pub data: &'a [u8],
}

/// How hard an encode works for a smaller file.
///
/// Every effort writes what every decoder reads, in time that goes with the
/// number of pixels whatever they show. A slower one weighs what each faster one
/// does among the rest, so its file is never larger.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum WebpEffort {
    /// One parse, a few places for a copy to come from, a few predictors: for
    /// output written once and read once.
    Fast,
    /// Two parses of each of the two best plans, every predictor over blocks as
    /// small as eight pixels, more places and more groups of codes: for
    /// pictures written once and read many times.
    #[default]
    Ratio,
    /// More of each, over all of an image where the others try a part, and
    /// blocks of four pixels: several times slower than `Ratio`, for a little
    /// less.
    Dense,
}

impl WebpEffort {
    /// Every effort, the fastest first.
    pub const ALL: [WebpEffort; 3] = [Self::Fast, Self::Ratio, Self::Dense];
}

/// What becomes of the colour of a pixel whose alpha is nought, which is not
/// seen however the picture is shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum WebpHidden {
    /// It is written as it is, so that a decode gives back every sample.
    #[default]
    Kept,
    /// It is written as black, which takes less where the colours vary. A decode
    /// gives those pixels back as nought in all four channels, and every other
    /// as it was.
    Cleared,
}

/// Everything about a lossless encode that is not the pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WebpLosslessOptions {
    pub effort: WebpEffort,
    pub hidden: WebpHidden,
}

/// Why a raster could not be written. Every variant is the caller describing its
/// own buffer wrongly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WebpEncodeError {
    /// A side of no pixels, or of more than the 16 384 a header has room for
    /// (§3.4).
    BadDimensions { width: u32, height: u32 },
    /// The stride is shorter than one row of pixels.
    ShortStride { stride: usize, row_bytes: u64 },
    /// The buffer ends before the last row does, which is charged at its own
    /// length and not at the stride.
    ShortData { have: usize, need: u64 },
}

impl core::fmt::Display for WebpEncodeError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::BadDimensions { width, height } => {
                write!(f, "a WebP of {width} x {height}, of 1 to {MAX_SIDE} a side")
            }
            Self::ShortStride { stride, row_bytes } => {
                write!(f, "a stride of {stride} for rows of {row_bytes} bytes")
            }
            Self::ShortData { have, need } => {
                write!(f, "{have} bytes of raster, {need} needed")
            }
        }
    }
}

impl std::error::Error for WebpEncodeError {}

/// `source` as a WebP file that a decode gives back exactly.
///
/// # Errors
/// Any [`WebpEncodeError`].
pub fn webp_encode_lossless(
    source: &WebpSource<'_>,
    options: &WebpLosslessOptions,
) -> Result<Vec<u8>, WebpEncodeError> {
    let mut pixels = source.pixels()?;
    if options.hidden == WebpHidden::Cleared {
        for argb in pixels.iter_mut().filter(|argb| **argb >> 24 == 0) {
            *argb = 0;
        }
    }
    let raster = Raster {
        pixels: &pixels,
        width: source.width as usize,
    };
    Ok(file(b"VP8L", &vp8l::stream(raster, options.effort)))
}

impl WebpSource<'_> {
    /// Refuses, by name, what is no picture a WebP holds.
    fn check(&self) -> Result<(), WebpEncodeError> {
        let (width, height) = (self.width, self.height);
        let sides = 1..=MAX_SIDE;
        if !sides.contains(&width) || !sides.contains(&height) {
            return Err(WebpEncodeError::BadDimensions { width, height });
        }
        // At most 16 384 pixels of four bytes.
        let row_bytes = u64::from(width) * self.samples.per_pixel() as u64;
        let stride = self.stride as u64;
        if stride < row_bytes {
            return Err(WebpEncodeError::ShortStride {
                stride: self.stride,
                row_bytes,
            });
        }
        let above = stride.saturating_mul(u64::from(height) - 1);
        let need = above.saturating_add(row_bytes);
        if (self.data.len() as u64) < need {
            return Err(WebpEncodeError::ShortData {
                have: self.data.len(),
                need,
            });
        }
        Ok(())
    }

    /// The raster as ARGB words, row by row.
    fn pixels(&self) -> Result<Vec<u32>, WebpEncodeError> {
        self.check()?;
        let (width, height) = (self.width as usize, self.height as usize);
        let per_pixel = self.samples.per_pixel();
        let mut pixels = Vec::with_capacity(width * height);
        for row in self.data.chunks(self.stride).take(height) {
            let samples = row[..width * per_pixel].chunks_exact(per_pixel);
            pixels.extend(samples.map(|samples| {
                let [red, green, blue, alpha] = match *samples {
                    [grey] => [grey, grey, grey, 255],
                    [grey, alpha] => [grey, grey, grey, alpha],
                    [red, green, blue] => [red, green, blue, 255],
                    [red, green, blue, alpha] => [red, green, blue, alpha],
                    // A pixel is one to four bytes.
                    _ => [0; 4],
                };
                u32::from_be_bytes([alpha, red, green, blue])
            }));
        }
        Ok(pixels)
    }
}

/// The simple file (§2.4, §2.6): the RIFF header, and one chunk, padded to an
/// even length.
///
/// Its sizes fit their 32 bits: a side is at most 16 384 pixels, and a pixel
/// that no code shortens takes about 32 bits.
fn file(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let padding = data.len() % 2;
    // What comes after the size: `WEBP`, and the chunk with its own header.
    let riff = 4 + 8 + data.len() + padding;
    let mut out = Vec::with_capacity(8 + riff);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(riff as u32).to_le_bytes());
    out.extend_from_slice(b"WEBP");
    out.extend_from_slice(kind);
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(data);
    out.extend(std::iter::repeat_n(0, padding));
    out
}
