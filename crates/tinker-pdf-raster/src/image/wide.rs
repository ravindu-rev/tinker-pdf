//! The sampled paints at sixteen bits (`docs/design/sixteen-bit.md`, "Images
//! and image runs"): an image's samples at two bytes a channel, and each
//! filter's taps over them with today's integer weights, divided as today
//! divides, each channel held to the byte today's filter gives over the same
//! taps' bytes. A sample without a 16-bit form is its byte widened, so an
//! 8-bit image refines wherever a pixel weighs more than one sample.
//!
//! The sums are `u128`: a 16-bit sample is 257 times a byte's reach, and the
//! area filter's 8-bit sums are argued under `2^63` only at its widest
//! (`area_taps`), which 257 times does not fit.

use super::{
    area_centre, area_line, half_footprint, pair, ImageDraw, ImageSource, Pair, Tap, TwoColour,
};
use crate::fill::{fill_wide_with, FillScratch, Mask, WideMask};
use crate::geom::FillRule;

/// An image's samples at sixteen bits ([`ImageSource::wide`]).
#[derive(Clone, Copy, Debug)]
pub struct WideSamples<'a> {
    /// Three samples a pixel, red, green and blue, row-major from the top
    /// row: as [`ImageSource::rgb`], at two bytes a channel.
    pub rgb: &'a [u16],
    /// One sample of coverage a pixel; empty means every sample is opaque.
    pub alpha: &'a [u16],
}

/// A pixel of a draw at sixteen bits, beside the bytes [`super::walk`] hands
/// over: its light, the share of it the image's square covers, and its
/// sample's own alpha, each a sample whose top byte is today's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct WidePixel {
    /// Red, green and blue.
    pub(super) light: [u32; 3],
    /// The image's edge coverage.
    pub(super) covered: u32,
    /// The sample's own alpha.
    pub(super) own: u32,
}

/// A byte at sixteen bits, `257·b`.
fn widen(byte: u8) -> u32 {
    257 * u32::from(byte)
}

/// `value` held into the interval of `byte`.
fn hold(value: u64, byte: u8) -> u32 {
    let low = 256 * u64::from(byte);
    value.clamp(low, low + 255) as u32
}

/// A sample's four channels held to the bytes of today's.
fn held(wide: [u64; 4], today: (u8, u8, u8, u8)) -> [u32; 4] {
    [
        hold(wide[0], today.0),
        hold(wide[1], today.1),
        hold(wide[2], today.2),
        hold(wide[3], today.3),
    ]
}

impl ImageSource<'_> {
    /// The sample at `(x, y)` at sixteen bits: [`ImageSource::wide`]'s, each
    /// channel held to the byte [`ImageSource::texel`] reads there, or that
    /// byte widened where the image has no 16-bit form or holds its samples
    /// as two colours.
    pub(super) fn texel16(&self, x: u32, y: u32) -> Option<[u32; 4]> {
        let today = self.texel(x, y)?;
        let widened = [
            widen(today.0),
            widen(today.1),
            widen(today.2),
            widen(today.3),
        ];
        let Some(wide) = self.wide.filter(|_| self.two_colour.is_none()) else {
            return Some(widened);
        };
        let index = self.index(x, y)?;
        let Some(rgb) = index
            .checked_mul(3)
            .and_then(|start| wide.rgb.get(start..start.checked_add(3)?))
        else {
            return Some(widened);
        };
        let alpha = if wide.alpha.is_empty() {
            u64::from(widened[3])
        } else {
            wide.alpha
                .get(index)
                .map_or(u64::from(widened[3]), |a| u64::from(*a))
        };
        Some(held(
            [
                u64::from(rgb[0]),
                u64::from(rgb[1]),
                u64::from(rgb[2]),
                alpha,
            ],
            today,
        ))
    }
}

/// [`super::nearest`] at sixteen bits: the same sample.
pub(super) fn nearest16(image: &ImageSource<'_>, u: f64, v: f64) -> Option<[u32; 4]> {
    let sx = ((u * f64::from(image.width)) as u32).min(image.width - 1);
    let sy = (((1.0 - v) * f64::from(image.height)) as u32).min(image.height - 1);
    image.texel16(sx, sy)
}

