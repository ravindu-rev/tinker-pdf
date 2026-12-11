//! Coverage at sixteen bits (`docs/design/sixteen-bit.md`, "Coverage"): the
//! 4 096 units a pixel's sweep accumulates, kept at the width a 16-bit canvas
//! composites them at, beside the 8-bit [`Mask`] every other caller keeps.
//!
//! A pixel holding `units` of its 4 096 is `min(16·units, 65 535)` here and
//! `min(units / 16, 255)` in a [`Mask`]; the first's top byte is the second
//! for every count, the cap included, so a wide mask is (A) with nothing
//! held. Its products hold, a hardened or quantised wide mask is its 8-bit
//! reduction widened — the reduction discards the precision on purpose — and
//! its units are the page frame's, so a tile measures what the page measures
//! (ruling 5).

use super::{common_of, joint_of, product, FillRule, FillScratch, Mask, Measure, Path};

/// A coverage mask at sixteen bits a pixel: [`Mask`] with each pixel the
/// units its sweep held, `min(16·units, 65 535)`, rather than their byte.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WideMask {
    /// Left edge in device pixels.
    pub x0: i32,
    /// Top edge in device pixels.
    pub y0: i32,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Coverage, 0 to 65 535, row-major.
    pub data: Vec<u16>,
    /// What the mask reads at every device pixel outside its rectangle, as
    /// [`Mask::outside`] reads it.
    pub outside: u16,
}

/// `a·b / 65 535`, rounded to nearest.
fn mul16(a: u16, b: u16) -> u32 {
    ((u64::from(a) * u64::from(b) + 32_767) / 65_535) as u32
}

/// `value` held into the interval of `byte`.
fn hold(value: u32, byte: u8) -> u16 {
    let low = 256 * u32::from(byte);
    value.clamp(low, low + 255) as u16
}

/// A byte of coverage at sixteen bits, `257·b`.
fn widen(byte: u8) -> u16 {
    u16::from(byte) * 257
}

/// Two 16-bit coverages multiplied: `mul16`, held to [`product`] of their
/// top bytes.
fn product16(a: u16, b: u16) -> u16 {
    hold(mul16(a, b), product((a >> 8) as u8, (b >> 8) as u8))
}

impl WideMask {
    /// An all-zero mask, reading zero outside itself too.
    #[must_use]
    pub fn empty(x0: i32, y0: i32, width: u32, height: u32) -> WideMask {
        WideMask::uniform(x0, y0, width, height, 0)
    }

    /// A mask holding one value everywhere in its rectangle, and zero outside
    /// it.
    #[must_use]
    pub fn uniform(x0: i32, y0: i32, width: u32, height: u32, value: u16) -> WideMask {
        let len = (width as usize).saturating_mul(height as usize);
        WideMask {
            x0,
            y0,
            width,
            height,
            data: vec![value; len],
            outside: 0,
        }
    }

    /// The same mask, reading `outside` beyond its rectangle.
    #[must_use]
    pub fn with_outside(mut self, outside: u16) -> WideMask {
        self.outside = outside;
        self
    }

    /// A [`Mask`] at sixteen bits: each byte widened, `257·b`.
    #[must_use]
    pub fn widen(mask: &Mask) -> WideMask {
        WideMask {
            x0: mask.x0,
            y0: mask.y0,
            width: mask.width,
            height: mask.height,
            data: mask.data.iter().map(|byte| widen(*byte)).collect(),
            outside: widen(mask.outside),
        }
    }

    /// The 8-bit mask this one refines: each pixel's top byte, which is the
    /// byte [`Mask`] holds for the same units.
    #[must_use]
    pub fn narrow(&self) -> Mask {
        Mask {
            x0: self.x0,
            y0: self.y0,
            width: self.width,
            height: self.height,
            data: self.data.iter().map(|value| (value >> 8) as u8).collect(),
            outside: (self.outside >> 8) as u8,
        }
    }

    /// The canvas pixels this mask can put coverage on, as
    /// [`Mask::overlap_at`] answers it.
    #[must_use]
    pub fn overlap_at(&self, origin: (i32, i32), width: u32, height: u32) -> (u32, u32, u32, u32) {
        if self.outside != 0 {
            return (0, 0, width, height);
        }
        let clamp = |value: i64, limit: u32| value.clamp(0, i64::from(limit)) as u32;
        let (left, top) = (
            i64::from(self.x0) - i64::from(origin.0),
            i64::from(self.y0) - i64::from(origin.1),
        );
        let x0 = clamp(left, width);
        let y0 = clamp(top, height);
        let x1 = clamp(left + i64::from(self.width), width);
        let y1 = clamp(top + i64::from(self.height), height);
        (x0, y0, x1.max(x0), y1.max(y0))
    }

    /// Coverage at a device pixel: [`WideMask::outside`] beyond the
    /// rectangle.
    #[must_use]
    pub fn at(&self, x: i32, y: i32) -> u16 {
        let col = i64::from(x) - i64::from(self.x0);
        let row = i64::from(y) - i64::from(self.y0);
        if col < 0 || row < 0 || col >= i64::from(self.width) || row >= i64::from(self.height) {
            return self.outside;
        }
        let index = (row as usize) * (self.width as usize) + (col as usize);
        self.data.get(index).copied().unwrap_or(0)
    }

