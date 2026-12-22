//! JBIG2 generic-region encoding (ITU-T T.88 6.2.5 and 7.4.6), over the MQ
//! encoder of [`crate::MqEncoder`].
//!
//! # What it writes
//!
//! Clause 6.2's generic region, arithmetically coded, which is what a scanner's
//! output and a bilevel mask are:
//!
//! - All four templates of Figures 8 to 11, their adaptive pixels anywhere in
//!   Figure 7's field.
//! - 6.2.5.7's TPGDON, with the canonical SLTP choice — toggle whenever a row
//!   starts or stops repeating the row above.
//! - 7.4.6's region segment, via [`generic_region_segment`].
//!
//! [`super::encode_symbols`] writes the symbol lineage, and codes each symbol's
//! pixels through [`decisions`] as a region is coded here.
//!
//! **Not written, and each for a reason:**
//!
//! - **MMR generic regions (6.2.6).** [`crate::ccitt_g4_encode`] is the T.6
//!   coder 6.2.6 defers to, and a generic region flags byte with bit 0 set
//!   followed by its output is one. A second copy inside this module would be
//!   a second thing to get wrong.
//! - **6.2.5.7's USESKIP.** Only 6.6.5.1's halftone regions supply a skip
//!   bitmap, and neither they nor the pattern dictionaries they draw (6.6,
//!   6.7) are written.
//!
//! [`generic_region_segment`] emits one segment's *data*, which is what 7.2's
//! segment header wraps. [`super::encode_symbols::page`] writes a page's
//! segments whole.
//!
//! # What adjudicates it
//!
//! **ITU-T T.88 Annex H.1 segment 11**, which publishes nine bytes of coded
//! data *and*, as a picture, the 54 by 44 bitmap they code, at template 0 with
//! TPGDON on and the nominal AT pixels. `jbig2.rs`'s
//! `annex_h_generic_region_re_encodes_to_the_published_bytes` encodes that
//! picture and compares against those bytes. Annex H.2's thirty bytes pin the
//! MQ coder underneath independently.
//!
//! That pins the MQ registers and `BYTEOUT`, `FLUSH`'s trailing `FF AC`,
//! 6.2.5.7's SLTP rule, the AT layout, and *which* pixels template 0 reads.
//! **It does not pin the context numbering.** A context index is only a label
//! into an array whose slots all start identical, so any bijection of the
//! numbering is invisible to a coder, and a published bitstream is something a
//! coder produced. **The numbering is adjudicated by T.88's Figures 8 to 11**,
//! transcribed for all four templates in `jbig2.rs`'s
//! `template_context_bits_match_the_figures`, and by nothing else in this tree.
//!
//! Templates 1 and 3 and adaptive pixels anywhere else have no published
//! bitstream. Their *coding* is held by a round trip through
//! [`super::decode_arithmetic`] and their *positions* by the same figures,
//! which is the weaker of the two claims.
//!
//! # The shape
//!
//! [`Jbig2GenericSource`] is [`crate::PngSource`]'s shape for the reasons
//! `ccitt/encode.rs`'s header sets out against rulings 8 and 11: plain numbers
//! and borrowed bytes in, bytes out.

use super::{packed_size, template_bits, tpgdon_context, Bitmap, RegionInfo, RolledContext};
use crate::mq::encoder::MqEncoder;

/// A bilevel bitmap to be coded: a page, or a symbol of a dictionary.
///
/// Borrowed rather than owned, for [`crate::PngSource`]'s reason: the caller
/// already holds the pixels.
#[derive(Clone, Copy, Debug)]
pub struct Jbig2Raster<'a> {
    pub width: u32,
    pub height: u32,
    /// Bytes from the start of one row to the start of the next. At least
    /// `width.div_ceil(8)`; more means the buffer is padded.
    pub stride: usize,
    /// The rows, most significant bit first, **1 for black** — JBIG2's own
    /// sense (6.2.2), which is what [`crate::jbig2_decode`] returns. A caller
    /// holding a one-bit DeviceGray image inverts here rather than having this
    /// module guess which convention it meant.
    pub data: &'a [u8],
}

/// A packed bilevel region to be coded, and the 6.2.5 parameters it is to be
/// coded under.
#[derive(Clone, Copy, Debug)]
pub struct Jbig2GenericSource<'a> {
    pub width: u32,
    pub height: u32,
    /// 7.4.6.2's GBTEMPLATE, 0 to 3 — Figures 8 to 11.
    pub template: u8,
    /// 7.4.6.2's TPGDON, 6.2.5.7's typical prediction.
    pub tpgdon: bool,
    /// 7.4.6.3's AT pixels, each in Figure 7's field: above the pixel being
    /// coded, or to its left on its own row. Template 0 uses all four; the
    /// others use only the first, and the remaining three are ignored rather
    /// than refused because 7.4.6.3 does not write them at all.
    pub at: [(i8, i8); 4],
    /// As [`Jbig2Raster::stride`].
    pub stride: usize,
    /// As [`Jbig2Raster::data`].
    pub data: &'a [u8],
}