/// [`super::bilinear`] at sixteen bits, `today` the 8-bit filter's answer.
pub(super) fn bilinear16(
    image: &ImageSource<'_>,
    u: f64,
    v: f64,
    today: (u8, u8, u8, u8),
) -> Option<[u32; 4]> {
    bilinear_taps16(
        image,
        pair(u * f64::from(image.width) - 0.5, image.width),
        pair((1.0 - v) * f64::from(image.height) - 0.5, image.height),
        today,
    )
}

/// [`super::bilinear_taps`] at sixteen bits: the same four taps and their
/// fallbacks to the anchor, the same weights summing to 65 536, over the
/// 16-bit samples, `(sum + 32 768) >> 16`, held to `today`.
pub(super) fn bilinear_taps16(
    image: &ImageSource<'_>,
    x: Pair,
    y: Pair,
    today: (u8, u8, u8, u8),
) -> Option<[u32; 4]> {
    let (w00, w10, w01, w11) = super::bilinear_weights(x, y);
    if let Some(two) = &image.two_colour {
        let anchor = image.chosen(two, x.near, y.near)?;
        let t10 = image.chosen(two, x.far, y.near).unwrap_or(anchor);
        let t01 = image.chosen(two, x.near, y.far).unwrap_or(anchor);
        let t11 = image.chosen(two, x.far, y.far).unwrap_or(anchor);
        let ones = u32::from(anchor) * w00
            + u32::from(t10) * w10
            + u32::from(t01) * w01
            + u32::from(t11) * w11;
        return Some(two_colour_mix16(two, u128::from(ones), 1 << 16, today));
    }
    let anchor = image.texel16(x.near, y.near)?;
    let t10 = image.texel16(x.far, y.near).unwrap_or(anchor);
    let t01 = image.texel16(x.near, y.far).unwrap_or(anchor);
    let t11 = image.texel16(x.far, y.far).unwrap_or(anchor);
    let mix = |c: usize| {
        let total = u64::from(anchor[c]) * u64::from(w00)
            + u64::from(t10[c]) * u64::from(w10)
            + u64::from(t01[c]) * u64::from(w01)
            + u64::from(t11[c]) * u64::from(w11);
        (total + 32_768) >> 16
    };
    Some(held([mix(0), mix(1), mix(2), mix(3)], today))
}

/// [`super::two_colour_mix`] at sixteen bits: the two colours widened and
/// mixed by the same two sums, `(X0·(W − ones) + X1·ones + W/2) / W`, held
/// to `today`.
fn two_colour_mix16(
    two: &TwoColour<'_>,
    ones: u128,
    weight: u128,
    today: (u8, u8, u8, u8),
) -> [u32; 4] {
    let [zero, one] = two.colours;
    let zeros = weight.saturating_sub(ones);
    let half = weight / 2;
    let mix = |c: usize| {
        let sum = u128::from(widen(zero[c])) * zeros + u128::from(widen(one[c])) * ones;
        ((sum + half) / weight.max(1)).min(u128::from(u64::MAX)) as u64
    };
    held([mix(0), mix(1), mix(2), mix(3)], today)
}

/// [`super::area`] at sixteen bits: the same taps, `today` the 8-bit
/// filter's answer over them.
pub(super) fn area16(
    image: &ImageSource<'_>,
    u: f64,
    v: f64,
    footprint: (u64, u64),
    today: (u8, u8, u8, u8),
) -> Option<[u32; 4]> {
    let cx = area_centre(u, image.width);
    let cy = area_centre(1.0 - v, image.height);
    let (hx, hy) = half_footprint(footprint);
    let (mut columns, mut rows) = (Vec::new(), Vec::new());
    area_line(
        cx.saturating_sub(hx),
        cx.saturating_add(hx),
        image.width,
        &mut columns,
    );
    area_line(
        cy.saturating_sub(hy),
        cy.saturating_add(hy),
        image.height,
        &mut rows,
    );
    area_taps16(image, &columns, &rows, today)
}