    /// Every pixel whole or empty, as [`Mask::harden`] decides on the top
    /// bytes, widened.
    pub fn harden(&mut self) {
        let mut narrow = self.narrow();
        narrow.harden();
        *self = WideMask::widen(&narrow);
    }

    /// Every pixel's coverage reduced to `bits` bits, as [`Mask::quantise`]
    /// reduces the top bytes, widened.
    pub fn quantise(&mut self, bits: u8) {
        if bits >= 8 {
            return;
        }
        let mut narrow = self.narrow();
        narrow.quantise(bits);
        *self = WideMask::widen(&narrow);
    }

    /// Intersects with another wide mask, multiplying coverages at sixteen
    /// bits, each product held to [`Mask::intersect`]'s of the top bytes,
    /// over the rectangle and with the outside value `intersect` takes.
    #[must_use]
    pub fn intersect(&self, other: &WideMask) -> WideMask {
        let mine = (self.x0, self.y0, self.width, self.height);
        let theirs = (other.x0, other.y0, other.width, other.height);
        let (x0, y0, width, height) = match (self.outside, other.outside) {
            (0, 0) => common_of(mine, theirs),
            (0, _) => mine,
            (_, 0) => theirs,
            _ => joint_of(mine, theirs),
        };
        let mut out = WideMask::empty(x0, y0, width, height)
            .with_outside(product16(self.outside, other.outside));
        for row in 0..height {
            let y = y0.saturating_add(row as i32);
            for col in 0..width {
                let x = x0.saturating_add(col as i32);
                let index = (row as usize) * (width as usize) + (col as usize);
                if let Some(slot) = out.data.get_mut(index) {
                    *slot = product16(self.at(x, y), other.at(x, y));
                }
            }
        }
        out
    }

    /// Multiplies `other`'s coverage into this mask, keeping this one's
    /// rectangle, as [`Mask::intersect_in_place`] does.
    pub fn intersect_in_place(&mut self, other: &WideMask) {
        if self.outside != 0 {
            *self = self.intersect(other);
            return;
        }
        for row in 0..self.height {
            let y = self.y0.saturating_add(row as i32);
            let base = (row as usize) * (self.width as usize);
            for col in 0..self.width {
                let x = self.x0.saturating_add(col as i32);
                let Some(slot) = self.data.get_mut(base + col as usize) else {
                    continue;
                };
                *slot = product16(*slot, other.at(x, y));
            }
        }
    }
}

/// [`super::fill`] at sixteen bits: the same sweep, each pixel's units kept
/// as `min(16·units, 65 535)`, the top byte of every pixel the byte `fill`
/// writes there.
#[allow(clippy::too_many_arguments)]
#[must_use]
pub fn fill_wide(
    path: &Path,
    rule: FillRule,
    x0: i32,
    y0: i32,
    width: u32,
    height: u32,
    tolerance: f64,
    stop: Option<&dyn Fn() -> bool>,
) -> WideMask {
    fill_wide_with(
        &mut FillScratch::new(),
        path,
        rule,
        x0,
        y0,
        width,
        height,
        tolerance,
        stop,
    )
}

/// [`fill_wide`], working in `scratch`, as [`super::fill_with`] works.
#[allow(clippy::too_many_arguments)]
#[must_use]
pub fn fill_wide_with(
    scratch: &mut FillScratch,
    path: &Path,
    rule: FillRule,
    x0: i32,
    y0: i32,
    width: u32,
    height: u32,
    tolerance: f64,
    stop: Option<&dyn Fn() -> bool>,
) -> WideMask {
    let mut mask = WideMask::empty(x0, y0, width, height);
    if width == 0 || height == 0 {
        return mask;
    }
    let FillScratch {
        points,
        ends,
        edges,
        work,
        ..
    } = scratch;
    super::flatten_flat(path, tolerance, points, ends);
    edges.clear();
    let mut open = false;
    let mut begin = 0;
    for end in ends.iter() {
        if let Some(poly) = points.get(begin..*end) {
            open |= super::build_edges(poly, edges);
        }
        begin = *end;
    }
    let rect = (mask.x0, mask.y0, mask.width, mask.height);
    work.sweep(
        rect,
        &mut mask.data,
        edges,
        open,
        rule,
        stop,
        Measure::Coverage,
    );
    mask
}

/// [`super::fill_outline`] at sixteen bits: the outline the last stroke wrote
/// into `scratch`, filled under the non-zero rule, each pixel's units kept
/// at sixteen bits.
#[must_use]
pub fn fill_outline_wide(
    scratch: &mut FillScratch,
    x0: i32,
    y0: i32,
    width: u32,
    height: u32,
    stop: Option<&dyn Fn() -> bool>,
) -> WideMask {
    let mut mask = WideMask::empty(x0, y0, width, height);
    if width == 0 || height == 0 {
        return mask;
    }
    let FillScratch { outline, work, .. } = scratch;
    let rect = (mask.x0, mask.y0, mask.width, mask.height);
    work.sweep(
        rect,
        &mut mask.data,
        &outline.edges,
        outline.open,
        FillRule::NonZero,
        stop,
        Measure::Coverage,
    );
    mask
}
