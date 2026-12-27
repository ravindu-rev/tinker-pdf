//! Sixteen bits a component (`docs/design/sixteen-bit.md`): the 16-bit
//! formats' storage, and each canvas operation at sixteen bits by **twin
//! arithmetic** — today's 8-bit answer from the top bytes, by today's own
//! functions, called rather than transcribed; the same formula at sixteen
//! bits; and the 16-bit answer held into the 8-bit answer's interval
//! (H-140's (A), ruling 23). So the top byte of every sample is the byte an
//! 8-bit canvas holds in the same place after the same operations, and the
//! low byte refines it.
//!
//! A 16-bit canvas stores each component as two bytes, big-endian, in its
//! 8-bit format's component order, alpha last where that format has it last:
//! its rows' even bytes are the 8-bit rows. Its stride is in
//! [`PixelFormat::pixel_bytes`].
//!
//! # What computes at sixteen bits, and what is today's byte widened
//!
//! At sixteen bits: an operation's alpha (`q16`), the effective alpha of a
//! fill, a sampled pixel and a composite, `blend`'s `Normal` path through both
//! of its backdrop branches over every format (plates included), a
//! non-isolated group's backdrop alpha, adoption and removal of a backdrop,
//! knockout, recolouring, every blend mode — 11.3.5's formulas over
//! `0..=65 535` (`BlendMode::apply16`, `apply_nonseparable16`), an ink
//! buffer's modes complemented and its non-separable modes through light at
//! sixteen bits — and every read of one format into another whose relation
//! is stated at sixteen bits: the same format's samples, grey, light,
//! 8.6.4.4's ink and its inverse, and Lab through `tinker-pdf-color`'s 16-bit
//! conversions. A read across where plates meet another format takes today's
//! byte, widened; a coverage, a sampled level and a resolved colour enter
//! widened, until RC-07.5, RC-07.6 and RC-07.10 hand them over at sixteen
//! bits. Each of those is today's byte in its top byte, as every other
//! sample is. Plates composited into light or ink
//! ([`Canvas::composite_plates_into`]) are taken there at sixteen bits, by the
//! spots' colours at the tints between their entries.

use super::{
    blend_marked, blend_plates, color_channels, encode_in, grouped_channel, light_ink, mask_value,
    mul255, nearest_level, operation_level, pixel_of, place, plate_pixel_from, plate_word,
    removal_factor, removed, under, BlendMode, Canvas, Channels, Color, InkTables, Marks, Mask,
    MaskKind, PixelFormat, PlateInk, SpotColour, MAX_SPOT_PLATES, STOP_EVERY,
};
use crate::fill::WideMask;
use crate::stripes::{mean_coverage, StripeMask};

/// The most components a pixel carries: sixty-eight colour channels and an
/// alpha, a plates pixel at the spot cap.
const MAX_COMPONENTS: usize = 5 + MAX_SPOT_PLATES;

/// A byte at sixteen bits: the byte in its top byte and again in its low one,
/// `257·b`, so `b / 255` is exactly `widen(b) / 65 535`.
#[must_use]
pub const fn widen(byte: u8) -> u16 {
    byte as u16 * 257
}

/// `value` held into the interval of `byte`, `256·byte ..= 256·byte + 255`:
/// (A) at one rounding point.
#[must_use]
pub(crate) const fn hold(value: u32, byte: u8) -> u32 {
    let low = 256 * byte as u32;
    if value < low {
        low
    } else if value > low + 255 {
        low + 255
    } else {
        value
    }
}

/// `a·b / 65 535`, rounded to nearest. 65 535 is odd and `2·a·b` even, so the
/// quotient is never a half and the integer form has no tie to break. In
/// `u64`: each operand is at most 65 535, and a weighted sum of two at most
/// twice that.
#[must_use]
pub(crate) fn mul16(a: u32, b: u32) -> u32 {
    ((u64::from(a) * u64::from(b) + 32_767) / 65_535) as u32
}

/// `x` in `0..=1` at sixteen bits, held to `byte`, the byte today's
/// arithmetic rounds `x` to: `hold(round(65 535·x), byte)`. Not a number is
/// zero.
#[must_use]
pub(crate) fn q16(x: f64, byte: u8) -> u32 {
    let wide = if x.is_nan() {
        0
    } else {
        (x.clamp(0.0, 1.0) * 65_535.0).round() as u32
    };
    hold(wide, byte)
}

/// A fill's coverage, read at both depths: a [`Mask`]'s bytes, each widened
/// at sixteen bits, or a [`WideMask`]'s samples, each its top byte at eight
/// (`docs/design/sixteen-bit.md`, "Coverage").
#[derive(Clone, Copy)]
pub(super) enum Cover<'a> {
    /// An 8-bit mask.
    Bytes(&'a Mask),
    /// A 16-bit mask.
    Wide(&'a WideMask),
}

impl Cover<'_> {
    /// The canvas pixels the coverage reaches, as [`Mask::overlap_at`].
    fn overlap_at(self, origin: (i32, i32), width: u32, height: u32) -> (u32, u32, u32, u32) {
        match self {
            Cover::Bytes(mask) => mask.overlap_at(origin, width, height),
            Cover::Wide(mask) => mask.overlap_at(origin, width, height),
        }
    }

    /// The coverage at a device pixel: its byte, and its sixteen bits.
    fn at(self, x: i32, y: i32) -> (u8, u32) {
        match self {
            Cover::Bytes(mask) => {
                let byte = mask.at(x, y);
                (byte, u32::from(widen(byte)))
            }
            Cover::Wide(mask) => {
                let wide = mask.at(x, y);
                ((wide >> 8) as u8, u32::from(wide))
            }
        }
    }
}

/// An operation's alpha at both depths: today's level, and `q16` of the
/// clamped alpha held to it; a whole alpha where it is not finite, as today.
fn operation_levels(alpha: f64) -> (u32, u32) {
    if !alpha.is_finite() {
        return (255, 65_535);
    }
    let level = operation_level(alpha);
    (level, q16(alpha, level as u8))
}

/// A sampled pixel's alpha at both depths, as [`Canvas::blend_pixel_inked`]
/// makes its level: `nearest_level`, and `q16` held to it.
fn pixel_levels(alpha: f64) -> (u32, u32) {
    let level = nearest_level(alpha.clamp(0.0, 1.0) * 255.0);
    (level, q16(alpha, level.min(255) as u8))
}

/// Sample `i` of a 16-bit pixel's bytes, big-endian; zero past them.
pub(crate) fn sample(pixel: &[u8], i: usize) -> u32 {
    match (pixel.get(2 * i), pixel.get(2 * i + 1)) {
        (Some(&high), Some(&low)) => u32::from(u16::from_be_bytes([high, low])),
        _ => 0,
    }
}

/// Writes `value`, held to `0..=65 535`, as sample `i` of a 16-bit pixel.
pub(crate) fn set_sample(pixel: &mut [u8], i: usize, value: u32) {
    let bytes = (value.min(65_535) as u16).to_be_bytes();
    if let Some(slot) = pixel.get_mut(2 * i..2 * i + 2) {
        slot.copy_from_slice(&bytes);
    }
}

/// The 8-bit twin of a 16-bit pixel: each sample's top byte, into `out`.
pub(super) fn tops(pixel: &[u8], out: &mut [u8]) {
    for (i, slot) in out.iter_mut().enumerate() {
        *slot = pixel.get(2 * i).copied().unwrap_or(0);
    }
}

/// A colour in 16-bit sRGB with alpha: [`Color`] at two bytes a component,
/// 65 535 the most light and opaque (`docs/design/sixteen-bit.md`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Color16 {
    /// Red.
    pub r: u16,
    /// Green.
    pub g: u16,
    /// Blue.
    pub b: u16,
    /// Alpha, where 65 535 is opaque.
    pub a: u16,
}

impl Color16 {
    /// A byte colour at sixteen bits: each channel widened, `257·v`.
    #[must_use]
    pub const fn widen(color: Color) -> Color16 {
        Color16 {
            r: widen(color.r),
            g: widen(color.g),
            b: widen(color.b),
            a: widen(color.a),
        }
    }

    /// The top bytes: the 8-bit colour this one refines.
    #[must_use]
    pub const fn top(self) -> Color {
        Color {
            r: (self.r >> 8) as u8,
            g: (self.g >> 8) as u8,
            b: (self.b >> 8) as u8,
            a: (self.a >> 8) as u8,
        }
    }
}

/// 8.6.4.4's ink-to-light relation at sixteen bits, `R = (1 − C)(1 − K)`,
/// each channel held to [`cmyk_to_rgb`](super::cmyk_to_rgb) of the top bytes.
fn cmyk_to_rgb16(ink: [u32; 4]) -> [u32; 3] {
    let top = |v: u32| (v >> 8) as u8;
    let (r, g, b) = super::cmyk_to_rgb(top(ink[0]), top(ink[1]), top(ink[2]), top(ink[3]));
    let white = 65_535 - ink[3].min(65_535);
    let light = |v: u32| mul16(65_535 - v.min(65_535), white);
    [
        hold(light(ink[0]), r),
        hold(light(ink[1]), g),
        hold(light(ink[2]), b),
    ]
}

