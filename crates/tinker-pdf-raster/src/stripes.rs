//! Coverage a stripe at a time, for a liquid-crystal panel's red, green and
//! blue stripes (`docs/design/lcd-text.md`).
//!
//! A stripe is a third of a pixel wide: stripe `k` of a row is the device
//! interval `[k/3, (k+1)/3)` across, in the page's frame, so pixel `p` holds
//! stripes `3p`, `3p + 1` and `3p + 2`. A shape's stripes are measured by
//! [`fill`](crate::fill::fill) itself — the path mapped by `(x, y) → (3x, y)`
//! and filled over stripe columns as though each were a pixel — so a stripe's
//! coverage is the grid's own: sixteen sub-scanlines a row, exact spans in
//! 1/256 of a stripe. Five integer taps then filter the stripes into three
//! coverages a pixel, in the order the panel's stripes stand.
//!
//! Integer throughout, and every coordinate in the page's frame, so a stripe
//! is the same byte on every target (ruling 4) and in a tile as on the page
//! under it (ruling 5): the region is widened by the filter's reach as
//! geometry, never by what a canvas holds.

use crate::fill::{fill_with, product, FillScratch, Mask};
use crate::geom::{FillRule, Path};
use crate::image::Transform;

/// The order a panel's three stripes stand in, left to right.
///
/// ```
/// use tinker_pdf_raster::{fill_stripes, FillRule, Path, SubpixelOrder};
///
/// // The left third of a pixel, which is red on one panel and blue on another.
/// let mut path = Path::new();
/// path.rect(0.0, 0.0, 1.0 / 3.0, 1.0);
/// let lit = |order: SubpixelOrder| {
///     fill_stripes(&path, FillRule::NonZero, 0, 0, 1, 1, 0.1, order, None).at(0, 0)
/// };
/// let [red, _, blue] = lit(SubpixelOrder::Rgb);
/// assert!(red > blue);
/// assert_eq!(lit(SubpixelOrder::Bgr)[2], red);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SubpixelOrder {
    /// Red, green, blue.
    Rgb,
    /// Blue, green, red.
    Bgr,
}

/// The filter's taps: a pixel's average, `[1, 1, 1]`, taken twice. Its
/// response has a double zero at one cycle a pixel, the stripes' own period,
/// where colour fringes sit; its taps sum to [`TAP_SUM`], so a run of equal
/// stripes filters to itself; and it is symmetric, so it moves no edge.
pub const TAPS: [u32; 5] = [1, 2, 3, 2, 1];

/// What [`TAPS`] sum to, and so what a filtered stripe is divided by.
pub const TAP_SUM: u32 = 9;

/// Stripes the filter reads on each side of the one it writes.
const REACH: usize = 2;

/// Stripes a pixel holds.
const STRIPES: i64 = 3;

/// The map a shape's stripes are filled under: three times across, about the
/// page frame's `x = 0`, and nothing else. `3x` is rounded once, the same way
/// wherever it is computed, and `y` is untouched.
const THREE_ACROSS: Transform = Transform {
    a: 3.0,
    b: 0.0,
    c: 0.0,
    d: 1.0,
    e: 0.0,
    f: 0.0,
};

/// Three coverages a pixel — red, green and blue — over a rectangular
/// region: [`Mask`]'s counterpart for a shape measured a stripe at a time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StripeMask {
    /// Left edge in device pixels.
    pub x0: i32,
    /// Top edge in device pixels.
    pub y0: i32,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Red, green and blue coverage, each 0 to 255, a pixel at a time and
    /// row-major: the canvas's channel order, whatever the panel's.
    pub data: Vec<[u8; 3]>,
}

impl StripeMask {
    /// A mask holding no coverage.
    #[must_use]
    pub fn empty(x0: i32, y0: i32, width: u32, height: u32) -> StripeMask {
        let len = (width as usize).saturating_mul(height as usize);
        StripeMask {
            x0,
            y0,
            width,
            height,
            data: vec![[0; 3]; len],
        }
    }