impl<'a> Jbig2GenericSource<'a> {
    fn raster(&self) -> Jbig2Raster<'a> {
        Jbig2Raster {
            width: self.width,
            height: self.height,
            stride: self.stride,
            data: self.data,
        }
    }
}

/// Why nothing was coded.
///
/// A caller describing its own buffer or its own parameters wrongly, never
/// damage in data read from somewhere — [`crate::PngEncodeError`]'s
/// distinction, for the same reason.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Jbig2EncodeError {
    /// A zero width or height, one past the 2 147 483 647 a signed coordinate
    /// reaches, or a size whose packed length overflows a `usize`.
    BadDimensions { width: u32, height: u32 },
    /// A template above 3. There are four figures and no fifth.
    BadTemplate(u8),
    /// An adaptive pixel outside Figure 7's field: one the decoder has not
    /// decided yet when it needs it.
    BadAdaptivePixel { x: i8, y: i8 },
    /// The row stride does not reach the end of a row, so the rows overlap.
    ShortStride { stride: usize, row_bytes: usize },
    /// Fewer bytes than `stride x (height - 1) + row_bytes`. The last row is
    /// charged at its real width rather than at the stride.
    ShortData { have: usize, need: u64 },
    /// More symbols or instances than a segment's 32-bit field counts.
    TooMany { count: usize },
    /// A text region's strip of some other number of rows than 1, 2, 4 or 8.
    BadStrip(u8),
    /// An SBDSOFFSET its five bits do not hold, which are -16 to 15.
    BadOffset(i8),
    /// An instance of a symbol past the last.
    NoSymbol { symbol: u32, symbols: usize },
    /// An instance whose place, or whose distance from the one coded before
    /// it, no signed 32-bit coordinate holds.
    BadPlacement { x: i32, y: i32 },
    /// A segment with more data than its header's 32 bits can say.
    TooLong { bytes: usize },
}

impl core::fmt::Display for Jbig2EncodeError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::BadDimensions { width, height } => {
                write!(f, "bitmap dimensions {width} x {height}")
            }
            Self::BadTemplate(t) => write!(f, "generic region template {t}"),
            Self::BadAdaptivePixel { x, y } => {
                write!(f, "an adaptive pixel at ({x}, {y}), not yet decoded there")
            }
            Self::ShortStride { stride, row_bytes } => {
                write!(f, "stride of {stride} bytes for a row of {row_bytes}")
            }
            Self::ShortData { have, need } => {
                write!(f, "{have} bytes of raster, {need} needed")
            }
            Self::TooMany { count } => {
                write!(
                    f,
                    "{count} symbols or instances, past what a segment counts"
                )
            }
            Self::BadStrip(rows) => write!(f, "a strip of {rows} rows"),
            Self::BadOffset(offset) => write!(f, "an SBDSOFFSET of {offset}"),
            Self::NoSymbol { symbol, symbols } => {
                write!(f, "an instance of symbol {symbol} of {symbols}")
            }
            Self::BadPlacement { x, y } => {
                write!(f, "an instance at ({x}, {y}), out of a coordinate's reach")
            }
            Self::TooLong { bytes } => {
                write!(f, "a segment of {bytes} bytes, past what its header says")
            }
        }
    }
}

impl std::error::Error for Jbig2EncodeError {}

/// How many adaptive pixels a template reads, and 7.4.6.3 and 7.4.2.1.2 write.
pub(super) const fn adaptive_pixels(template: u8) -> usize {
    if template == 0 {
        4
    } else {
        1
    }
}

/// `at` as a context reads it, once `template` is one of the four and every
/// adaptive pixel it uses is in Figure 7's field.
///
/// A pixel outside the field — on the row being decoded at the current pixel
/// or after it, or on a row below — is one the decoder reads as 0 and the
/// encoder as what it will be, so the region would come back as something else.
pub(super) fn adaptive(
    template: u8,
    at: &[(i8, i8); 4],
) -> Result<[(i32, i32); 4], Jbig2EncodeError> {
    if template > 3 {
        return Err(Jbig2EncodeError::BadTemplate(template));
    }
    for &(x, y) in at.iter().take(adaptive_pixels(template)) {
        if y > 0 || (y == 0 && x >= 0) {
            return Err(Jbig2EncodeError::BadAdaptivePixel { x, y });
        }
    }
    Ok(at.map(|(x, y)| (i32::from(x), i32::from(y))))
}