/// [`super::area_taps`] at sixteen bits: each tap's coverage times its
/// 16-bit sample, summed a row at a time as the 8-bit filter sums, the
/// quotient rounded as it rounds, held to `today`.
pub(super) fn area_taps16(
    image: &ImageSource<'_>,
    columns: &[Tap],
    rows: &[Tap],
    today: (u8, u8, u8, u8),
) -> Option<[u32; 4]> {
    if let Some(two) = &image.two_colour {
        let (mut ones, mut weight) = (0u128, 0u128);
        for &(ty, oy) in rows {
            let (mut line_ones, mut line_weight) = (0u128, 0u128);
            for &(tx, ox) in columns {
                let Some(one) = image.chosen(two, tx, ty) else {
                    continue;
                };
                line_weight += u128::from(ox);
                line_ones += u128::from(ox) * u128::from(one);
            }
            weight += u128::from(oy) * line_weight;
            ones += u128::from(oy) * line_ones;
        }
        if weight == 0 {
            return None;
        }
        return Some(two_colour_mix16(two, ones, weight, today));
    }
    let mut sum = [0u128; 4];
    let mut weight = 0u128;
    for &(ty, oy) in rows {
        let mut line = [0u128; 4];
        let mut line_weight = 0u128;
        for &(tx, ox) in columns {
            let Some(texel) = image.texel16(tx, ty) else {
                continue;
            };
            let ox = u128::from(ox);
            line_weight += ox;
            for (total, channel) in line.iter_mut().zip(texel) {
                *total += ox * u128::from(channel);
            }
        }
        let oy = u128::from(oy);
        weight += oy * line_weight;
        for (total, part) in sum.iter_mut().zip(line) {
            *total += oy * part;
        }
    }
    if weight == 0 {
        return None;
    }
    let half = weight / 2;
    let mix = |channel: u128| ((channel + half) / weight).min(u128::from(u64::MAX)) as u64;
    Some(held(
        [mix(sum[0]), mix(sum[1]), mix(sum[2]), mix(sum[3])],
        today,
    ))
}

/// A texel's place in an image's samples: its column and its row.
type Texel = (u32, u32);

/// A level's halving at sixteen bits beside its bytes ([`super::halve`]):
/// each pair of 16-bit samples averaged, round half up, held to the byte the
/// 8-bit halving gives the pair — `rgb` and `alpha` that level's bytes, in
/// the order the 8-bit halving writes them.
pub(super) fn halve16(
    source: &ImageSource<'_>,
    pairs: &[(Texel, Texel)],
    rgb: &[u8],
    alpha: &[u8],
) -> (Vec<u16>, Vec<u16>) {
    let mut wide_rgb = Vec::with_capacity(rgb.len());
    let mut wide_alpha = Vec::with_capacity(alpha.len());
    for (index, (first, second)) in pairs.iter().enumerate() {
        let pair = (
            source.texel16(first.0, first.1),
            source.texel16(second.0, second.1),
        );
        let (a, b) = match pair {
            (Some(a), Some(b)) => (a, b),
            (Some(a), None) => (a, a),
            (None, Some(b)) => (b, b),
            (None, None) => ([0; 4], [0; 4]),
        };
        let mean = |c: usize| u64::from((a[c] + b[c]).div_ceil(2));
        for c in 0..3 {
            let byte = rgb.get(index * 3 + c).copied().unwrap_or(0);
            wide_rgb.push(hold(mean(c), byte) as u16);
        }
        let byte = alpha.get(index).copied().unwrap_or(0);
        wide_alpha.push(hold(mean(3), byte) as u16);
    }
    (wide_rgb, wide_alpha)
}

/// The image's edge at sixteen bits ([`super::edge_shape`]): the unit
/// square's coverage at sixteen bits where its edge keeps eight bits and no
/// hard rule, its top bytes `shape`, the 8-bit edge; and otherwise `shape`
/// widened, a reduced edge discarding the precision on purpose.
pub(super) fn edge_shape16(
    draw: &ImageDraw<'_>,
    scratch: &mut FillScratch,
    (x0, y0, width, height): (i32, i32, u32, u32),
    shape: &Mask,
) -> WideMask {
    if draw.edge_bits < 8 {
        return WideMask::widen(shape);
    }
    let cut = draw.cut.as_ref().unwrap_or(&draw.unit_to_device);
    let quad = super::quad_path(cut);
    fill_wide_with(
        scratch,
        &quad,
        FillRule::NonZero,
        x0,
        y0,
        width,
        height,
        0.2,
        draw.stop,
    )
}