/// [`rgb_to_cmyk`](super::rgb_to_cmyk) at sixteen bits — maximum undercolour
/// removal, `K = 1 − max(R, G, B)` — each ink held to the byte of the top
/// bytes' answer.
fn rgb_to_cmyk16(light: [u32; 3]) -> [u32; 4] {
    let top = |v: u32| (v >> 8) as u8;
    let (c, m, y, k) = super::rgb_to_cmyk(top(light[0]), top(light[1]), top(light[2]));
    let white = light[0].max(light[1]).max(light[2]).min(65_535);
    let wide = if white == 0 {
        [0, 0, 0, 65_535]
    } else {
        let ink = |v: u32| {
            65_535
                - ((u64::from(v) * 65_535 + u64::from(white) / 2) / u64::from(white)).min(65_535)
                    as u32
        };
        [ink(light[0]), ink(light[1]), ink(light[2]), 65_535 - white]
    };
    [
        hold(wide[0], c),
        hold(wide[1], m),
        hold(wide[2], y),
        hold(wide[3], k),
    ]
}

/// The grey a 16-bit colour reads as, by [`Color::luma`]'s weights, held to
/// `luma` of its top bytes.
pub(crate) fn luma16(color: Color16, today: u8) -> u32 {
    let value =
        (u64::from(color.r) * 299 + u64::from(color.g) * 587 + u64::from(color.b) * 114 + 500)
            / 1000;
    hold(value.min(65_535) as u32, today)
}

/// `Lum` of 11.3.5.3 at sixteen bits, 0.30, 0.59 and 0.11 as
/// [`luminosity`](super::luminosity) weighs the bytes, held to `today`, that
/// read of the top bytes.
fn luminosity16(light: [u32; 3], today: u8) -> u32 {
    let value =
        (u64::from(light[0]) * 300 + u64::from(light[1]) * 590 + u64::from(light[2]) * 110 + 500)
            / 1000;
    hold(value.min(65_535) as u32, today)
}

/// A 16-bit pixel of `format`, its 8-bit format, read as a soft mask at
/// sixteen bits ([`Canvas::to_wide_mask`]): its alpha sample, or `Lum` of its
/// light, each held to `byte`, what [`mask_value`] reads off its top bytes.
fn mask_value16(kind: MaskKind, format: PixelFormat, pixel: &[u8], byte: u8) -> u32 {
    let at = |i: usize| sample(pixel, i);
    let value = match (kind, format) {
        (MaskKind::Alpha, PixelFormat::Gray8 | PixelFormat::Rgb8 | PixelFormat::Bgr8) => 65_535,
        (MaskKind::Alpha, PixelFormat::GrayA8) => at(1),
        (MaskKind::Alpha, PixelFormat::Rgba8 | PixelFormat::Bgra8 | PixelFormat::LabA8) => at(3),
        (MaskKind::Alpha, PixelFormat::CmykA8) => at(4),
        (MaskKind::Alpha, PixelFormat::Plates { .. }) => at((pixel.len() / 2).saturating_sub(1)),
        (MaskKind::Luminosity, PixelFormat::Gray8 | PixelFormat::GrayA8) => at(0),
        (MaskKind::Luminosity, PixelFormat::Rgb8 | PixelFormat::Rgba8) => {
            return luminosity16([at(0), at(1), at(2)], byte);
        }
        (MaskKind::Luminosity, PixelFormat::Bgr8 | PixelFormat::Bgra8) => {
            return luminosity16([at(2), at(1), at(0)], byte);
        }
        (MaskKind::Luminosity, PixelFormat::CmykA8 | PixelFormat::Plates { .. }) => {
            return luminosity16(cmyk_to_rgb16([at(0), at(1), at(2), at(3)]), byte);
        }
        (MaskKind::Luminosity, PixelFormat::LabA8) => {
            return luminosity16(lab_to_rgb16([at(0), at(1), at(2)]), byte);
        }
        _ => u32::from(widen(byte)),
    };
    hold(value, byte)
}

/// A [`PixelFormat::LabA16`] pixel's three samples as sRGB at sixteen bits:
/// the encoding `L/100`, `(a + 128)/255`, `(b + 128)/255` read at sixteen
/// bits through `tinker-pdf-color`'s 16-bit evaluation, each channel held to
/// [`lab_to_rgb`](super::lab_to_rgb) of the top bytes.
fn lab_to_rgb16(lab: [u32; 3]) -> [u32; 3] {
    let top = |v: u32| (v >> 8) as u8;
    let (r, g, b) = super::lab_to_rgb(top(lab[0]), top(lab[1]), top(lab[2]));
    let unit = |v: u32| f64::from(v) / 65_535.0;
    let [wr, wg, wb] = tinker_pdf_color::lab_to_srgb16(
        unit(lab[0]) * 100.0,
        unit(lab[1]) * 255.0 - 128.0,
        unit(lab[2]) * 255.0 - 128.0,
    );
    [
        hold(u32::from(wr), r),
        hold(u32::from(wg), g),
        hold(u32::from(wb), b),
    ]
}

/// A 16-bit colour as [`PixelFormat::LabA16`]'s three samples: `srgb_to_lab16`
/// encoded as the 8-bit buffer encodes, at sixteen bits, each held to
/// [`lab_bytes`](super::lab_bytes) of the top bytes.
fn lab_samples16(color: Color16, today: (u8, u8, u8)) -> [u32; 3] {
    let (l, a, b) = tinker_pdf_color::srgb_to_lab16(color.r, color.g, color.b);
    let sample = |v: f64| (v.clamp(0.0, 1.0) * 65_535.0).round() as u32;
    [
        hold(sample(l / 100.0), today.0),
        hold(sample((a + 128.0) / 255.0), today.1),
        hold(sample((b + 128.0) / 255.0), today.2),
    ]
}

/// [`SpotColour`]'s two tables at sixteen bits, each entry's top byte its byte
/// (`docs/design/sixteen-bit.md`, "Plates composited"): 65 535 the most light, and
/// solid ink.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WideSpotColour {
    /// The light at each tint.
    pub light: [[u16; 3]; 256],
    /// The ink at each tint.
    pub ink: [[u16; 4]; 256],
}

impl WideSpotColour {
    /// White light and no ink at every tint, as [`SpotColour::white`] has them.
    #[must_use]
    pub fn white() -> WideSpotColour {
        WideSpotColour {
            light: [[65_535; 3]; 256],
            ink: [[0; 4]; 256],
        }
    }
}

/// What a table of 256 entries, at even steps from no tint to a whole one, has at
/// `tint`: a mean of the two that it lies between, each by how near it is, held to
/// `today`, the byte that the tint's top byte has.
fn at_tint<const N: usize>(
    entry: impl Fn(usize) -> [u16; N],
    tint: u32,
    today: [u8; N],
) -> [u32; N] {
    let tint = tint.min(65_535);
    let (at, part) = ((tint / 257) as usize, tint % 257);
    let (low, high) = (entry(at), entry((at + 1).min(255)));
    let mut mixed = [0; N];
    for (i, slot) in mixed.iter_mut().enumerate() {
        let mean = u32::from(low[i]) * (257 - part) + u32::from(high[i]) * part;
        *slot = hold((mean + 128) / 257, today[i]);
    }
    mixed
}

impl SpotColour {
    /// The light at a tint of sixteen bits.
    fn light16(&self, tint: u32) -> [u32; 3] {
        let today = self.light[usize::from((tint >> 8) as u8)];
        match &self.wide {
            Some(wide) => at_tint(|t| wide.light[t], tint, today),
            None => at_tint(|t| self.light[t].map(widen), tint, today),
        }
    }

    /// The ink at a tint of sixteen bits.
    fn ink16(&self, tint: u32) -> [u32; 4] {
        let today = self.ink[usize::from((tint >> 8) as u8)];
        match &self.wide {
            Some(wide) => at_tint(|t| wide.ink[t], tint, today),
            None => at_tint(|t| self.ink[t].map(widen), tint, today),
        }
    }
}

/// [`rgb_to_cmyk`](super::rgb_to_cmyk) of a light at sixteen bits, each ink's top byte
/// that of the light's top bytes.
#[must_use]
pub fn rgb_to_cmyk_wide(light: [u16; 3]) -> [u16; 4] {
    rgb_to_cmyk16(light.map(u32::from)).map(|ink| ink as u16)
}

/// A pixel of `format`, a format of 8-bit storage, read as a colour at
/// sixteen bits from its samples `wide`, its top bytes `narrow`: as
/// [`pixel_of`] reads `narrow`, each channel held to that colour.
pub(crate) fn pixel16_of(format: PixelFormat, wide: &[u32], narrow: &[u8]) -> Option<Color16> {
    let today = pixel_of(format, narrow)?;
    let at = |i: usize| wide.get(i).copied().unwrap_or(0);
    let (light, alpha) = match format {
        PixelFormat::Gray8 => ([at(0); 3], 65_535),
        PixelFormat::GrayA8 => ([at(0); 3], at(1)),
        PixelFormat::Rgb8 => ([at(0), at(1), at(2)], 65_535),
        PixelFormat::Rgba8 => ([at(0), at(1), at(2)], at(3)),
        PixelFormat::Bgr8 => ([at(2), at(1), at(0)], 65_535),
        PixelFormat::Bgra8 => ([at(2), at(1), at(0)], at(3)),
        PixelFormat::CmykA8 => (cmyk_to_rgb16([at(0), at(1), at(2), at(3)]), at(4)),
        PixelFormat::LabA8 => (lab_to_rgb16([at(0), at(1), at(2)]), at(3)),
        PixelFormat::Plates { spots } => (
            cmyk_to_rgb16([at(0), at(1), at(2), at(3)]),
            at(4 + spots.count()),
        ),
        _ => return Some(Color16::widen(today)),
    };
    let held = |v: u32, byte: u8| hold(v, byte) as u16;
    Some(Color16 {
        r: held(light[0], today.r),
        g: held(light[1], today.g),
        b: held(light[2], today.b),
        a: held(alpha, today.a),
    })
}