/// Copies the caller's raster into the [`Bitmap`] the contexts are read from,
/// after checking every number the copy depends on.
///
/// The bitmap is a second allocation rather than a view over the caller's
/// bytes, and that is the stride's fault: [`Bitmap`] is packed at exactly
/// `width.div_ceil(8)` a row, while a caller's buffer may be padded. Reading a
/// padded buffer as though it were packed shears the picture by a few pixels a
/// row, which is the failure that looks like a template bug.
pub(super) fn pack(raster: &Jbig2Raster<'_>) -> Result<Bitmap, Jbig2EncodeError> {
    // The checked multiply happens *before* the allocation, exactly as the
    // decoder's does (ruling 1) — here the ceiling is `usize::MAX` because the
    // size is the caller's own buffer rather than an attacker's claim, and what
    // is being caught is the overflow rather than the size. A coordinate is an
    // `i32` to every template, which is the other bound.
    let reaches = |extent: u32| i32::try_from(extent).is_ok();
    let bytes = packed_size(raster.width, raster.height, usize::MAX)
        .filter(|_| reaches(raster.width) && reaches(raster.height))
        .ok_or(Jbig2EncodeError::BadDimensions {
            width: raster.width,
            height: raster.height,
        })?;
    let stride = (raster.width as usize).div_ceil(8);
    if raster.stride < stride {
        return Err(Jbig2EncodeError::ShortStride {
            stride: raster.stride,
            row_bytes: stride,
        });
    }
    // In `u64` and before anything is converted, for `png_encode`'s reason: on
    // a 32-bit target the product overflows a `usize` while still naming a
    // legal region, and an overflowed length is a slice inside the buffer
    // rather than a refusal. The last row is charged at `stride` and not at
    // the caller's stride, because a buffer ending at the final pixel has
    // given us every pixel.
    let need = (raster.stride as u64)
        .saturating_mul(u64::from(raster.height) - 1)
        .saturating_add(stride as u64);
    if (raster.data.len() as u64) < need {
        return Err(Jbig2EncodeError::ShortData {
            have: raster.data.len(),
            need,
        });
    }

    let mut bitmap = Bitmap {
        bits: vec![0u8; bytes],
        width: raster.width,
        height: raster.height,
        stride,
    };
    for y in 0..raster.height as usize {
        let from = y * raster.stride;
        let to = y * stride;
        // Both slices are bounded by the checks above; `get`/`get_mut`
        // regardless (ruling 1).
        if let (Some(src), Some(dst)) = (
            raster.data.get(from..from + stride),
            bitmap.bits.get_mut(to..to + stride),
        ) {
            dst.copy_from_slice(src);
        }
    }
    // The padding bits past `width` in each row's last byte are the caller's,
    // and 6.2.5.2 says every position outside the region reads 0. Clearing
    // them here means nothing that reads the bitmap has to, and means two
    // rasters that differ only in their padding code to the same bytes.
    if raster.width % 8 != 0 {
        let mask = 0xFFu8 << (8 - raster.width % 8);
        for y in 0..raster.height as usize {
            if let Some(byte) = bitmap.bits.get_mut(y * stride + stride - 1) {
                *byte &= mask;
            }
        }
    }
    Ok(bitmap)
}

/// 6.2.5.7's decisions for `bitmap`, each with the context it is made in, in
/// the order [`super::decode_generic_into`] asks its coder for them.
///
/// **The contexts are the decoder's own [`RolledContext`]**, over the finished
/// bitmap: a template reads only pixels decided before the one it is for, so
/// what it finds there is what the decoder will. The two directions must form
/// the identical index from the identical neighbours or nothing decodes, and a
/// second reading of four figures is a second thing to get wrong. What sharing
/// costs is that a defect in it cancels between the two, which is why the guard
/// that matters is T.88 Annex H.1's published bytes rather than a round trip.
pub(super) fn decisions(
    bitmap: &Bitmap,
    template: u8,
    tpgdon: bool,
    at: &[(i32, i32); 4],
    mut each: impl FnMut(usize, u8),
) {
    // 6.2.5.7's LTP, which starts at 0 and is *not* reset per row: SLTP codes
    // the change rather than the state, so a decoder that missed one row would
    // have every later row inverted. That is what makes the toggle below the
    // decision the standard fixes and the row's identity merely the input to
    // it.
    let mut ltp = 0u8;
    for y in 0..bitmap.height {
        if tpgdon {
            let typical = y > 0 && rows_identical(bitmap, y - 1, y);
            let sltp = u8::from(typical != (ltp == 1));
            each(tpgdon_context(template), sltp);
            ltp ^= sltp;
            if ltp == 1 {
                // The decoder copies the row above and asks the coder for
                // nothing, so the encoder must offer it nothing.
                continue;
            }
        }
        let y = y as i32;
        let mut rolled = RolledContext::start(bitmap, template, at, y);
        let mut byte = 0;
        for x in 0..bitmap.width as i32 {
            if x & 7 == 0 {
                byte = bitmap.row_byte(y, x as usize >> 3);
            }
            let pixel = (byte >> (7 - (x & 7))) & 1;
            each(rolled.at(bitmap, at, x, y), pixel as u8);
            rolled.advance(bitmap, x, y, pixel);
        }
    }
}