    /// The three coverages at a device pixel, none outside the mask.
    #[must_use]
    pub fn at(&self, x: i32, y: i32) -> [u8; 3] {
        let (Some(col), Some(row)) = (x.checked_sub(self.x0), y.checked_sub(self.y0)) else {
            return [0; 3];
        };
        if col < 0 || row < 0 || col as u32 >= self.width || row as u32 >= self.height {
            return [0; 3];
        }
        let index = (row as usize) * (self.width as usize) + (col as usize);
        self.data.get(index).copied().unwrap_or([0; 3])
    }

    /// Multiplies `other`'s coverage into all three of this mask's coverages
    /// alike, keeping this mask's rectangle: a clip, or a soft mask, over a
    /// shape measured a stripe at a time, before it is composited
    /// (`docs/design/lcd-text.md`).
    ///
    /// Each product is rounded as [`Mask::intersect_in_place`] rounds one, so
    /// each channel comes out as that method's product of a mask of the
    /// channel's coverage alone, and three equal coverages stay equal.
    /// `other` is read at every pixel of this mask's rectangle, its
    /// [`Mask::outside`] beyond its own; this mask reads zero outside itself,
    /// and so does the product.
    pub fn intersect_in_place(&mut self, other: &Mask) {
        let width = self.width as usize;
        if width == 0 {
            return;
        }
        for (row, line) in (0..self.height).zip(self.data.chunks_exact_mut(width)) {
            let y = self.y0.saturating_add(row as i32);
            for (col, pixel) in (0..self.width).zip(line.iter_mut()) {
                let clip = other.at(self.x0.saturating_add(col as i32), y);
                for coverage in pixel.iter_mut() {
                    *coverage = product(*coverage, clip);
                }
            }
        }
    }

    /// The grey mask of each pixel's mean coverage ([`mean_coverage`]), over
    /// this mask's rectangle and reading zero outside it: what a canvas with
    /// no red, green and blue channels composites a stripe mask as.
    #[must_use]
    pub(crate) fn mean(&self) -> Mask {
        Mask {
            x0: self.x0,
            y0: self.y0,
            width: self.width,
            height: self.height,
            data: self.data.iter().copied().map(mean_coverage).collect(),
            outside: 0,
        }
    }