/// A colour at sixteen bits in `format`'s storage, `format` a format of
/// 8-bit storage: as [`encode_in`] encodes `today` — its top bytes — each
/// component held to that word. Light becomes ink by maximum undercolour
/// removal at sixteen bits, and by `tables`, which are bytes, widened.
pub(crate) fn encode16_in(
    format: PixelFormat,
    color: Color16,
    today: Color,
    tables: Option<&InkTables>,
) -> [u32; 5] {
    let word = encode_in(format, today, tables);
    let a = u32::from(color.a);
    let (r, g, b) = (u32::from(color.r), u32::from(color.g), u32::from(color.b));
    let ink = |tables: Option<&InkTables>| match tables {
        Some(_) => [0, 1, 2, 3].map(|i| u32::from(widen(word[i]))),
        None => rgb_to_cmyk16([r, g, b]),
    };
    let wide = match format {
        PixelFormat::Gray8 => [luma16(color, word[0]), 0, 0, 0, 0],
        PixelFormat::GrayA8 => [luma16(color, word[0]), a, 0, 0, 0],
        PixelFormat::Rgb8 => [r, g, b, 0, 0],
        PixelFormat::Rgba8 => [r, g, b, a, 0],
        PixelFormat::Bgr8 => [b, g, r, 0, 0],
        PixelFormat::Bgra8 => [b, g, r, a, 0],
        PixelFormat::CmykA8 | PixelFormat::Plates { .. } => {
            let [c, m, y, k] = ink(tables);
            [c, m, y, k, a]
        }
        PixelFormat::LabA8 => {
            let [l, la, lb] = lab_samples16(color, (word[0], word[1], word[2]));
            [l, la, lb, a, 0]
        }
        _ => word.map(|v| u32::from(widen(v))),
    };
    let mut held = [0u32; 5];
    for (slot, (value, byte)) in held.iter_mut().zip(wide.iter().zip(word)) {
        *slot = hold(*value, byte);
    }
    held
}

/// `src`'s pixel `(sx, sy)` read across into `format`'s storage, `format` a
/// format of 8-bit storage, at both depths: `out8` the bytes today's read of
/// `src`'s top bytes gives — the same format's bytes straight across, a read
/// where plates meet another format by [`plate_pixel_from`], and any other
/// through [`pixel_of`] and [`encode_in`], light becoming ink by `tables` —
/// and `out16` the same read at sixteen bits, held to them. Hands back the
/// source's alpha at both depths; `None` off `src`, or where `out8` and
/// `out16` are not `format`'s components wide.
pub(super) fn read_across(
    src: &Canvas,
    sx: u32,
    sy: u32,
    format: PixelFormat,
    tables: Option<&InkTables>,
    out8: &mut [u8],
    out16: &mut [u32],
) -> Option<(u32, u32)> {
    if sx >= src.width || sy >= src.height {
        return None;
    }
    let components = format.components();
    if out8.len() != components || out16.len() != components {
        return None;
    }
    let from = src.format.narrow();
    let from_components = from.components();
    let pixel_bytes = src.format.pixel_bytes();
    let base = (sy as usize) * src.stride + (sx as usize) * pixel_bytes;
    let raw = src.data.get(base..base + pixel_bytes)?;
    let mut narrow = [0u8; MAX_COMPONENTS];
    let mut wide = [0u32; MAX_COMPONENTS];
    let narrow = narrow.get_mut(..from_components)?;
    let wide = wide.get_mut(..from_components)?;
    if src.format.is_wide() {
        tops(raw, narrow);
        for (i, slot) in wide.iter_mut().enumerate() {
            *slot = sample(raw, i);
        }
    } else {
        narrow.copy_from_slice(raw);
        for (slot, byte) in wide.iter_mut().zip(narrow.iter()) {
            *slot = u32::from(widen(*byte));
        }
    }
    let (alpha8, alpha16) = if from.has_alpha() {
        let at = color_channels(from);
        (
            u32::from(narrow.get(at).copied().unwrap_or(0)),
            wide.get(at).copied().unwrap_or(0),
        )
    } else {
        (255, 65_535)
    };
    if from == format {
        out8.copy_from_slice(narrow);
        out16.copy_from_slice(wide);
        return Some((alpha8, alpha16));
    }
    let plates =
        matches!(from, PixelFormat::Plates { .. }) || matches!(format, PixelFormat::Plates { .. });
    if plates {
        if !plate_pixel_from(from, narrow, alpha8 as u8, format, tables, out8) {
            return None;
        }
        for (slot, byte) in out16.iter_mut().zip(out8.iter()) {
            *slot = u32::from(widen(*byte));
        }
        return Some((alpha8, alpha16));
    }
    let today = pixel_of(from, narrow)?;
    let color = pixel16_of(from, wide, narrow)?;
    let word8 = encode_in(format, today, tables);
    let word16 = encode16_in(format, color, today, tables);
    out8.copy_from_slice(word8.get(..components)?);
    out16.copy_from_slice(word16.get(..components)?);
    Some((alpha8, alpha16))
}

/// [`blend_marked`] — and [`blend_plates`] for plates — on a 16-bit pixel,
/// `format` its 8-bit format: today's composite of the top bytes, by today's
/// function, and the same composite at sixteen bits held to it.
///
/// `source` is the colour channels at sixteen bits, `alpha` the effective
/// alpha and `initial` a non-isolated group's backdrop alpha, each held to
/// the byte today's arithmetic composites by, so their top bytes are today's
/// operands. Under `Normal` each colour channel is `blend`'s line at sixteen
/// bits — the weighted channel `mul16(1 − αb, cs) + mul16(αb, mixed)`, a
/// channel outside the set in force mixing as its backdrop, then the opaque
/// branch `mul16(mixed, a) + mul16(cb, 1 − a)` where today's backdrop alpha
/// is 255 and the straight-alpha branch `(w·65 535 + u/2) / u` where it is
/// not — and the alpha `a + mul16(own, 1 − a)`, each held to today's byte.
/// Under any other mode `mixed` is the mode at sixteen bits ([`mixed16`]),
/// and a grouped source composites as its implicit group.
fn blend_wide(
    pixel: &mut [u8],
    source: &[u32],
    alpha: u32,
    format: PixelFormat,
    mode: BlendMode,
    initial: u32,
    marked: Marks,
) {
    if alpha == 0 {
        return;
    }
    let channels = color_channels(format);
    let components = format.components();
    let plates = matches!(format, PixelFormat::Plates { .. });
    let mut before = [0u8; MAX_COMPONENTS];
    tops(pixel, before.get_mut(..components).unwrap_or(&mut []));
    let mut today = before;
    let mut source8 = [0u8; MAX_COMPONENTS];
    for (slot, wide) in source8.iter_mut().zip(source).take(channels) {
        *slot = (*wide >> 8).min(255) as u8;
    }
    let (alpha8, initial8) = ((alpha >> 8).min(255), (initial >> 8).min(255));
    if plates {
        if let (Some(dst), Some(src)) = (today.get_mut(..components), source8.get(..channels)) {
            blend_plates(dst, src, alpha8, channels, mode, initial8, marked);
        }
    } else {
        let mut five = [0u8; 5];
        for (slot, byte) in five.iter_mut().zip(source8.iter()).take(channels) {
            *slot = *byte;
        }
        blend_marked(
            today.get_mut(..components),
            &five,
            alpha8,
            format,
            mode,
            initial8,
            marked,
        );
    }
    let has_alpha = format.has_alpha();
    let own = if has_alpha {
        sample(pixel, channels)
    } else {
        65_535
    };
    let backdrop = own + mul16(initial, 65_535 - own);
    // The branch is the one today's arithmetic takes on the top bytes.
    let own8 = if has_alpha {
        u32::from(before.get(channels).copied().unwrap_or(0))
    } else {
        255
    };
    let backdrop8 = own8 + mul255(initial8, 255 - own8);
    let inverse = 65_535 - alpha.min(65_535);
    let union = alpha + mul16(backdrop, inverse);
    let own_out = alpha + mul16(own, inverse);
    // 11.7.4.3's implicit group of a grouped source: each channel outside the
    // set its `(1 − αb)·Cs + αb·Cb` at sixteen bits, held to today's.
    let mut src = [0u32; MAX_COMPONENTS];
    for (slot, wide) in src.iter_mut().zip(source).take(channels) {
        *slot = (*wide).min(65_535);
    }
    let set = if marked.grouped(mode, channels) {
        for (channel, slot) in src.iter_mut().enumerate().take(channels) {
            if !marked.set.contains(channel) {
                let cb = sample(pixel, channel);
                let today = grouped_channel(
                    (*slot >> 8) as u8,
                    before.get(channel).copied().unwrap_or(0),
                    backdrop8,
                );
                let wide =
                    (mul16(65_535 - backdrop.min(65_535), *slot) + mul16(backdrop, cb)).min(65_535);
                *slot = hold(wide, today);
            }
        }
        Channels::ALL
    } else {
        marked.set
    };
    let mixed = mixed16(pixel, src.get(..channels).unwrap_or(&[]), format, mode, set);
    for i in 0..channels {
        let cb = sample(pixel, i);
        let cs = src.get(i).copied().unwrap_or(0);
        let mixed = mixed.get(i).copied().unwrap_or(cb);
        let blended = mul16(65_535 - backdrop.min(65_535), cs) + mul16(backdrop, mixed);
        let value = if backdrop8 == 255 {
            (mul16(blended, alpha) + mul16(cb, inverse)).min(65_535)
        } else {
            let weighted =
                u64::from(mul16(blended, alpha)) + u64::from(mul16(mul16(cb, backdrop), inverse));
            (weighted * 65_535 + u64::from(union) / 2)
                .checked_div(u64::from(union))
                .unwrap_or(0)
                .min(65_535) as u32
        };
        set_sample(pixel, i, hold(value, today.get(i).copied().unwrap_or(0)));
    }
    if has_alpha {
        set_sample(
            pixel,
            channels,
            hold(
                own_out.min(65_535),
                today.get(channels).copied().unwrap_or(0),
            ),
        );
    }
}