/// Writes a template's adaptive pixels as 7.4.6.3 and 7.4.2.1.2 have them:
/// four pairs at template 0 and one at the others. Four for every template
/// would put the coded data six bytes late and decode as noise rather than as
/// a slightly wrong picture.
pub(super) fn write_adaptive_pixels(out: &mut Vec<u8>, template: u8, at: &[(i8, i8); 4]) {
    for (dx, dy) in at.iter().take(adaptive_pixels(template)) {
        out.push(*dx as u8);
        out.push(*dy as u8);
    }
}

/// Codes a bilevel region as T.88 6.2.5.7's arithmetic generic region: the MQ
/// bytes alone, with none of 7.4.6's header in front of them.
///
/// This is the half a caller wants when it is assembling a segment itself, and
/// the half T.88 Annex H.1 segment 11 publishes nine bytes of.
///
/// # Errors
/// Any [`Jbig2EncodeError`] — a raster or a template that does not describe a
/// region.
pub fn generic_encode(source: &Jbig2GenericSource<'_>) -> Result<Vec<u8>, Jbig2EncodeError> {
    let at = adaptive(source.template, &source.at)?;
    let bitmap = pack(&source.raster())?;
    let mut encoder = MqEncoder::new(1 << template_bits(source.template));
    decisions(&bitmap, source.template, source.tpgdon, &at, |cx, pixel| {
        encoder.encode_at(cx, pixel);
    });
    Ok(encoder.flush())
}

/// Whether two rows hold the same pixels — 6.2.5.7's LTP condition.
///
/// Compared over the packed bytes rather than pixel by pixel, which is exact
/// because [`pack`] has already cleared the padding bits past `width`.
fn rows_identical(bitmap: &Bitmap, a: u32, b: u32) -> bool {
    let stride = bitmap.stride;
    let (Some(x), Some(y)) = (
        bitmap
            .bits
            .get(a as usize * stride..(a as usize + 1) * stride),
        bitmap
            .bits
            .get(b as usize * stride..(b as usize + 1) * stride),
    ) else {
        return false;
    };
    x == y
}

/// The **data** of one immediate generic region segment (T.88 7.4.6): 7.4.1's
/// seventeen-byte region information field, 7.4.6.2's flags, 7.4.6.3's AT
/// pixels, and the coded data.
///
/// What 7.2's segment header wraps, and nothing more — no segment number, no
/// referred-to segments, no page association, no page information segment and
/// no file header. Those belong to whoever is assembling a stream, because the
/// numbering of segments is a property of the stream and not of a region.
///
/// `x`, `y` and `op` are 7.4.1's placement: where the region lands on the page
/// and which of 7.4.1.5's five combination operators composites it. `op` is
/// masked to three bits, which is the field's width.
///
/// # Errors
/// Any [`Jbig2EncodeError`], from [`generic_encode`].
pub fn generic_region_segment(
    source: &Jbig2GenericSource<'_>,
    x: u32,
    y: u32,
    op: u8,
) -> Result<Vec<u8>, Jbig2EncodeError> {
    let coded = generic_encode(source)?;
    let info = RegionInfo {
        width: source.width,
        height: source.height,
        x,
        y,
        op,
        coloured: false,
    };
    let (template, tpgdon) = (source.template, source.tpgdon);
    Ok(region_data(&info, template, tpgdon, &source.at, &coded))
}

/// 7.4.6's segment data for the region `info` places, `coded` being its pixels
/// under the other three.
pub(super) fn region_data(
    info: &RegionInfo,
    template: u8,
    tpgdon: bool,
    at: &[(i8, i8); 4],
    coded: &[u8],
) -> Vec<u8> {
    let mut out = Vec::with_capacity(coded.len() + 26);
    info.write(&mut out);
    // 7.4.6.2: bit 0 MMR (never set here — see the module header), bits 1-2
    // the template, bit 3 TPGDON.
    out.push((u8::from(tpgdon) << 3) | (template << 1));
    write_adaptive_pixels(&mut out, template, at);
    out.extend_from_slice(coded);
    out
}