    /// The canvas pixels this mask can put coverage on, as
    /// [`Mask::overlap_at`] gives them for a mask reading zero outside itself:
    /// its own rectangle, in the indices of a canvas of `width` by `height`
    /// standing at device pixel `origin`, clamped to that canvas, as
    /// `(x0, y0, x1, y1)` with the far edges exclusive.
    #[must_use]
    pub(crate) fn overlap_at(
        &self,
        origin: (i32, i32),
        width: u32,
        height: u32,
    ) -> (u32, u32, u32, u32) {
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
}

/// The mean of a pixel's three coverages, rounded to nearest:
/// `(r + g + b + 1) / 3` in integers, a third never being a half. Three equal
/// coverages are their own mean.
#[must_use]
pub(crate) fn mean_coverage([r, g, b]: [u8; 3]) -> u8 {
    let sum = u32::from(r) + u32::from(g) + u32::from(b);
    // At most `(3 × 255 + 1) / 3`, which is 255.
    u8::try_from((sum + 1) / 3).unwrap_or(u8::MAX)
}

/// A stripe's filtered coverage from the five stripes around it, the one it
/// writes in the middle: [`TAPS`] summed and divided by [`TAP_SUM`], rounded
/// half up. The largest sum is `9 × 255 + 4`, which divides to 255, so the
/// answer is a byte.
fn filtered(window: &[u8]) -> u8 {
    let sum: u32 = window
        .iter()
        .zip(TAPS)
        .map(|(&c, tap)| u32::from(c) * tap)
        .sum();
    u8::try_from((sum + TAP_SUM / 2) / TAP_SUM).unwrap_or(u8::MAX)
}

/// The stripe columns a mask over pixels `x0` to `x0 + width` reads: the
/// region widened by one whole pixel each side, which holds the two stripes
/// the filter reads past either end, three stripes a pixel, as `(first,
/// count)`. `None` where they do not fit the fill's coordinates.
fn stripe_columns(x0: i32, width: u32) -> Option<(i32, u32)> {
    let first = (i64::from(x0) - 1).checked_mul(STRIPES)?;
    let count = (i64::from(width) + 2).checked_mul(STRIPES)?;
    Some((i32::try_from(first).ok()?, u32::try_from(count).ok()?))
}

/// A shape's coverage a stripe at a time over a region of pixels, filtered
/// into three coverages a pixel in `order` ([`fill_with`]'s arguments
/// otherwise, and its scratch of its own).
///
/// The stripes are `fill` of the path mapped three times across, under the
/// same rule and tolerance, over the region widened by one pixel each side;
/// each pixel's three coverages are its stripes filtered by [`TAPS`]. A region
/// whose stripe columns would not fit the fill's coordinates — a pixel more
/// than about 715 million from the origin — holds no coverage. `stop` is the
/// fill's, and a stopped fill's stripes filter as they stand.
#[allow(clippy::too_many_arguments)]
#[must_use]
pub fn fill_stripes(
    path: &Path,
    rule: FillRule,
    x0: i32,
    y0: i32,
    width: u32,
    height: u32,
    tolerance: f64,
    order: SubpixelOrder,
    stop: Option<&dyn Fn() -> bool>,
) -> StripeMask {
    fill_stripes_with(
        &mut FillScratch::new(),
        path,
        rule,
        x0,
        y0,
        width,
        height,
        tolerance,
        order,
        stop,
    )
}

/// [`fill_stripes`], filling through `scratch` as [`fill_with`] does.
#[allow(clippy::too_many_arguments)]
#[must_use]
pub fn fill_stripes_with(
    scratch: &mut FillScratch,
    path: &Path,
    rule: FillRule,
    x0: i32,
    y0: i32,
    width: u32,
    height: u32,
    tolerance: f64,
    order: SubpixelOrder,
    stop: Option<&dyn Fn() -> bool>,
) -> StripeMask {
    let mut mask = StripeMask::empty(x0, y0, width, height);
    if width == 0 || height == 0 {
        return mask;
    }
    let Some((first, count)) = stripe_columns(x0, width) else {
        return mask;
    };
    let stripes = fill_with(
        scratch,
        &path.mapped(&THREE_ACROSS),
        rule,
        first,
        y0,
        count,
        height,
        tolerance,
        stop,
    );
    filter_into(&stripes, order, &mut mask);
    mask
}

/// `stripes`, a row of stripe columns one pixel wider than `mask` on each
/// side, filtered into `mask`'s three coverages a pixel.
///
/// The region's stripe `j` is column `j + 3` of a row of `stripes`, and its
/// window of five starts at column `j + 1`: the windows of a row taken from
/// the second, three a pixel.
fn filter_into(stripes: &Mask, order: SubpixelOrder, mask: &mut StripeMask) {
    let span = stripes.width as usize;
    let width = mask.width as usize;
    if span == 0 || width == 0 {
        return;
    }
    for (line, target) in stripes
        .data
        .chunks_exact(span)
        .zip(mask.data.chunks_exact_mut(width))
    {
        let mut filtered_stripes = line.windows(2 * REACH + 1).skip(1).map(filtered);
        for pixel in target.iter_mut() {
            let (Some(left), Some(middle), Some(right)) = (
                filtered_stripes.next(),
                filtered_stripes.next(),
                filtered_stripes.next(),
            ) else {
                break;
            };
            *pixel = match order {
                SubpixelOrder::Rgb => [left, middle, right],
                SubpixelOrder::Bgr => [right, middle, left],
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fill::fill;

    fn rect(x: f64, y: f64, w: f64, h: f64) -> Path {
        let mut path = Path::new();
        path.rect(x, y, w, h);
        path
    }

    /// The taps are `[1, 1, 1]` convolved with itself, and a run of five
    /// equal stripes filters to that stripe at every coverage: unit gain.
    #[test]
    fn the_taps_are_a_pixels_average_taken_twice() {
        let mut twice = [0u32; 5];
        for i in 0..3 {
            for j in 0..3 {
                twice[i + j] += 1;
            }
        }
        assert_eq!(TAPS, twice);
        assert_eq!(TAPS.iter().sum::<u32>(), TAP_SUM);
        for c in 0..=255u8 {
            assert_eq!(filtered(&[c; 5]), c, "five stripes of {c}");
        }
        assert_eq!(
            filtered(&[1, 0, 0, 0, 0]),
            0,
            "a ninth of a level rounds to nothing"
        );
        assert_eq!(filtered(&[255, 0, 0, 0, 0]), 28, "a ninth of 255");
        assert_eq!(filtered(&[255, 255, 0, 0, 0]), 85, "three ninths of 255");
        assert_eq!(
            filtered(&[0, 0, 255, 0, 0]),
            85,
            "the middle stripe's third"
        );
        assert_eq!(filtered(&[0, 0, 255, 255, 255]), 170, "six ninths, rounded");
    }

    /// A shape covering the region and a pixel past it on every side fills
    /// every channel of every pixel, in both orders.
    #[test]
    fn a_whole_region_of_stripes_is_whole_in_every_channel() {
        for order in [SubpixelOrder::Rgb, SubpixelOrder::Bgr] {
            let mask = fill_stripes(
                &rect(0.0, 0.0, 10.0, 6.0),
                FillRule::NonZero,
                2,
                1,
                5,
                4,
                0.1,
                order,
                None,
            );
            assert_eq!((mask.x0, mask.y0, mask.width, mask.height), (2, 1, 5, 4));
            assert!(
                mask.data.iter().all(|&pixel| pixel == [255; 3]),
                "{order:?}"
            );
        }
    }

    /// **A horizontal edge is grey in all three channels.** Away from the
    /// shape's ends every stripe of a row holds the same partial coverage,
    /// and equal stripes filter to themselves, so each channel is the grey
    /// fill's coverage at that pixel.
    #[test]
    fn a_horizontal_edge_is_its_grey_coverage_in_every_channel() {
        let path = rect(-4.0, 1.3, 20.0, 2.45);
        let grey = fill(&path, FillRule::NonZero, 0, 0, 8, 5, 0.1, None);
        let stripes = fill_stripes(
            &path,
            FillRule::NonZero,
            0,
            0,
            8,
            5,
            0.1,
            SubpixelOrder::Rgb,
            None,
        );
        for y in 0..5 {
            for x in 0..8 {
                let c = grey.at(x, y);
                assert_eq!(stripes.at(x, y), [c; 3], "pixel ({x}, {y})");
            }
        }
        assert!(
            grey.data.iter().any(|&c| c > 0 && c < 255),
            "the edges are partial"
        );
    }

    /// **A vertical edge is three coverages.** A rectangle from a third of
    /// the way into pixel 2 to a third of the way into pixel 8, rows whole,
    /// covers stripes 7 to 24 and no other: pixel 2 holds stripes 6, 7 and 8,
    /// the last two the shape's. Filtered, each stripe is the ninths of the
    /// shape its five taps read — 255 × n / 9, rounded — so the coverages
    /// climb across the left edge and fall across the right, the filter
    /// reaching a stripe past each into the pixel beside; and the panel's
    /// other order reads every pixel's three right to left.
    #[test]
    fn a_vertical_edge_at_a_stripe_is_three_coverages_and_bgr_reverses_them() {
        let path = rect(2.0 + 1.0 / 3.0, 0.0, 6.0, 4.0);
        let fill_in = |order| fill_stripes(&path, FillRule::NonZero, 0, 0, 10, 4, 0.1, order, None);
        let rgb = fill_in(SubpixelOrder::Rgb);
        let bgr = fill_in(SubpixelOrder::Bgr);
        let ninths = |n: u32| ((255 * n + 4) / 9) as u8;
        assert_eq!(rgb.at(0, 1), [0, 0, 0]);
        assert_eq!(
            rgb.at(1, 1),
            [0, 0, ninths(1)],
            "stripe 5 reads stripe 7 at its outermost tap"
        );
        assert_eq!(
            rgb.at(2, 1),
            [ninths(3), ninths(6), ninths(8)],
            "pixel 2's stripes read three, six and eight ninths of the shape"
        );
        assert_eq!(
            rgb.at(3, 1),
            [255; 3],
            "stripes 9 to 11 read only the shape"
        );
        assert_eq!(rgb.at(7, 1), [255, 255, ninths(8)]);
        assert_eq!(
            rgb.at(8, 1),
            [ninths(6), ninths(3), ninths(1)],
            "the right edge mirrors the left"
        );
        assert_eq!(rgb.at(9, 1), [0, 0, 0]);
        for y in 0..4 {
            for x in 0..10 {
                let [r, g, b] = rgb.at(x, y);
                assert_eq!(bgr.at(x, y), [b, g, r], "pixel ({x}, {y})");
            }
        }
    }

    /// An empty region fills nothing; a region whose stripe columns would not
    /// fit the fill's coordinates holds no coverage rather than panicking;
    /// a fill stopped before its first row holds none either.
    #[test]
    fn a_region_with_no_stripes_to_fill_holds_no_coverage() {
        let path = rect(0.0, 0.0, 4.0, 4.0);
        for (x0, width, height) in [(0, 0, 4), (0, 4, 0), (i32::MAX - 1, 4, 4), (i32::MIN, 4, 4)] {
            let mask = fill_stripes(
                &path,
                FillRule::NonZero,
                x0,
                0,
                width,
                height,
                0.1,
                SubpixelOrder::Rgb,
                None,
            );
            assert_eq!(mask.data.len(), (width * height) as usize);
            assert!(
                mask.data.iter().all(|&pixel| pixel == [0; 3]),
                "{x0} {width} {height}"
            );
        }
        let stop = || true;
        let stopped = fill_stripes(
            &path,
            FillRule::NonZero,
            0,
            0,
            4,
            4,
            0.1,
            SubpixelOrder::Rgb,
            Some(&stop),
        );
        assert!(stopped.data.iter().all(|&pixel| pixel == [0; 3]));
    }

    /// Outside itself a mask reports nothing, and inside it reads its own
    /// pixels.
    #[test]
    fn a_stripe_mask_reads_zero_outside_itself() {
        let mut mask = StripeMask::empty(3, 4, 2, 2);
        mask.data[3] = [1, 2, 3];
        assert_eq!(mask.at(4, 5), [1, 2, 3]);
        for (x, y) in [(2, 4), (5, 4), (3, 3), (3, 6), (i32::MIN, 4), (3, i32::MIN)] {
            assert_eq!(mask.at(x, y), [0; 3], "({x}, {y})");
        }
    }

    /// **A clip multiplies all three coverages alike** (RC-10.3): each
    /// channel of the product is `Mask::intersect_in_place`'s product of a
    /// mask of that channel's coverage alone, for a clip inside the stripe
    /// mask, one hanging off it, one wholly off it and a soft mask reading a
    /// value of its own outside its box. The product keeps the stripe mask's
    /// rectangle and reads zero outside it, and three equal coverages stay
    /// equal.
    #[test]
    fn a_clip_multiplies_all_three_coverages_alike() {
        let mut stripes = StripeMask::empty(-3, 2, 9, 6);
        for (i, pixel) in (0u32..).zip(stripes.data.iter_mut()) {
            *pixel = if i % 5 == 0 {
                [(i * 41 % 256) as u8; 3]
            } else {
                [
                    (i * 37 % 256) as u8,
                    ((i * 91 + 13) % 256) as u8,
                    ((i * 53 + 200) % 256) as u8,
                ]
            };
        }
        let ramp = |x0: i32, y0: i32, width: u32, height: u32, outside: u8| Mask {
            x0,
            y0,
            width,
            height,
            data: (0..width * height).map(|i| (i * 29 % 256) as u8).collect(),
            outside,
        };
        for clip in [
            ramp(-1, 3, 4, 3, 0),
            ramp(4, 6, 8, 8, 0),
            ramp(40, 40, 2, 2, 0),
            ramp(0, 0, 3, 5, 140),
        ] {
            let mut product = stripes.clone();
            product.intersect_in_place(&clip);
            assert_eq!(
                (product.x0, product.y0, product.width, product.height),
                (-3, 2, 9, 6)
            );
            for k in 0..3 {
                let mut alone = Mask {
                    x0: -3,
                    y0: 2,
                    width: 9,
                    height: 6,
                    data: stripes.data.iter().map(|pixel| pixel[k]).collect(),
                    outside: 0,
                };
                alone.intersect_in_place(&clip);
                for y in -1..10 {
                    for x in -6..10 {
                        assert_eq!(
                            product.at(x, y)[k],
                            alone.at(x, y),
                            "channel {k} at ({x}, {y}) under {clip:?}"
                        );
                    }
                }
            }
            for (before, after) in stripes.data.iter().zip(&product.data) {
                if before.iter().all(|&c| c == before[0]) {
                    assert_eq!(after, &[after[0]; 3], "{before:?} under {clip:?}");
                }
            }
        }
    }

    /// A stripe mask's mean is the nearest whole number to a third of its
    /// three coverages' sum, `(r + g + b + 1) / 3`, at every sum they can
    /// make, three alike being their own mean; its grey mask holds that mean
    /// over the stripe mask's rectangle, and a stripe mask reaches the canvas
    /// pixels that grey mask reaches.
    #[test]
    fn a_stripe_mask_s_mean_and_reach_are_its_grey_mask_s() {
        for sum in 0..=765u32 {
            let r = sum.min(255);
            let g = (sum - r).min(255);
            let b = sum - r - g;
            let mean = u32::from(mean_coverage([r as u8, g as u8, b as u8]));
            assert!(
                3 * mean + 1 >= sum && 3 * mean <= sum + 1,
                "sum {sum}: {mean}"
            );
        }
        for c in 0..=255u8 {
            assert_eq!(mean_coverage([c; 3]), c);
        }
        let mask = StripeMask {
            x0: 5,
            y0: -2,
            width: 3,
            height: 2,
            data: vec![
                [1, 2, 4],
                [255, 255, 254],
                [0, 0, 1],
                [10, 10, 10],
                [200, 0, 0],
                [255; 3],
            ],
        };
        let grey = mask.mean();
        assert_eq!(
            (grey.x0, grey.y0, grey.width, grey.height, grey.outside),
            (5, -2, 3, 2, 0)
        );
        assert_eq!(grey.data, [2, 255, 0, 10, 67, 255]);
        for (origin, width, height) in [
            ((0, 0), 10, 10),
            ((6, -1), 4, 4),
            ((-20, -20), 5, 5),
            ((7, 0), 1, 1),
            ((0, 0), 0, 0),
        ] {
            assert_eq!(
                mask.overlap_at(origin, width, height),
                grey.overlap_at(origin, width, height),
                "{origin:?} {width}x{height}"
            );
        }
    }
}