/// Each colour channel's blend function at sixteen bits, `B(cb, cs)` as
/// [`blend_marked`] and [`blend_plates`] take it at eight: a channel outside
/// `set` its backdrop; a separable mode's [`BlendMode::apply16`], an ink
/// channel entering and leaving it complemented and a plates spot taking the
/// mode only where it preserves white; a non-separable mode's
/// [`BlendMode::apply_nonseparable16`] over red, green and blue — a grey
/// replicated into three, a blue-first pixel handed over red first — and over
/// ink through light, 8.6.4.4's relation out at sixteen bits and maximum
/// undercolour removal back, each held to today's through the same round
/// trip, a plates spot taking `Normal`.
fn mixed16(
    pixel: &[u8],
    source: &[u32],
    format: PixelFormat,
    mode: BlendMode,
    set: Channels,
) -> [u32; MAX_COMPONENTS] {
    let channels = source.len();
    let cb = |i: usize| sample(pixel, i);
    let cs = |i: usize| source.get(i).copied().unwrap_or(0);
    let plates = matches!(format, PixelFormat::Plates { .. });
    let subtractive = plates || format == PixelFormat::CmykA8;
    let complemented =
        |mode: BlendMode, i: usize| 65_535 - mode.apply16(65_535 - cb(i), 65_535 - cs(i));
    let mut out = [0u32; MAX_COMPONENTS];
    if mode.is_nonseparable() && subtractive {
        let lit = mode.apply_nonseparable16(
            cmyk_to_rgb16([cb(0), cb(1), cb(2), cb(3)]),
            cmyk_to_rgb16([cs(0), cs(1), cs(2), cs(3)]),
        );
        let ink = rgb_to_cmyk16(lit);
        for (i, slot) in out.iter_mut().enumerate().take(channels) {
            *slot = if !set.contains(i) {
                cb(i)
            } else if i < 4 {
                ink.get(i).copied().unwrap_or(0)
            } else {
                complemented(BlendMode::Normal, i)
            };
        }
        return out;
    }
    if mode.is_nonseparable() {
        let order: [usize; 3] = if format.is_blue_first() {
            [2, 1, 0]
        } else {
            [0, 1, 2]
        };
        let pick = |read: &dyn Fn(usize) -> u32, at: usize| {
            if channels == 1 {
                read(0)
            } else {
                read(at)
            }
        };
        let rgb =
            mode.apply_nonseparable16(order.map(|at| pick(&cb, at)), order.map(|at| pick(&cs, at)));
        let stored = order.map(|at| rgb.get(at).copied().unwrap_or(0));
        for (i, slot) in out.iter_mut().enumerate().take(channels) {
            *slot = if set.contains(i) {
                stored.get(i).copied().unwrap_or(0)
            } else {
                cb(i)
            };
        }
        return out;
    }
    let spot_mode = if matches!(mode, BlendMode::Difference | BlendMode::Exclusion) {
        BlendMode::Normal
    } else {
        mode
    };
    for (i, slot) in out.iter_mut().enumerate().take(channels) {
        *slot = if !set.contains(i) {
            cb(i)
        } else if plates && i >= 4 {
            complemented(spot_mode, i)
        } else if subtractive {
            complemented(mode, i)
        } else {
            mode.apply16(cb(i), cs(i))
        };
    }
    out
}

/// One pixel of [`Canvas::fill_stripes_inked`] on a 16-bit canvas of red,
/// green and blue: each colour channel's sample the one [`blend_wide`] writes
/// there at the channel's own effective alpha — `levels`, in the order the
/// pixel stores its channels — and the alpha's sample the one it writes at
/// `mean`, the mean coverage's. Each composite starts from the pixel as it
/// was; where all three levels are the mean, they are one composite, taken
/// once.
#[allow(clippy::too_many_arguments)]
fn stripe_pixel_wide(
    pixel: &mut [u8],
    source: &[u32],
    levels: [u32; 3],
    mean: u32,
    format: PixelFormat,
    mode: BlendMode,
    backdrop: u32,
    marked: Marks,
) {
    if levels.iter().all(|&level| level == mean) {
        blend_wide(pixel, source, mean, format, mode, backdrop, marked);
        return;
    }
    // Red, green, blue and an alpha, two bytes each.
    let mut before = [0u8; 8];
    let width = pixel.len().min(before.len());
    if let (Some(to), Some(from)) = (before.get_mut(..width), pixel.get(..width)) {
        to.copy_from_slice(from);
    }
    let mut take = |level: u32, sample: usize| {
        let mut word = before;
        if let Some(word) = word.get_mut(..width) {
            blend_wide(word, source, level, format, mode, backdrop, marked);
        }
        let bytes = 2 * sample..2 * sample + 2;
        if let (Some(to), Some(from)) = (pixel.get_mut(bytes.clone()), word.get(bytes)) {
            to.copy_from_slice(from);
        }
    };
    for (sample, level) in levels.into_iter().enumerate() {
        take(level, sample);
    }
    if format.has_alpha() {
        take(mean, color_channels(format));
    }
}

impl Canvas {
    /// The 8-bit canvas this 16-bit one refines: each sample's top byte, in
    /// the 8-bit counterpart of its format, at the same origin — and a copy
    /// of an 8-bit canvas. Holds no parent.
    #[must_use]
    pub fn narrowed(&self) -> Canvas {
        let format = self.format.narrow();
        let mut out = Canvas::new(self.width, self.height, format, Color::TRANSPARENT)
            .at_origin(self.origin.0, self.origin.1);
        if self.format.is_wide() {
            for (slot, byte) in out.data.iter_mut().zip(self.data.iter().step_by(2)) {
                *slot = *byte;
            }
        } else {
            out.data.copy_from_slice(&self.data);
        }
        out.ink_tables.clone_from(&self.ink_tables);
        out
    }

    /// This canvas at sixteen bits: each byte widened, `257·b`, in the
    /// 16-bit counterpart of its format, at the same origin — a copy of a
    /// 16-bit canvas. Holds no parent.
    #[must_use]
    pub fn widened(&self) -> Canvas {
        let format = self.format.wide();
        let mut out = Canvas::new(self.width, self.height, format, Color::TRANSPARENT)
            .at_origin(self.origin.0, self.origin.1);
        if self.format.is_wide() {
            out.data.copy_from_slice(&self.data);
        } else {
            for (pair, byte) in out.data.chunks_exact_mut(2).zip(&self.data) {
                pair.copy_from_slice(&widen(*byte).to_be_bytes());
            }
        }
        out.ink_tables.clone_from(&self.ink_tables);
        out
    }

    /// The colour at `(x, y)` at sixteen bits: an 8-bit canvas's widened,
    /// and a 16-bit one's read as [`Canvas::pixel`] reads its top bytes, each
    /// channel held to that colour.
    #[must_use]
    pub fn pixel16(&self, x: u32, y: u32) -> Option<Color16> {
        if !self.format.is_wide() {
            return self.pixel(x, y).map(Color16::widen);
        }
        let (narrow, wide) = self.wide_pixel(x, y)?;
        let format = self.format.narrow();
        let components = format.components();
        pixel16_of(format, wide.get(..components)?, narrow.get(..components)?)
    }

    /// The samples of the 16-bit pixel `(x, y)` and their top bytes.
    fn wide_pixel(&self, x: u32, y: u32) -> Option<([u8; MAX_COMPONENTS], [u32; MAX_COMPONENTS])> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let pixel_bytes = self.format.pixel_bytes();
        let base = (y as usize) * self.stride + (x as usize) * pixel_bytes;
        let raw = self.data.get(base..base + pixel_bytes)?;
        let components = self.format.components();
        let mut narrow = [0u8; MAX_COMPONENTS];
        let mut wide = [0u32; MAX_COMPONENTS];
        tops(raw, narrow.get_mut(..components)?);
        for (i, slot) in wide.iter_mut().enumerate().take(components) {
            *slot = sample(raw, i);
        }
        Some((narrow, wide))
    }

    /// The stored alpha at a pixel at sixteen bits: 65 535 in a format that
    /// carries none, zero off the canvas, an 8-bit canvas's widened.
    pub(super) fn alpha16_at(&self, x: u32, y: u32) -> u32 {
        if !self.format.has_alpha() {
            return 65_535;
        }
        if x >= self.width || y >= self.height {
            return 0;
        }
        if !self.format.is_wide() {
            return u32::from(widen(self.alpha_at(x, y).min(255) as u8));
        }
        let pixel_bytes = self.format.pixel_bytes();
        let base = (y as usize) * self.stride + (x as usize) * pixel_bytes;
        self.data
            .get(base..base + pixel_bytes)
            .map_or(0, |pixel| sample(pixel, color_channels(self.format)))
    }

    /// [`Canvas::backdrop_alpha`] at sixteen bits: the parent's alpha at the
    /// same device pixel, zero without a backdrop and off the parent.
    pub(super) fn backdrop_alpha16(&self, x: u32, y: u32) -> u32 {
        if !self.backdrop {
            return 0;
        }
        self.beneath(x, y)
            .map_or(0, |(parent, px, py)| parent.alpha16_at(px, py))
    }

    /// The bytes of the 16-bit pixel `(x, y)`, for writing.
    fn wide_pixel_mut(&mut self, x: u32, y: u32) -> Option<&mut [u8]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let pixel_bytes = self.format.pixel_bytes();
        let base = (y as usize) * self.stride + (x as usize) * pixel_bytes;
        self.data.get_mut(base..base + pixel_bytes)
    }

    /// [`Canvas::clear`] on a 16-bit canvas: the 8-bit word widened.
    pub(super) fn clear_wide(&mut self, color: Color) {
        let format = self.format.narrow();
        let word: Vec<u8> = match format {
            PixelFormat::Plates { spots } => plate_word(color, spots, self.ink_tables.as_deref()),
            _ => encode_in(format, color, self.ink_tables.as_deref())
                .get(..format.components())
                .map(<[u8]>::to_vec)
                .unwrap_or_default(),
        };
        let wide: Vec<u8> = word
            .iter()
            .flat_map(|byte| widen(*byte).to_be_bytes())
            .collect();
        if wide.is_empty() {
            return;
        }
        for chunk in self.data.chunks_exact_mut(wide.len()) {
            chunk.copy_from_slice(&wide);
        }
    }

    /// [`Canvas::channel`] on a 16-bit canvas: the channel's samples, two
    /// bytes each, big-endian, row by row.
    pub(super) fn channel_wide(&self, index: usize) -> Option<Vec<u8>> {
        let pixel_bytes = self.format.pixel_bytes();
        let mut out =
            Vec::with_capacity((self.width as usize).saturating_mul(self.height as usize) * 2);
        for row in 0..self.height as usize {
            for col in 0..self.width as usize {
                let at = row * self.stride + col * pixel_bytes + 2 * index;
                out.push(self.data.get(at).copied().unwrap_or(0));
                out.push(self.data.get(at + 1).copied().unwrap_or(0));
            }
        }
        Some(out)
    }

    /// [`Canvas::fill_mask_inked`] on a 16-bit canvas: `color`, or where
    /// `light` holds it, that light at sixteen bits, each channel held to
    /// `color`'s byte (`docs/design/sixteen-bit.md`, "Resolved colour").
    pub(super) fn fill_mask_inked_wide(
        &mut self,
        mask: Cover<'_>,
        color: Color,
        light: Option<[u32; 3]>,
        ink: Option<[u8; 4]>,
        alpha: f64,
        mode: BlendMode,
    ) {
        let levels = operation_levels(alpha);
        if levels.1 == 0 {
            return;
        }
        let format = self.format.narrow();
        let tables = self.ink_tables.clone();
        if let PixelFormat::Plates { spots } = format {
            let ink = match ink {
                Some(ink) => PlateInk::process(spots, ink),
                None => {
                    let (c, m, y, k) = light_ink(color, tables.as_deref());
                    PlateInk::process(spots, [c, m, y, k])
                }
            };
            self.fill_plates_wide(mask, ink.tints(), color.a, levels, mode);
            return;
        }
        if mode.is_nonseparable() && format == PixelFormat::CmykA8 {
            self.approximated_blends = self.approximated_blends.saturating_add(1);
        }
        let source: Vec<u32> = match (ink, format, light) {
            (Some([c, m, y, k]), PixelFormat::CmykA8, _) => [c, m, y, k, color.a]
                .iter()
                .map(|byte| u32::from(widen(*byte)))
                .collect(),
            (_, _, Some(light)) => {
                let wide = Color16 {
                    r: hold(light[0], color.r) as u16,
                    g: hold(light[1], color.g) as u16,
                    b: hold(light[2], color.b) as u16,
                    a: widen(color.a),
                };
                encode16_in(format, wide, color, tables.as_deref()).to_vec()
            }
            _ => encode_in(format, color, tables.as_deref())
                .iter()
                .map(|byte| u32::from(widen(*byte)))
                .collect(),
        };
        self.fill_wide(mask, &source, color.a, levels, mode);
    }

    /// [`Canvas::fill_mask_inked`] through a coverage at sixteen bits
    /// ([`WideMask`]): on a 16-bit canvas each pixel's coverage enters at
    /// sixteen bits, its top byte the coverage an 8-bit fill composites by,
    /// and the colour is `light` at sixteen bits where the caller resolved
    /// it there, each channel held to `color`'s byte, or `color` widened; on
    /// an 8-bit canvas, the fill of the top bytes ([`WideMask::narrow`]) in
    /// `color`.
    pub fn fill_wide_mask_inked(
        &mut self,
        mask: &WideMask,
        color: Color,
        light: Option<[u32; 3]>,
        ink: Option<[u8; 4]>,
        alpha: f64,
        mode: BlendMode,
    ) {
        if self.format.is_wide() {
            self.fill_mask_inked_wide(Cover::Wide(mask), color, light, ink, alpha, mode);
        } else {
            self.fill_mask_inked(&mask.narrow(), color, ink, alpha, mode);
        }
    }

    /// [`Canvas::fill_mask_plates`] through a coverage at sixteen bits, as
    /// [`Canvas::fill_wide_mask_inked`] takes one.
    pub fn fill_wide_mask_plates(
        &mut self,
        mask: &WideMask,
        ink: &PlateInk,
        alpha: f64,
        mode: BlendMode,
    ) {
        if self.format.is_wide() {
            self.fill_mask_plates_wide(Cover::Wide(mask), ink, alpha, mode);
        } else {
            self.fill_mask_plates(&mask.narrow(), ink, alpha, mode);
        }
    }

    /// [`Canvas::composite`] through a mask at sixteen bits
    /// (`docs/design/sixteen-bit.md`, "Coverage"): on a 16-bit canvas each
    /// pixel's coverage enters at sixteen bits, so a clip's or a soft mask's
    /// edge composites a group or a cell at the precision it was made at; on
    /// an 8-bit canvas, the composite through its top bytes.
    pub fn composite_wide_mask(
        &mut self,
        src: &Canvas,
        at: (i32, i32),
        alpha: f64,
        mode: BlendMode,
        mask: Option<&WideMask>,
        stop: Option<&dyn Fn() -> bool>,
    ) {
        if self.format.is_wide() {
            self.composite_wide(src, None, at, alpha, mode, mask.map(Cover::Wide), stop);
        } else {
            let narrow = mask.map(WideMask::narrow);
            self.composite(src, at, alpha, mode, narrow.as_ref(), stop);
        }
    }

    /// [`Canvas::composite_tinted`] through a mask at sixteen bits, as
    /// [`Canvas::composite_wide_mask`] takes one.
    #[allow(clippy::too_many_arguments)]
    pub fn composite_tinted_wide_mask(
        &mut self,
        src: &Canvas,
        color: Color,
        at: (i32, i32),
        alpha: f64,
        mode: BlendMode,
        mask: Option<&WideMask>,
        stop: Option<&dyn Fn() -> bool>,
    ) {
        if self.format.is_wide() {
            self.composite_tinted_wide(src, color, at, alpha, mode, mask.map(Cover::Wide), stop);
        } else {
            let narrow = mask.map(WideMask::narrow);
            self.composite_tinted(src, color, at, alpha, mode, narrow.as_ref(), stop);
        }
    }

    /// [`Canvas::composite_inked`] through a mask at sixteen bits, as
    /// [`Canvas::composite_wide_mask`] takes one.
    #[allow(clippy::too_many_arguments)]
    pub fn composite_inked_wide_mask(
        &mut self,
        src: &Canvas,
        ink: &PlateInk,
        at: (i32, i32),
        alpha: f64,
        mode: BlendMode,
        mask: Option<&WideMask>,
        stop: Option<&dyn Fn() -> bool>,
    ) {
        if self.format.is_wide() {
            self.composite_inked_wide(src, ink, at, alpha, mode, mask.map(Cover::Wide), stop);
        } else {
            let narrow = mask.map(WideMask::narrow);
            self.composite_inked(src, ink, at, alpha, mode, narrow.as_ref(), stop);
        }
    }

    /// [`Canvas::to_mask`] at sixteen bits (`docs/design/sixteen-bit.md`,
    /// "Groups, soft masks and knockout"): on a 16-bit canvas a luminosity
    /// mask is `Lum` of each pixel's light at sixteen bits, and an alpha mask
    /// its 16-bit alpha, each held to the byte [`Canvas::to_mask`] reads
    /// there. A `transfer` maps it through `transfer16`, the same function's
    /// 65 536 entries, held to the byte `transfer` maps the mask's byte to, or
    /// without them is that byte widened; so the wide mask's top bytes are
    /// [`Canvas::to_mask`]'s with `transfer`. On an 8-bit canvas, that mask
    /// widened.
    #[must_use]
    pub fn to_wide_mask(
        &self,
        at: (i32, i32),
        kind: MaskKind,
        transfer: Option<&[u8; 256]>,
        transfer16: Option<&[u16]>,
    ) -> WideMask {
        let bytes = self.to_mask(at, kind, transfer);
        let mut wide = WideMask::widen(&bytes);
        if !self.format.is_wide() || (transfer.is_some() && transfer16.is_none()) {
            return wide;
        }
        let raw = match transfer {
            Some(_) => self.to_mask(at, kind, None),
            None => bytes,
        };
        let format = self.format.narrow();
        let pixel_bytes = self.format.pixel_bytes();
        let width = self.width as usize;
        if width == 0 {
            return wide;
        }
        for (row, (out, read)) in wide
            .data
            .chunks_exact_mut(width)
            .zip(raw.data.chunks_exact(width))
            .enumerate()
        {
            let start = row * self.stride;
            let Some(pixels) = self.data.get(start..start + width * pixel_bytes) else {
                continue;
            };
            for ((slot, byte), pixel) in out
                .iter_mut()
                .zip(read)
                .zip(pixels.chunks_exact(pixel_bytes))
            {
                let value = mask_value16(kind, format, pixel, *byte);
                *slot = match (transfer, transfer16) {
                    (Some(table), Some(table16)) => {
                        let mapped = table.get(usize::from(*byte)).copied().unwrap_or(*byte);
                        let entry = table16
                            .get(value as usize)
                            .map_or(u32::from(widen(mapped)), |entry| u32::from(*entry));
                        hold(entry, mapped) as u16
                    }
                    _ => value as u16,
                };
            }
        }
        wide
    }

    /// [`Canvas::fill_mask_plates`] on a 16-bit canvas.
    pub(super) fn fill_mask_plates_wide(
        &mut self,
        mask: Cover<'_>,
        ink: &PlateInk,
        alpha: f64,
        mode: BlendMode,
    ) {
        if !matches!(self.format.narrow(), PixelFormat::Plates { .. }) {
            let [c, m, y, k] = ink.process_tints();
            let (r, g, b) = super::cmyk_to_rgb(c, m, y, k);
            let color = Color::rgb(r, g, b);
            self.fill_mask_inked_wide(mask, color, None, Some([c, m, y, k]), alpha, mode);
            return;
        }
        let levels = operation_levels(alpha);
        if levels.1 == 0 {
            return;
        }
        self.fill_plates_wide(mask, ink.tints(), 255, levels, mode);
    }

    /// The composite of a fill through `mask` at sixteen bits, `source` the
    /// colour channels widened and more: at each pixel the coverage, the
    /// colour's alpha and the operation's multiplied as
    /// [`Canvas::fill_mask_inked`]'s general composite multiplies them,
    /// `mul255(mul255(coverage, color_alpha), alpha)`, and at sixteen bits
    /// held to it.
    fn fill_wide(
        &mut self,
        mask: Cover<'_>,
        source: &[u32],
        color_alpha: u8,
        (level8, level16): (u32, u32),
        mode: BlendMode,
    ) {
        let format = self.format.narrow();
        let (x0, y0, x1, y1) = mask.overlap_at(self.origin, self.width, self.height);
        let (ox, oy) = self.origin;
        let marked = self.marks();
        let color_alpha16 = u32::from(widen(color_alpha));
        for row in y0..y1 {
            for col in x0..x1 {
                let (coverage, coverage16) =
                    mask.at(ox.saturating_add(col as i32), oy.saturating_add(row as i32));
                if coverage16 == 0 {
                    continue;
                }
                let effective8 =
                    mul255(mul255(u32::from(coverage), u32::from(color_alpha)), level8);
                let effective16 = hold(
                    mul16(mul16(coverage16, color_alpha16), level16),
                    effective8.min(255) as u8,
                );
                if effective16 == 0 {
                    continue;
                }
                let backdrop = self.backdrop_alpha16(col, row);
                if let Some(pixel) = self.wide_pixel_mut(col, row) {
                    blend_wide(pixel, source, effective16, format, mode, backdrop, marked);
                }
            }
        }
    }

    /// [`Canvas::fill_plates`](super::Canvas) at sixteen bits: the ink's
    /// tints widened, a channel it names none for taking no ink.
    fn fill_plates_wide(
        &mut self,
        mask: Cover<'_>,
        tints: &[u8],
        color_alpha: u8,
        levels: (u32, u32),
        mode: BlendMode,
    ) {
        if mode.is_nonseparable() {
            self.approximated_blends = self.approximated_blends.saturating_add(1);
        }
        let channels = color_channels(self.format.narrow());
        let source: Vec<u32> = (0..channels)
            .map(|channel| u32::from(widen(tints.get(channel).copied().unwrap_or(0))))
            .collect();
        self.fill_wide(mask, &source, color_alpha, levels, mode);
    }

    /// [`Canvas::fill_stripes_inked`] on a 16-bit canvas of red, green and
    /// blue, `stored` the coverage each of its first three channels takes:
    /// each colour channel's sample the 16-bit composite at its own coverage,
    /// widened as an 8-bit mask's is, and the alpha's at the mean coverage's,
    /// each at the effective alpha [`Canvas::fill_mask_inked`]'s 16-bit
    /// composite gives that coverage — coverage, the colour's alpha and the
    /// operation's multiplied at sixteen bits and held to their 8-bit product.
    /// [`blend_wide`] holds each sample to the 8-bit composite at the same
    /// coverage over the top bytes, so the top bytes are the 8-bit stripe
    /// composite's.
    pub(super) fn fill_stripes_wide(
        &mut self,
        mask: &StripeMask,
        color: Color,
        alpha: f64,
        mode: BlendMode,
        stored: [usize; 3],
    ) {
        let (level8, level16) = operation_levels(alpha);
        if level16 == 0 {
            return;
        }
        let format = self.format.narrow();
        let word = encode_in(format, color, self.ink_tables.as_deref());
        let source: Vec<u32> = word.iter().map(|byte| u32::from(widen(*byte))).collect();
        let color_alpha16 = u32::from(widen(color.a));
        // A coverage's effective alpha at sixteen bits, as `fill_wide`
        // multiplies an 8-bit mask's.
        let level = |coverage: u8| {
            let effective8 = mul255(mul255(u32::from(coverage), u32::from(color.a)), level8);
            hold(
                mul16(mul16(u32::from(widen(coverage)), color_alpha16), level16),
                effective8.min(255) as u8,
            )
        };
        let marked = self.marks();
        let (x0, y0, x1, y1) = mask.overlap_at(self.origin, self.width, self.height);
        let (ox, oy) = self.origin;
        for row in y0..y1 {
            for col in x0..x1 {
                let coverage =
                    mask.at(ox.saturating_add(col as i32), oy.saturating_add(row as i32));
                if coverage == [0; 3] {
                    continue;
                }
                let levels = stored.map(|i| level(coverage.get(i).copied().unwrap_or(0)));
                let mean = level(mean_coverage(coverage));
                let backdrop = self.backdrop_alpha16(col, row);
                if let Some(pixel) = self.wide_pixel_mut(col, row) {
                    stripe_pixel_wide(pixel, &source, levels, mean, format, mode, backdrop, marked);
                }
            }
        }
    }

    /// [`Canvas::blend_pixel_inked`] on a 16-bit canvas: the level as today
    /// makes it and `q16` of the alpha held to it.
    pub(super) fn blend_pixel_inked_wide(
        &mut self,
        x: u32,
        y: u32,
        color: Color,
        ink: Option<[u8; 4]>,
        alpha: f64,
        mode: BlendMode,
    ) {
        let levels = pixel_levels(alpha);
        self.blend_pixel_levels_wide(x, y, color, ink, levels, mode);
    }

    /// [`Canvas::blend_pixel_level`] at sixteen bits, the level at both
    /// depths: the effective alpha `mul255(level, color.a)`, and at sixteen
    /// bits held to it.
    pub(super) fn blend_pixel_levels_wide(
        &mut self,
        x: u32,
        y: u32,
        color: Color,
        ink: Option<[u8; 4]>,
        levels: (u32, u32),
        mode: BlendMode,
    ) {
        self.blend_pixel_light16(x, y, color, None, ink, levels, mode);
    }

    /// As [`Canvas::blend_pixel_with`], with the colour's light at sixteen
    /// bits beside it, as [`crate::MeshBuffer::at16`] hands a mesh's pixel
    /// over (`docs/design/sixteen-bit.md`, "Meshes and shadings"): a 16-bit
    /// canvas composites the light, each channel held to `color`'s byte, at
    /// `alpha`'s level at both depths; an 8-bit canvas composites `color` as
    /// [`Canvas::blend_pixel_with`] does.
    pub fn blend_pixel_light_with(
        &mut self,
        x: u32,
        y: u32,
        (color, light): (Color, [u32; 3]),
        alpha: f64,
        mode: BlendMode,
    ) {
        if !alpha.is_finite() {
            return;
        }
        if !self.format.is_wide() {
            self.blend_pixel_with(x, y, color, alpha, mode);
            return;
        }
        let levels = pixel_levels(alpha);
        self.blend_pixel_light16(x, y, color, Some(light), None, levels, mode);
    }

    /// A sampled pixel at both depths (`docs/design/sixteen-bit.md`, "Images
    /// and image runs"): `color`'s light, and where `light` holds it, that
    /// light at sixteen bits, each channel's top byte `color`'s; the level at
    /// both depths. On a 16-bit canvas the light becomes the canvas's
    /// storage at sixteen bits, held to today's, and composites as
    /// [`Canvas::blend_pixel_level`] composites at eight; an 8-bit canvas
    /// composites `color` at the level's byte.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn blend_pixel_light16(
        &mut self,
        x: u32,
        y: u32,
        color: Color,
        light: Option<[u32; 3]>,
        ink: Option<[u8; 4]>,
        (level8, level16): (u32, u32),
        mode: BlendMode,
    ) {
        if !self.format.is_wide() {
            self.blend_pixel_level(x, y, color, ink, level8, mode);
            return;
        }
        if x >= self.width || y >= self.height {
            return;
        }
        let format = self.format.narrow();
        if let PixelFormat::Plates { spots } = format {
            let [c, m, yellow, k] = match ink {
                Some(ink) => ink,
                None => {
                    let (c, m, yellow, k) = light_ink(color, self.ink_tables.as_deref());
                    [c, m, yellow, k]
                }
            };
            let mut tints = [0u8; 4 + MAX_SPOT_PLATES];
            if let Some(process) = tints.get_mut(..4) {
                process.copy_from_slice(&[c, m, yellow, k]);
            }
            let channels = 4 + spots.count();
            self.blend_tints_levels_wide(
                x,
                y,
                tints.get(..channels).unwrap_or(&[]),
                color.a,
                (level8, level16),
                mode,
            );
            return;
        }
        let effective8 = mul255(level8, u32::from(color.a));
        let effective16 = hold(
            mul16(level16, u32::from(widen(color.a))),
            effective8.min(255) as u8,
        );
        if effective16 == 0 {
            return;
        }
        if mode.is_nonseparable() && format == PixelFormat::CmykA8 {
            self.approximated_blends = self.approximated_blends.saturating_add(1);
        }
        let tables = self.ink_tables.clone();
        let source: Vec<u32> = match (ink, format, light) {
            (Some([c, m, yellow, k]), PixelFormat::CmykA8, _) => [c, m, yellow, k, color.a]
                .iter()
                .map(|byte| u32::from(widen(*byte)))
                .collect(),
            (_, _, Some(light)) => {
                let wide = Color16 {
                    r: hold(light[0], color.r) as u16,
                    g: hold(light[1], color.g) as u16,
                    b: hold(light[2], color.b) as u16,
                    a: widen(color.a),
                };
                encode16_in(format, wide, color, tables.as_deref()).to_vec()
            }
            _ => encode_in(format, color, tables.as_deref())
                .iter()
                .map(|byte| u32::from(widen(*byte)))
                .collect(),
        };
        let backdrop = self.backdrop_alpha16(x, y);
        let marked = self.marks();
        if let Some(pixel) = self.wide_pixel_mut(x, y) {
            blend_wide(pixel, &source, effective16, format, mode, backdrop, marked);
        }
    }

    /// [`Canvas::blend_tints_level`] at sixteen bits: on plates each channel
    /// its tint widened at the effective alpha `mul255(level, alpha)` and at
    /// sixteen bits held to it; on any other format the first four tints
    /// painted as the DeviceCMYK colour they are.
    pub(super) fn blend_tints_levels_wide(
        &mut self,
        x: u32,
        y: u32,
        tints: &[u8],
        alpha: u8,
        (level8, level16): (u32, u32),
        mode: BlendMode,
    ) {
        let format = self.format.narrow();
        if !matches!(format, PixelFormat::Plates { .. }) {
            let at = |i: usize| tints.get(i).copied().unwrap_or(0);
            let [c, m, yellow, k] = [at(0), at(1), at(2), at(3)];
            let (r, g, b) = super::cmyk_to_rgb(c, m, yellow, k);
            let color = Color { r, g, b, a: alpha };
            self.blend_pixel_levels_wide(
                x,
                y,
                color,
                Some([c, m, yellow, k]),
                (level8, level16),
                mode,
            );
            return;
        }
        if x >= self.width || y >= self.height {
            return;
        }
        let effective8 = mul255(level8, u32::from(alpha));
        let effective16 = hold(
            mul16(level16, u32::from(widen(alpha))),
            effective8.min(255) as u8,
        );
        if effective16 == 0 {
            return;
        }
        if mode.is_nonseparable() {
            self.approximated_blends = self.approximated_blends.saturating_add(1);
        }
        let channels = color_channels(format);
        let source: Vec<u32> = (0..channels)
            .map(|channel| u32::from(widen(tints.get(channel).copied().unwrap_or(0))))
            .collect();
        let backdrop = self.backdrop_alpha16(x, y);
        let marked = self.marks();
        if let Some(pixel) = self.wide_pixel_mut(x, y) {
            blend_wide(pixel, &source, effective16, format, mode, backdrop, marked);
        }
    }

    /// [`Canvas::composite`]'s walk on a 16-bit canvas, `src` of either
    /// depth: each pixel read across at both depths ([`read_across`]), or
    /// `tint` — its bytes and its samples — beside `src`'s alpha; the
    /// effective alpha `mul255(mul255(own, alpha), coverage)`, and at sixteen
    /// bits, the mask's coverage at sixteen bits where it has it, held to
    /// it.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn composite_wide(
        &mut self,
        src: &Canvas,
        tint: Option<(&[u8], &[u32])>,
        at: (i32, i32),
        alpha: f64,
        mode: BlendMode,
        mask: Option<Cover<'_>>,
        stop: Option<&dyn Fn() -> bool>,
    ) {
        let (level8, level16) = operation_levels(alpha);
        if level16 == 0 {
            return;
        }
        let format = self.format.narrow();
        let (ox, oy) = self.origin;
        let at_local = (
            i64::from(at.0) - i64::from(ox),
            i64::from(at.1) - i64::from(oy),
        );
        let (x0, y0, x1, y1) = place(at_local, src.width, src.height, self.width, self.height);
        let plates = matches!(format, PixelFormat::Plates { .. });
        if mode.is_nonseparable() && (plates || format == PixelFormat::CmykA8) {
            self.approximated_blends = self.approximated_blends.saturating_add(1);
        }
        let components = format.components();
        let channels = color_channels(format);
        let tables = self.ink_tables.clone();
        let marked = self.marks();
        let mut word8 = vec![0u8; components];
        let mut word16 = vec![0u32; components];
        for row in y0..y1 {
            if row.wrapping_sub(y0) % STOP_EVERY == 0 && stop.is_some_and(|stop| stop()) {
                return;
            }
            for col in x0..x1 {
                let (sx, sy) = (
                    (i64::from(col) - at_local.0) as u32,
                    (i64::from(row) - at_local.1) as u32,
                );
                let own = match tint {
                    Some((bytes, samples)) => {
                        if sx >= src.width || sy >= src.height {
                            continue;
                        }
                        for (slot, from) in word16.iter_mut().zip(samples) {
                            *slot = *from;
                        }
                        for (slot, from) in word8.iter_mut().zip(bytes) {
                            *slot = *from;
                        }
                        (src.alpha_at(sx, sy), src.alpha16_at(sx, sy))
                    }
                    None => match read_across(
                        src,
                        sx,
                        sy,
                        format,
                        tables.as_deref(),
                        &mut word8,
                        &mut word16,
                    ) {
                        Some(own) => own,
                        None => continue,
                    },
                };
                let (coverage8, coverage16) = mask.map_or((255, 65_535), |mask| {
                    mask.at(ox.saturating_add(col as i32), oy.saturating_add(row as i32))
                });
                if coverage16 == 0 {
                    continue;
                }
                let effective8 = mul255(mul255(own.0, level8), u32::from(coverage8));
                let effective16 = hold(
                    mul16(mul16(own.1, level16), coverage16),
                    effective8.min(255) as u8,
                );
                if effective16 == 0 {
                    continue;
                }
                let backdrop = self.backdrop_alpha16(col, row);
                if let Some(pixel) = self.wide_pixel_mut(col, row) {
                    blend_wide(
                        pixel,
                        word16.get(..channels).unwrap_or(&[]),
                        effective16,
                        format,
                        mode,
                        backdrop,
                        marked,
                    );
                }
            }
        }
    }

    /// [`Canvas::composite_tinted`] on a 16-bit canvas: the colour in this
    /// canvas's storage as today reads a swatch of `src`'s format across,
    /// widened.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn composite_tinted_wide(
        &mut self,
        src: &Canvas,
        color: Color,
        at: (i32, i32),
        alpha: f64,
        mode: BlendMode,
        mask: Option<Cover<'_>>,
        stop: Option<&dyn Fn() -> bool>,
    ) {
        if !src.format.has_alpha() {
            self.composite_wide(src, None, at, alpha, mode, mask, stop);
            return;
        }
        let format = self.format.narrow();
        let tint: Vec<u8> = if let PixelFormat::Plates { spots } = format {
            plate_word(color, spots, self.ink_tables.as_deref())
        } else {
            let mut swatch = Canvas::new(1, 1, src.format.narrow(), color);
            if format == PixelFormat::CmykA8 && self.ink_tables.is_some() {
                swatch.ink_tables.clone_from(&self.ink_tables);
                swatch.clear(color);
            }
            let mut word8 = vec![0u8; format.components()];
            let mut word16 = vec![0u32; format.components()];
            if read_across(
                &swatch,
                0,
                0,
                format,
                self.ink_tables.as_deref(),
                &mut word8,
                &mut word16,
            )
            .is_none()
            {
                return;
            }
            word8
        };
        let samples: Vec<u32> = tint.iter().map(|byte| u32::from(widen(*byte))).collect();
        self.composite_wide(src, Some((&tint, &samples)), at, alpha, mode, mask, stop);
    }

    /// [`Canvas::composite_inked`] on a 16-bit canvas.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn composite_inked_wide(
        &mut self,
        src: &Canvas,
        ink: &PlateInk,
        at: (i32, i32),
        alpha: f64,
        mode: BlendMode,
        mask: Option<Cover<'_>>,
        stop: Option<&dyn Fn() -> bool>,
    ) {
        let format = self.format.narrow();
        if !matches!(format, PixelFormat::Plates { .. }) || !src.format.has_alpha() {
            let [c, m, y, k] = ink.process_tints();
            let (r, g, b) = super::cmyk_to_rgb(c, m, y, k);
            self.composite_tinted_wide(src, Color::rgb(r, g, b), at, alpha, mode, mask, stop);
            return;
        }
        let channels = color_channels(format);
        let tints: Vec<u8> = (0..channels)
            .map(|channel| ink.tints().get(channel).copied().unwrap_or(0))
            .collect();
        let samples: Vec<u32> = tints.iter().map(|byte| u32::from(widen(*byte))).collect();
        self.composite_wide(src, Some((&tints, &samples)), at, alpha, mode, mask, stop);
    }

    /// [`Canvas::extract`] where this canvas or `format` is 16-bit: each
    /// pixel read across at both depths ([`read_across`]), the copy's
    /// samples where `format` is 16-bit and its bytes where it is not.
    pub(super) fn extract_wide(
        &self,
        at: (i32, i32),
        width: u32,
        height: u32,
        format: PixelFormat,
    ) -> Canvas {
        let mut out = Canvas::new(width, height, format, Color::TRANSPARENT).at_origin(at.0, at.1);
        let narrow = format.narrow();
        let components = narrow.components();
        let pixel_bytes = format.pixel_bytes();
        let mut word8 = vec![0u8; components];
        let mut word16 = vec![0u32; components];
        for row in 0..height {
            for col in 0..width {
                let (Some(x), Some(y)) = (
                    u32::try_from(i64::from(at.0) + i64::from(col) - i64::from(self.origin.0)).ok(),
                    u32::try_from(i64::from(at.1) + i64::from(row) - i64::from(self.origin.1)).ok(),
                ) else {
                    continue;
                };
                if read_across(self, x, y, narrow, None, &mut word8, &mut word16).is_none() {
                    continue;
                }
                let base = (row as usize) * out.stride + (col as usize) * pixel_bytes;
                let Some(slot) = out.data.get_mut(base..base + pixel_bytes) else {
                    continue;
                };
                if format.is_wide() {
                    for (i, value) in word16.iter().enumerate() {
                        set_sample(slot, i, *value);
                    }
                } else {
                    slot.copy_from_slice(&word8);
                }
            }
        }
        out
    }

    /// [`Canvas::composite_plates_into`] into a 16-bit `format`: 8.6.4.4's light
    /// of the process tints at sixteen bits, or the tints themselves, with each
    /// spot's light or ink at the tint it has there taken into them, each step held
    /// to the byte that the same step gives of the top bytes. A canvas of 8-bit
    /// plates is read widened.
    pub(super) fn composite_plates_wide(
        &self,
        format: PixelFormat,
        spots: &[SpotColour],
    ) -> Canvas {
        let mut out = Canvas::new(self.width, self.height, format, Color::TRANSPARENT)
            .at_origin(self.origin.0, self.origin.1);
        let PixelFormat::Plates { spots: carried } = self.format.narrow() else {
            return out;
        };
        let narrow = format.narrow();
        let count = carried.count();
        let (from, to) = (self.format.pixel_bytes(), format.pixel_bytes());
        let is_wide = self.format.is_wide();
        let top = |value: u32| (value >> 8) as u8;
        for row in 0..self.height as usize {
            for col in 0..self.width as usize {
                let base = row * self.stride + col * from;
                let Some(pixel) = self.data.get(base..base + from) else {
                    continue;
                };
                let at = |i: usize| match is_wide {
                    true => sample(pixel, i),
                    false => u32::from(widen(pixel.get(i).copied().unwrap_or(0))),
                };
                let process = [at(0), at(1), at(2), at(3)];
                let alpha = at(4 + count);
                let alone = spots.iter().take(count).enumerate();
                let alone = alone.map(|(i, spot)| (spot, at(4 + i)));
                let word = if narrow == PixelFormat::CmykA8 {
                    let mut ink = process;
                    for (spot, tint) in alone {
                        for (slot, s) in ink.iter_mut().zip(spot.ink16(tint)) {
                            let paper = |value: u32| 255 - u32::from(top(value));
                            let today = 255 - mul255(paper(*slot), paper(s)).min(255);
                            let left = mul16(65_535 - *slot, 65_535 - s).min(65_535);
                            *slot = hold(65_535 - left, today as u8);
                        }
                    }
                    [ink[0], ink[1], ink[2], ink[3], alpha]
                } else {
                    let mut light = cmyk_to_rgb16(process);
                    for (spot, tint) in alone {
                        for (slot, s) in light.iter_mut().zip(spot.light16(tint)) {
                            let today = mul255(u32::from(top(*slot)), u32::from(top(s)));
                            *slot = hold(mul16(*slot, s), today.min(255) as u8);
                        }
                    }
                    let color = Color16 {
                        r: light[0] as u16,
                        g: light[1] as u16,
                        b: light[2] as u16,
                        a: alpha as u16,
                    };
                    encode16_in(narrow, color, color.top(), None)
                };
                let target = row * out.stride + col * to;
                if let Some(slot) = out.data.get_mut(target..target + to) {
                    for (i, value) in word.iter().enumerate().take(narrow.components()) {
                        set_sample(slot, i, *value);
                    }
                }
            }
        }
        out
    }

    /// [`Canvas::adopt_backdrop`] on a 16-bit canvas: `C0` read across from
    /// the parent at both depths with no tables, as today's `backdrop_word`
    /// reads it, its colour channels written at sixteen bits.
    pub(super) fn adopt_backdrop_wide(&mut self, parent: Canvas) {
        let format = self.format.narrow();
        let components = format.components();
        let channels = color_channels(format);
        let mut word8 = vec![0u8; components];
        let mut word16 = vec![0u32; components];
        for row in 0..self.height {
            for col in 0..self.width {
                let Some((px, py)) = under(self.origin, &parent, col, row) else {
                    continue;
                };
                if read_across(&parent, px, py, format, None, &mut word8, &mut word16).is_none() {
                    continue;
                }
                if let Some(pixel) = self.wide_pixel_mut(col, row) {
                    for (i, value) in word16.iter().enumerate().take(channels) {
                        set_sample(pixel, i, *value);
                    }
                }
            }
        }
        self.parent = Some(Box::new(parent));
        self.backdrop = true;
    }

    /// [`Canvas::remove_backdrop`] on a 16-bit canvas: 11.4.7.2's
    /// `C = Cn + (Cn − C0)·(a0/agn − a0)` with today's factor and channel by
    /// today's functions on the top bytes, and the same at sixteen bits —
    /// the factor in 65 535ths — held to them.
    pub(super) fn remove_backdrop_wide(&mut self, parent: &Canvas) {
        let format = self.format.narrow();
        let components = format.components();
        let channels = color_channels(format);
        let mut word8 = vec![0u8; components];
        let mut word16 = vec![0u32; components];
        for row in 0..self.height {
            for col in 0..self.width {
                let Some((px, py)) = under(self.origin, parent, col, row) else {
                    continue;
                };
                let (own8, own16) = (self.alpha_at(col, row), self.alpha16_at(col, row));
                let (initial8, initial16) = (parent.alpha_at(px, py), parent.alpha16_at(px, py));
                if own16 == 0 || initial16 == 0 {
                    continue;
                }
                if read_across(parent, px, py, format, None, &mut word8, &mut word16).is_none() {
                    continue;
                }
                let factor8 = (own8 != 0 && initial8 != 0).then(|| removal_factor(initial8, own8));
                let factor16 =
                    (i64::from(initial16) * 65_535 / i64::from(own16)) - i64::from(initial16);
                let Some(pixel) = self.wide_pixel_mut(col, row) else {
                    continue;
                };
                for i in 0..channels {
                    let cn16 = i64::from(sample(pixel, i));
                    let cn8 = pixel.get(2 * i).copied().unwrap_or(0);
                    let today = match factor8 {
                        Some(factor) => removed(
                            i64::from(cn8),
                            i64::from(word8.get(i).copied().unwrap_or(0)),
                            factor,
                        ),
                        None => cn8,
                    };
                    let c0 = i64::from(word16.get(i).copied().unwrap_or(0));
                    let value = (cn16 + (cn16 - c0) * factor16 / 65_535).clamp(0, 65_535) as u32;
                    set_sample(pixel, i, hold(value, today));
                }
            }
        }
    }

    /// [`Canvas::recolor`] on a 16-bit canvas: the colour's word widened on
    /// every colour channel, each alpha kept.
    pub(super) fn recolor_wide(&mut self, color: Color) {
        let format = self.format.narrow();
        let channels = color_channels(format);
        let word: Vec<u8> = match format {
            PixelFormat::Plates { spots } => plate_word(color, spots, self.ink_tables.as_deref()),
            _ => encode_in(format, color, self.ink_tables.as_deref()).to_vec(),
        };
        let pixel_bytes = self.format.pixel_bytes();
        for pixel in self.data.chunks_exact_mut(pixel_bytes) {
            for (i, byte) in word.iter().enumerate().take(channels) {
                set_sample(pixel, i, u32::from(widen(*byte)));
            }
        }
    }

    /// [`Canvas::to_mask`] on a 16-bit canvas: today's mask of the top bytes.
    pub(super) fn to_mask_wide(
        &self,
        at: (i32, i32),
        kind: MaskKind,
        transfer: Option<&[u8; 256]>,
    ) -> Mask {
        let mut mask = Mask::empty(at.0, at.1, self.width, self.height);
        let format = self.format.narrow();
        let components = format.components();
        let pixel_bytes = self.format.pixel_bytes();
        let width = self.width as usize;
        if width == 0 {
            return mask;
        }
        let read = mask_value(kind, format);
        let mut narrow = [0u8; MAX_COMPONENTS];
        let Some(narrow) = narrow.get_mut(..components) else {
            return mask;
        };
        for (row, out) in mask.data.chunks_exact_mut(width).enumerate() {
            let start = row * self.stride;
            let Some(pixels) = self.data.get(start..start + width * pixel_bytes) else {
                continue;
            };
            for (slot, pixel) in out.iter_mut().zip(pixels.chunks_exact(pixel_bytes)) {
                tops(pixel, narrow);
                let value = read(narrow);
                *slot = transfer.map_or(value, |lut| {
                    lut.get(usize::from(value)).copied().unwrap_or(value)
                });
            }
        }
        mask
    }

    /// [`Canvas::pixel`] on a 16-bit canvas: today's read of the top bytes.
    pub(super) fn pixel_wide(&self, x: u32, y: u32) -> Option<Color> {
        let (narrow, _) = self.wide_pixel(x, y)?;
        let format = self.format.narrow();
        pixel_of(format, narrow.get(..format.components())?)
    }
}

#[cfg(test)]
mod tests;
