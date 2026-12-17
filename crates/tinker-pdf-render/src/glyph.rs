//! Filled outline glyphs drawn from position-independent masks
//! (`docs/design/performance.md`, P-06).
//!
//! A glyph's device transform is split into what its shape depends on and
//! where it stands. The shape is the em-to-device 2x2, quantised to
//! [`MATRIX_STEPS`] steps a pixel an em, and the origin's sub-pixel phase,
//! quantised to [`PHASES`] steps a pixel on each axis; the outline is
//! rasterised under those alone, in a frame whose pixel (0, 0) is the one the
//! origin falls in. Where it stands is that pixel, a whole number in the
//! page's frame, and placing the mask there is an integer offset that cannot
//! round. So the same glyph at the same phase draws the same mask wherever it
//! is on the page, which is what lets P-06.3 keep one.
//!
//! **Ruling 5.** The phase is taken from the origin in the page's frame —
//! `Renderer::base` is never translated, so a tile, a group's buffer and the
//! page all compute the same number — and a canvas subtracts its corner only
//! when it indexes the placed mask. A glyph on a phase boundary therefore
//! rounds the same way in a tile and on the page under it.

use tinker_pdf_content::Matrix;
use tinker_pdf_font::{Outline, Segment};
use tinker_pdf_raster::{
    fill::{fill, fill_hard, fill_scan_converted, HardEdge, Mask, ScanRules},
    geom::{FillRule, Path},
    stripes::{fill_stripes, StripeMask, SubpixelOrder},
};

/// Sub-pixel phases a pixel holds, on each axis: an origin's fraction of a
/// pixel is rounded to the nearest sixteenth, so a glyph moves at most a
/// thirty-second of a pixel along each axis, and one shape has up to
/// 16 × 16 = 256 phases.
pub(crate) const PHASES: u8 = 16;

/// Steps a device pixel an em is quantised to: each entry of the 2x2 is
/// rounded to the nearest 1/256 of a pixel an em, so a point one em from the
/// origin moves at most 1/256 of a pixel, one unit of the scanline's own
/// horizontal resolution.
pub(crate) const MATRIX_STEPS: f64 = 256.0;

/// The most pixels a glyph's mask may hold. A glyph whose mask would hold
/// more keeps the path route, which rasterises only the pixels its clip and
/// its canvas can show: a heading's glyph is worth no mask, and a glyph far
/// larger than its page must not be rasterised whole.
pub(crate) const MAX_GLYPH_MASK_PIXELS: u64 = 1 << 16;

/// The pixels a mask reaches past its outline's bounds on every side, as the
/// path route's paint region does (`SLACK` in `lib.rs`): the flattener may
/// round an ulp past an extreme control point, and an extreme on a pixel
/// boundary is the common case for a glyph.
const SLACK: i64 = 1;

/// The highest text contrast level (`docs/design/lcd-text.md`, "The contrast
/// control"); a level above it reads as it.
pub(crate) const MAX_CONTRAST: u8 = 8;

/// The text contrast curve at `level`, 0 to [`MAX_CONTRAST`], as a table of
/// the 256 coverages: `T_L(c) = c + (L·c·(255 − c) + 1020) / 2040`, in
/// integers (`docs/design/lcd-text.md`, "The contrast control").
///
/// `T_0` is the identity, and every level keeps 0 at 0 and 255 at 255. The
/// curve is non-decreasing at every level — its slope, `1 + L(255 − 2c) /
/// 2040`, is at least `1 − 8·255/2040 = 0` at the highest — and darkens a
/// partly covered pixel as a gamma above one would, with no power function:
/// a half-covered 128 is 128, 144, 160, 176 and 192 at levels 0, 2, 4, 6
/// and 8. The largest product, `8·128·127 + 1020`, is far inside `u32`.
pub(crate) fn contrast_table(level: u8) -> [u8; 256] {
    let level = u32::from(level.min(MAX_CONTRAST));
    let mut table = [0u8; 256];
    for (c, slot) in (0u32..).zip(table.iter_mut()) {
        let darker = c + (level * c * (255 - c) + 1020) / 2040;
        *slot = u8::try_from(darker).unwrap_or(u8::MAX);
    }
    table
}

/// The text contrast curve at sixteen bits (`docs/design/sixteen-bit.md`'s
/// twin arithmetic): `C + (L·C·(65 535 − C) + 4·65 535) / (8·65 535)` for a
/// 16-bit coverage `C` — the 8-bit curve's formula over `0..=65 535` — held
/// into the interval of `table`'s byte for `C`'s top byte, so the top byte is
/// the 8-bit curve's. In `u64`: the product is at most `8·65 535²/4`.
pub(crate) fn contrast_wide(level: u8, table: &[u8; 256], coverage: u16) -> u16 {
    let level = u64::from(level.min(MAX_CONTRAST));
    let c = u64::from(coverage);
    let darker = c + (level * c * (65_535 - c) + 4 * 65_535) / (8 * 65_535);
    let byte = u64::from(table[usize::from(coverage >> 8)]);
    let held = darker.clamp(256 * byte, 256 * byte + 255);
    u16::try_from(held).unwrap_or(u16::MAX)
}

/// The pixels per em at and past which a glyph is not darkened
/// (`docs/design/hinting.md`, "Stem darkening"): the amount falls by a
/// sixty-fourth of a pixel a side across, and half that down, for each pixel
/// an em from 8 up to here.
const DARKENING_FADES_AT: f64 = 24.0;

/// The amounts stem darkening moves a glyph's outline outward by, per side,
/// in device pixels, as `(horizontal, vertical)` for the glyph whose
/// em-to-device 2x2 is `a`, `b`, `c` and `d` (`docs/design/hinting.md`,
/// "Stem darkening").
///
/// Its pixels per em `p` is `sqrt(|ad − bc|)`, which no rotation changes;
/// across is `clamp(24 − p, 0, 16) / 64` and down half that, so 16/64 and
/// 8/64 at 8 pixels an em and below, falling linearly to none at 24. An
/// axis-aligned 2x2 (`b` and `c` zero) takes across on `x` and down on `y`; a
/// quarter turn (`a` and `d` zero) swaps them, so a glyph's own vertical
/// stems still take across; any other 2x2 takes down on both, the one amount
/// that does not depend on the angle and the lighter of the two. A 2x2 whose
/// size is not a number, or is past every finite one, takes none. Only
/// `sqrt`, correctly rounded by IEEE 754, and the four operations are used,
/// so the amount is the same on every target (ruling 4).
pub(crate) fn darkening(a: f64, b: f64, c: f64, d: f64) -> (f64, f64) {
    let ppem = (a * d - b * c).abs().sqrt();
    let short = DARKENING_FADES_AT - ppem;
    if !short.is_finite() || short <= 0.0 {
        return (0.0, 0.0);
    }
    let short = short.min(16.0);
    let across = short / 64.0;
    let down = short / 128.0;
    if b == 0.0 && c == 0.0 {
        (across, down)
    } else if a == 0.0 && d == 0.0 {
        (down, across)
    } else {
        (down, down)
    }
}

/// The fewest pixels per em a glyph is fitted at, in steps of
/// 1 / [`MATRIX_STEPS`]: below a pixel there is no grid to fit
/// (`docs/design/hinting.md`, "When a glyph is hinted").
const LEAST_FITTED: i32 = 256;

/// The most, in the same steps: past 1 024 pixels an em a glyph is drawn from
/// its em outline.
const MOST_FITTED: i32 = 1_024 * 256;

/// The em's extent of a glyph whose em square `transform` maps to user
/// space, in points and 26.6 (`GlyphSize::points`, what `MPS` answers): the
/// square root of its 2x2's determinant, which no rotation changes, times 64
/// and rounded, a half away from zero. `None` where that is not a number
/// `i32` holds. Only `sqrt`, correctly rounded by IEEE 754, and the four
/// operations, so it is the same on every target (ruling 4).
pub(crate) fn em_points(transform: &Matrix) -> Option<i32> {
    let determinant = transform.a * transform.d - transform.b * transform.c;
    let points = (determinant.abs().sqrt() * 64.0).round();
    (points.is_finite() && points <= f64::from(i32::MAX)).then_some(points as i32)
}

/// A glyph's shape and where it stands, quantised.
///
/// The 2x2 and the phase are everything a mask depends on besides its outline;
/// the origin is where it is placed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct Placement {
    /// The em-to-device 2x2, `a`, `b`, `c` and `d`, in steps of
    /// 1 / [`MATRIX_STEPS`] of a pixel an em.
    pub(crate) matrix: [i32; 4],
    /// The origin's phase on each axis, in steps of 1 / [`PHASES`] of a pixel:
    /// `0` to `PHASES - 1`.
    pub(crate) phase: [u8; 2],
    /// The page-frame pixel the phase is measured from.
    pub(crate) origin: [i32; 2],
    /// Whether the outline drawn under it is one its source fitted at the
    /// glyph's size ([`Placement::fitted`]): in device pixels about the
    /// origin already, placed by the 2x2's signs alone.
    pub(crate) fitted: bool,
}

impl Placement {
    /// The placement of a glyph whose em square `combined` maps to the page's
    /// device pixels.
    ///
    /// `None` when an entry is not finite or does not fit once quantised —
    /// a 2x2 past `i32::MAX` steps, an origin outside `i32` — which leaves the
    /// glyph to the path route. `floor` and `round` are correctly rounded by
    /// IEEE 754, and an origin's fraction `e - floor(e)` is exact, so the
    /// placement is the same on every target (ruling 4).
    pub(crate) fn of(combined: &Matrix) -> Option<Placement> {
        let step = |value: f64| {
            let steps = (value * MATRIX_STEPS).round();
            (steps.is_finite() && steps.abs() <= f64::from(i32::MAX)).then_some(steps as i32)
        };
        let phase = |value: f64| {
            if !value.is_finite() {
                return None;
            }
            let whole = value.floor();
            let steps = ((value - whole) * f64::from(PHASES)).round();
            // A fraction that rounds up to a whole pixel is the next pixel's
            // phase 0, so the sixteen phases are the only sixteen.
            let (whole, steps) = if steps >= f64::from(PHASES) {
                (whole + 1.0, 0.0)
            } else {
                (whole, steps)
            };
            (whole.abs() <= f64::from(i32::MAX)).then_some((whole as i32, steps as u8))
        };
        let (left, x) = phase(combined.e)?;
        let (top, y) = phase(combined.f)?;
        Some(Placement {
            matrix: [
                step(combined.a)?,
                step(combined.b)?,
                step(combined.c)?,
                step(combined.d)?,
            ],
            phase: [x, y],
            origin: [left, top],
            fitted: false,
        })
    }

    /// Whether a glyph under this placement is asked for at its size
    /// (`docs/design/hinting.md`, "When a glyph is hinted"): its quantised
    /// 2x2 axis-aligned and unstretched — `b` and `c` zero, `a` above zero
    /// and `d` equal to `a` or to its negation — and `a` from 1 to 1 024
    /// pixels an em. Read at the steps the placement keeps, so a tile and the
    /// page under it decide alike.
    pub(crate) fn fits(&self) -> bool {
        let [a, b, c, d] = self.matrix;
        b == 0 && c == 0 && (d == a || d == -a) && (LEAST_FITTED..=MOST_FITTED).contains(&a)
    }

    /// The pixels per em a glyph that [`Placement::fits`] is asked for at, in
    /// 26.6: `a` times 64 of the 256 steps a pixel an em, rounded to the
    /// nearest unit, a half up.
    pub(crate) fn ppem(&self) -> i32 {
        (self.matrix[0] + 2) >> 2
    }

    /// The placement of the outline a glyph's source fitted at its size,
    /// whose em square `combined` maps to the page's device pixels: the same
    /// 2x2, so the same darkening and the same size, at phase 0, standing on
    /// the pixel its origin rounds to, `floor(e + 1/2)` and `floor(f + 1/2)`
    /// (`docs/design/hinting.md`, "Placement"). `None` for an origin outside
    /// `i32`. `floor` is correctly rounded and `e + 1/2` is the sum
    /// [`Placement::of`] reads the same `e` by, so a tile, whose base is the
    /// page's, rounds alike (ruling 5).
    pub(crate) fn fitted(&self, combined: &Matrix) -> Option<Placement> {
        let whole = |value: f64| {
            let rounded = (value + 0.5).floor();
            (rounded.is_finite() && rounded.abs() <= f64::from(i32::MAX)).then_some(rounded as i32)
        };
        Some(Placement {
            matrix: self.matrix,
            phase: [0, 0],
            origin: [whole(combined.e)?, whole(combined.f)?],
            fitted: true,
        })
    }

    /// The amounts stem darkening moves the outline by under this placement
    /// ([`darkening`]): a function of the quantised 2x2 a mask is rasterised
    /// under and keyed by, so the key names the darkened shape, fitted or
    /// not.
    pub(crate) fn darkening(&self) -> (f64, f64) {
        let [a, b, c, d] = self.matrix.map(|steps| f64::from(steps) / MATRIX_STEPS);
        darkening(a, b, c, d)
    }

    /// Whether stem darkening changes this placement's outline at all: a
    /// glyph of 24 pixels an em or more is not darkened, and its mask is the
    /// undarkened one.
    pub(crate) fn darkens(&self) -> bool {
        self.darkening() != (0.0, 0.0)
    }

    /// The transform a mask is rasterised under: the quantised 2x2 and the
    /// phase, with the origin's whole pixel taken off. Every entry is a
    /// dyadic fraction a few bits long, so each is the number it names. A
    /// fitted outline is in device pixels already, `y` up, so it takes the
    /// 2x2's signs alone: its `y` runs down the page where `d` is negative.
    fn local(&self) -> Matrix {
        if self.fitted {
            let d = if self.matrix[3] < 0 { -1.0 } else { 1.0 };
            return Matrix {
                a: 1.0,
                b: 0.0,
                c: 0.0,
                d,
                e: 0.0,
                f: 0.0,
            };
        }
        let entry = |steps: i32| f64::from(steps) / MATRIX_STEPS;
        let phase = |steps: u8| f64::from(steps) / f64::from(PHASES);
        Matrix {
            a: entry(self.matrix[0]),
            b: entry(self.matrix[1]),
            c: entry(self.matrix[2]),
            d: entry(self.matrix[3]),
            e: phase(self.phase[0]),
            f: phase(self.phase[1]),
        }
    }
}

/// A glyph's coverage, rasterised in its own frame: the mask's pixel (0, 0)
/// is the page-frame pixel at [`Placement::origin`].
///
/// Filled non-zero, as 9.3.6 fills a glyph, its coverage taken through the
/// text contrast curve `contrast` where there is one ([`contrast_table`]),
/// and kept at `bits` of coverage as the path route's `coverage` keeps a
/// glyph, before any clip multiplies into it: 8 anti-aliased, 1 to 7
/// quantised, 0 whole or empty by `edge`. The curve comes before the level,
/// so the level quantises the shaped coverage, and a rule that reads the
/// shape rather than its coverage is not reached by it.
/// With `darken`, the outline is first moved outward by the placement's
/// stem darkening amounts ([`Placement::darkening`]) in the mask's frame.
/// At 0 bits, a fitted glyph whose programs chose the scan converter's rules
/// (`scan`) is made whole or empty by them rather than by `edge`
/// ([`fill_scan_converted`]), read in the mask's frame, which a whole pixel
/// takes to the page's.
/// `None` when the mask would hold more than [`MAX_GLYPH_MASK_PIXELS`] or
/// stand outside `i32`, which leaves the glyph to the path route; a function
/// of the outline, the placement and `darken` alone, so a tile and the page
/// under it take the same route.
#[allow(
    clippy::too_many_arguments,
    reason = "each is a key field the mask is a function of"
)]
pub(crate) fn rasterise(
    outline: &Outline,
    placement: &Placement,
    tolerance: f64,
    bits: u8,
    edge: HardEdge,
    contrast: Option<&[u8; 256]>,
    darken: bool,
    scan: Option<ScanRules>,
    stop: Option<&dyn Fn() -> bool>,
) -> Option<Mask> {
    let (path, region) = local_shape(outline, placement, darken)?;
    let Some((left, top, width, height)) = region else {
        return Some(Mask::empty(0, 0, 0, 0));
    };
    let mut mask = if let Some(rules) = scan.filter(|_| bits == 0) {
        fill_scan_converted(
            &path,
            FillRule::NonZero,
            left,
            top,
            width,
            height,
            tolerance,
            stop,
            rules,
        )
    } else if bits == 0 && edge != HardEdge::Half {
        fill_hard(
            &path,
            FillRule::NonZero,
            left,
            top,
            width,
            height,
            tolerance,
            stop,
            edge,
        )
    } else {
        let mut mask = fill(
            &path,
            FillRule::NonZero,
            left,
            top,
            width,
            height,
            tolerance,
            stop,
        );
        if let Some(table) = contrast {
            for coverage in &mut mask.data {
                *coverage = table[usize::from(*coverage)];
            }
        }
        mask
    };
    mask.quantise(bits);
    Some(mask)
}

/// A glyph's coverage a stripe at a time (`docs/design/lcd-text.md`),
/// rasterised in its own frame as [`rasterise`] rasterises its grey mask —
/// the same outline under the same placement, over the same pixels, filled
/// non-zero at `tolerance` — by [`fill_stripes`], whose stripes are the path
/// mapped three times across and filtered into three coverages a pixel in
/// `order`. The slack round the outline's bounds holds the pixel either side
/// the filter reaches into.
///
/// **The placed mask is the page's stripes.** Its pixel (0, 0) is placed at
/// a whole pixel of the page's frame, which is three whole stripes, so its
/// stripes are the page's moved by a multiple of three, and the filter, a
/// convolution, commutes with that move. `None` where [`rasterise`] would
/// decline the glyph, which leaves it to the path route in stripes, so the
/// route is the grey glyph's. Each of a pixel's three coverages goes through
/// the text contrast curve `contrast` where there is one, as a grey glyph's
/// one does, and `darken` darkens its outline as it does a grey glyph's.
pub(crate) fn rasterise_stripes(
    outline: &Outline,
    placement: &Placement,
    tolerance: f64,
    order: SubpixelOrder,
    contrast: Option<&[u8; 256]>,
    darken: bool,
    stop: Option<&dyn Fn() -> bool>,
) -> Option<StripeMask> {
    let (path, region) = local_shape(outline, placement, darken)?;
    let Some((left, top, width, height)) = region else {
        return Some(StripeMask::empty(0, 0, 0, 0));
    };
    let mut stripes = fill_stripes(
        &path,
        FillRule::NonZero,
        left,
        top,
        width,
        height,
        tolerance,
        order,
        stop,
    );
    if let Some(table) = contrast {
        contrast_stripes(&mut stripes, table);
    }
    Some(stripes)
}

/// Each of a stripe mask's coverages taken through the text contrast curve
/// `table`.
pub(crate) fn contrast_stripes(stripes: &mut StripeMask, table: &[u8; 256]) {
    for pixel in &mut stripes.data {
        for coverage in pixel.iter_mut() {
            *coverage = table[usize::from(*coverage)];
        }
    }
}

/// The pixels a glyph's mask covers in its own frame, as `(left, top, width,
/// height)`.
type Region = (i32, i32, u32, u32);

/// A glyph's outline in its own frame — under [`Placement::local`], the
/// origin's whole pixel taken off, and with `darken` moved outward by the
/// placement's stem darkening amounts there, which differs from the page's
/// frame by a whole pixel and a phase alone — and the pixels its mask covers
/// there: the outline's bounds rounded out with [`SLACK`] on every side, or
/// `None` for an outline with no points. `None` for the whole where the mask
/// would hold more than [`MAX_GLYPH_MASK_PIXELS`] or stand outside `i32`.
fn local_shape(
    outline: &Outline,
    placement: &Placement,
    darken: bool,
) -> Option<(Path, Option<Region>)> {
    let local = placement.local();
    let mut path = Path::new();
    for segment in &outline.segments {
        match *segment {
            Segment::MoveTo { x, y } => {
                let (x, y) = local.apply(x, y);
                path.move_to(x, y);
            }
            Segment::LineTo { x, y } => {
                let (x, y) = local.apply(x, y);
                path.line_to(x, y);
            }
            Segment::QuadTo { cx, cy, x, y } => {
                let (cx, cy) = local.apply(cx, cy);
                let (x, y) = local.apply(x, y);
                path.quad_to(cx, cy, x, y);
            }
            Segment::CurveTo {
                c1x,
                c1y,
                c2x,
                c2y,
                x,
                y,
            } => {
                let (c1x, c1y) = local.apply(c1x, c1y);
                let (c2x, c2y) = local.apply(c2x, c2y);
                let (x, y) = local.apply(x, y);
                path.curve_to(c1x, c1y, c2x, c2y, x, y);
            }
            Segment::Close => path.close(),
        }
    }
    if darken {
        let (horizontal, vertical) = placement.darkening();
        path = path.offset(horizontal, vertical);
    }
    let Some((x0, y0, x1, y1)) = path.bounds() else {
        return Some((path, None));
    };
    // Saturating, because a point a hostile font puts at 1e300 saturates to
    // `i64::MAX` and the slack has to be added past it without wrapping.
    let left = (x0.floor() as i64).saturating_sub(SLACK);
    let top = (y0.floor() as i64).saturating_sub(SLACK);
    let right = (x1.ceil() as i64).saturating_add(SLACK);
    let bottom = (y1.ceil() as i64).saturating_add(SLACK);
    let width = right.saturating_sub(left);
    let height = bottom.saturating_sub(top);
    let pixels = u64::try_from(width)
        .ok()?
        .checked_mul(u64::try_from(height).ok()?)?;
    if pixels > MAX_GLYPH_MASK_PIXELS {
        return None;
    }
    let left = i32::try_from(left).ok()?;
    let top = i32::try_from(top).ok()?;
    // Both are at most `MAX_GLYPH_MASK_PIXELS`, so both fit.
    let width = u32::try_from(width).ok()?;
    let height = u32::try_from(height).ok()?;
    Some((path, Some((left, top, width, height))))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(e: f64, f: f64) -> Matrix {
        Matrix {
            a: 12.5,
            b: 0.0,
            c: 0.0,
            d: -12.5,
            e,
            f,
        }
    }

    #[test]
    fn an_origin_is_its_whole_pixel_and_the_nearest_sixteenth() {
        let placement = Placement::of(&at(10.3, 20.6)).expect("a placement");
        assert_eq!(placement.origin, [10, 20]);
        assert_eq!(
            placement.phase,
            [5, 10],
            "0.3 is 4.8 sixteenths and 0.6 is 9.6, to the nearest"
        );
        assert_eq!(placement.matrix, [3200, 0, 0, -3200]);
    }

    #[test]
    fn each_sixteenth_of_a_pixel_is_its_own_phase() {
        for k in 0..16u8 {
            let fraction = f64::from(k) / 16.0;
            let placement = Placement::of(&at(5.0 + fraction, -3.0 + fraction)).expect("placed");
            assert_eq!(placement.origin, [5, -3], "sixteenth {k}");
            assert_eq!(placement.phase, [k, k], "sixteenth {k}");
            // Just short of the midpoint to the next sixteenth stays here.
            let near = fraction + 1.0 / 32.0 - 1.0 / 1024.0;
            let placement = Placement::of(&at(5.0 + near, 0.0)).expect("placed");
            assert_eq!(placement.phase[0], k, "below the midpoint after {k}");
        }
    }

    #[test]
    fn a_fraction_that_rounds_up_is_the_next_pixels_first_phase() {
        // 10.98 is 10 and 0.98, -0.02 is -1 and 0.98: both fractions are
        // 15.68 sixteenths, which round to sixteen, the next pixel.
        let placement = Placement::of(&at(10.98, -0.02)).expect("a placement");
        assert_eq!(placement.origin, [11, 0]);
        assert_eq!(placement.phase, [0, 0]);
        // And -0.98 is -1 and 0.02, 0.32 of a sixteenth, which rounds down
        // to phase 0.
        let placement = Placement::of(&at(3.0, -0.98)).expect("a placement");
        assert_eq!(placement.origin, [3, -1]);
        assert_eq!(placement.phase, [0, 0]);
    }

    #[test]
    fn a_whole_pixel_origin_has_phase_zero_on_both_axes() {
        let placement = Placement::of(&at(-7.0, 33.0)).expect("a placement");
        assert_eq!(placement.origin, [-7, 33]);
        assert_eq!(placement.phase, [0, 0]);
    }

    #[test]
    fn a_transform_that_is_not_finite_or_does_not_fit_has_no_placement() {
        assert_eq!(Placement::of(&at(f64::NAN, 0.0)), None);
        assert_eq!(Placement::of(&at(1e12, 0.0)), None);
        let mut huge = at(0.0, 0.0);
        huge.a = 1e10;
        assert_eq!(Placement::of(&huge), None);
    }

    #[test]
    fn two_matrices_an_ulp_apart_quantise_alike() {
        let mut nudged = at(4.0, 4.0);
        nudged.a = f64::from_bits(12.5f64.to_bits() + 1);
        assert_eq!(Placement::of(&nudged), Placement::of(&at(4.0, 4.0)));
    }

    /// The em-to-device 2x2 `[a, b, c, d]` at origin `(10.3, 20.6)`.
    fn turned([a, b, c, d]: [f64; 4]) -> Matrix {
        Matrix {
            a,
            b,
            c,
            d,
            e: 10.3,
            f: 20.6,
        }
    }

    /// **A glyph is fitted only upright or upside down, unstretched, at 1 to
    /// 1 024 pixels an em** (`docs/design/hinting.md`, "When a glyph is
    /// hinted"), as its quantised 2x2 reads: `b` and `c` zero, `a` above zero
    /// and `d` equal to `a` or its negation. A turn, a slant, a mirror left
    /// to right, a horizontal scaling and a size outside the range are not;
    /// nor is a 2x2 within a step of one of them that quantises to it, while
    /// one that quantises upright is.
    #[test]
    fn a_glyph_is_fitted_only_axis_aligned_and_unstretched() {
        let fits = |matrix: [f64; 4]| Placement::of(&turned(matrix)).expect("a placement").fits();
        assert!(fits([12.0, 0.0, 0.0, -12.0]), "upright on the page");
        assert!(fits([12.0, 0.0, 0.0, 12.0]), "upside down");
        assert!(fits([1.0, 0.0, 0.0, -1.0]), "one pixel an em");
        assert!(fits([1024.0, 0.0, 0.0, -1024.0]), "1 024 pixels an em");
        assert!(
            fits([12.0, 1.0 / 1024.0, 0.0, -12.0]),
            "a slant under half a step quantises upright"
        );
        for (matrix, what) in [
            ([0.0, 12.0, 12.0, 0.0], "a quarter turn"),
            ([9.6, 7.2, 7.2, -9.6], "a tilt"),
            ([-12.0, 0.0, 0.0, -12.0], "mirrored left to right"),
            ([-12.0, 0.0, 0.0, 12.0], "half a turn"),
            ([12.0, 0.0, 3.6, -12.0], "a slant"),
            ([9.6, 0.0, 0.0, -12.0], "a horizontal scaling"),
            ([12.0, 0.0, 0.0, -12.0 - 1.0 / 256.0], "stretched by a step"),
            (
                [255.0 / 256.0, 0.0, 0.0, -255.0 / 256.0],
                "below a pixel an em",
            ),
            (
                [1024.0 + 1.0 / 256.0, 0.0, 0.0, -1024.0 - 1.0 / 256.0],
                "past 1 024",
            ),
        ] {
            assert!(!fits(matrix), "{what} is drawn from its em outline");
        }
    }

    /// **A fitted glyph's size and placement** (`docs/design/hinting.md`,
    /// "The per-size request" and "Placement"): its pixels per em are `a`
    /// in 26.6, a half step rounding up; its points the square root of its
    /// transform's determinant in 26.6; and its fitted outline stands at
    /// phase 0 on the pixel its origin rounds to, `floor(e + 1/2)`, keeping
    /// the 2x2 and so the darkening amount.
    #[test]
    fn a_fitted_glyph_stands_on_the_pixel_its_origin_rounds_to() {
        let placement = Placement::of(&turned([12.0, 0.0, 0.0, -12.0])).expect("placed");
        assert_eq!(placement.ppem(), 12 * 64);
        for (a, ppem) in [
            (12.5, 800),
            (12.0 + 1.0 / 256.0, 768),
            (12.0 + 2.0 / 256.0, 769),
            (12.0 + 3.0 / 256.0, 769),
        ] {
            let placement = Placement::of(&turned([a, 0.0, 0.0, -a])).expect("placed");
            assert_eq!(placement.ppem(), ppem, "a = {a}");
        }
        for (transform, points) in [
            ([12.0, 0.0, 0.0, 12.0], 768),
            ([0.0, 12.0, -12.0, 0.0], 768),
            ([9.0, 0.0, 0.0, 16.0], 768),
            ([10.25, 0.0, 0.0, 10.25], 656),
        ] {
            assert_eq!(em_points(&turned(transform)), Some(points), "{transform:?}");
        }
        assert_eq!(em_points(&turned([f64::NAN, 0.0, 0.0, 1.0])), None);
        assert_eq!(em_points(&turned([1e300, 0.0, 0.0, 1e300])), None);

        for (e, f, origin) in [
            (10.3, 20.6, [10, 21]),
            (10.5, -0.5, [11, 0]),
            (-3.5, 7.49, [-3, 7]),
            (0.0, 1e-9, [0, 0]),
        ] {
            let combined = Matrix {
                e,
                f,
                ..turned([12.0, 0.0, 0.0, -12.0])
            };
            let placement = Placement::of(&combined).expect("placed");
            let fitted = placement.fitted(&combined).expect("fitted");
            assert_eq!(fitted.origin, origin, "({e}, {f})");
            assert_eq!(fitted.phase, [0, 0]);
            assert_eq!(fitted.matrix, placement.matrix);
            assert!(fitted.fitted && !placement.fitted);
            assert_eq!(fitted.darkening(), placement.darkening());
        }
        let far = Matrix {
            e: 1e12,
            ..turned([12.0, 0.0, 0.0, -12.0])
        };
        let placement = Placement {
            origin: [0, 0],
            ..Placement::of(&turned([12.0, 0.0, 0.0, -12.0])).expect("placed")
        };
        assert_eq!(placement.fitted(&far), None, "an origin past i32");
    }

    /// **A fitted outline is placed by the 2x2's signs alone**: in pixels
    /// about the origin with `y` up, its mask is the outline itself with `y`
    /// turned down the page where `d` is negative and kept where it is
    /// positive — the em square of 12.5 pixels a side drawn as a fitted
    /// outline 12 pixels a side, unscaled.
    #[test]
    fn a_fitted_outline_is_placed_by_the_signs_alone() {
        let fitted_square = Outline {
            segments: vec![
                Segment::MoveTo { x: 0.0, y: 0.0 },
                Segment::LineTo { x: 12.0, y: 0.0 },
                Segment::LineTo { x: 12.0, y: 12.0 },
                Segment::LineTo { x: 0.0, y: 12.0 },
                Segment::Close,
            ],
        };
        for (d, rows) in [(-12.5, -12..0), (12.5, 0..12)] {
            let combined = Matrix {
                d,
                ..at(10.3, 20.6)
            };
            let placement = Placement::of(&combined).expect("placed");
            let fitted = placement.fitted(&combined).expect("fitted");
            let mask = rasterise(
                &fitted_square,
                &fitted,
                0.2,
                8,
                HardEdge::Half,
                None,
                false,
                None,
                None,
            )
            .expect("a mask");
            for y in mask.y0..mask.y0 + mask.height as i32 {
                for x in mask.x0..mask.x0 + mask.width as i32 {
                    let inside = (0..12).contains(&x) && rows.contains(&y);
                    assert_eq!(
                        mask.at(x, y),
                        if inside { 255 } else { 0 },
                        "d = {d}: ({x}, {y})"
                    );
                }
            }
        }
    }

    /// A square of one em, whose mask at a scale of 12.5 is 12.5 pixels a
    /// side plus the slack.
    fn square() -> Outline {
        Outline {
            segments: vec![
                Segment::MoveTo { x: 0.0, y: 0.0 },
                Segment::LineTo { x: 1.0, y: 0.0 },
                Segment::LineTo { x: 1.0, y: 1.0 },
                Segment::LineTo { x: 0.0, y: 1.0 },
                Segment::Close,
            ],
        }
    }

    #[test]
    fn a_mask_too_large_for_the_route_is_declined() {
        let mut big = at(0.0, 0.0);
        big.a = 400.0;
        big.d = -400.0;
        let placement = Placement::of(&big).expect("a placement");
        assert!(
            rasterise(
                &square(),
                &placement,
                0.2,
                8,
                HardEdge::Half,
                None,
                false,
                None,
                None
            )
            .is_none(),
            "a 400-pixel square is past the bound and keeps the path route"
        );
        let placement = Placement::of(&at(0.0, 0.0)).expect("a placement");
        let mask = rasterise(
            &square(),
            &placement,
            0.2,
            8,
            HardEdge::Half,
            None,
            false,
            None,
            None,
        )
        .expect("a mask");
        assert_eq!((mask.width, mask.height), (15, 15));
    }

    #[test]
    fn hardening_leaves_every_pixel_whole_or_empty() {
        let placement = Placement::of(&at(0.25, 0.5)).expect("a placement");
        let mask = rasterise(
            &square(),
            &placement,
            0.2,
            0,
            HardEdge::Half,
            None,
            false,
            None,
            None,
        )
        .expect("a mask");
        assert!(mask.data.iter().all(|v| *v == 0 || *v == 255));
        assert!(mask.data.contains(&255));
    }

    /// **A glyph's mask keeps its level and its rule** (RC-11.5): at every
    /// level from 1 to 8 it is the 8-bit mask quantised, at 0 under `Half` the
    /// 8-bit mask hardened, and at 0 under `Centre` and `AnyPart` the square
    /// filled by that rule over the same pixels — each whole or empty, the
    /// any-part mask holding every pixel the centre one does.
    #[test]
    fn a_glyph_mask_keeps_its_level_and_its_rule() {
        let placement = Placement::of(&at(0.25, 0.5)).expect("a placement");
        let soft = rasterise(
            &square(),
            &placement,
            0.2,
            8,
            HardEdge::Half,
            None,
            false,
            None,
            None,
        )
        .expect("a mask");
        assert!(soft.data.iter().any(|v| *v != 0 && *v != 255));
        for bits in 0..=8u8 {
            let mut want = soft.clone();
            want.quantise(bits);
            let got = rasterise(
                &square(),
                &placement,
                0.2,
                bits,
                HardEdge::Half,
                None,
                false,
                None,
                None,
            )
            .expect("a mask");
            assert_eq!(got.data, want.data, "{bits} bits");
            for edge in [HardEdge::Centre, HardEdge::AnyPart] {
                if bits != 0 {
                    let read = rasterise(
                        &square(),
                        &placement,
                        0.2,
                        bits,
                        edge,
                        None,
                        false,
                        None,
                        None,
                    )
                    .expect("a mask");
                    assert_eq!(read.data, want.data, "{bits} bits: {edge:?} is not read");
                }
            }
        }
        let centred = rasterise(
            &square(),
            &placement,
            0.2,
            0,
            HardEdge::Centre,
            None,
            false,
            None,
            None,
        )
        .expect("a mask");
        let touched = rasterise(
            &square(),
            &placement,
            0.2,
            0,
            HardEdge::AnyPart,
            None,
            false,
            None,
            None,
        )
        .expect("a mask");
        for (edge, mask) in [(HardEdge::Centre, &centred), (HardEdge::AnyPart, &touched)] {
            assert_eq!(
                (mask.x0, mask.y0, mask.width, mask.height),
                (soft.x0, soft.y0, soft.width, soft.height)
            );
            assert!(mask.data.iter().all(|v| *v == 0 || *v == 255), "{edge:?}");
            assert!(mask.data.contains(&255), "{edge:?}");
        }
        for (c, t) in centred.data.iter().zip(&touched.data) {
            assert!(*c == 0 || *t == 255, "a centre held is a pixel met");
        }
        assert_ne!(
            centred.data, touched.data,
            "the square's rim parts the two rules"
        );
    }

    /// **The darkening amount is the design's table** (FT-04a.3): an upright
    /// glyph of `p` pixels an em takes `clamp(24 − p, 0, 16) / 64` of a pixel
    /// across and half that down, exactly, mirrored or not; below 8 it holds
    /// at 8's, from 24 up it is none, and a size between two rows lies
    /// between them. A 2x2 whose size is not a number, or not finite, takes
    /// none.
    #[test]
    fn the_darkening_amount_is_the_design_s_table() {
        let rows = [
            (1.0, 16.0 / 64.0, 8.0 / 64.0),
            (8.0, 16.0 / 64.0, 8.0 / 64.0),
            (9.0, 15.0 / 64.0, 15.0 / 128.0),
            (10.0, 14.0 / 64.0, 7.0 / 64.0),
            (11.0, 13.0 / 64.0, 13.0 / 128.0),
            (12.0, 12.0 / 64.0, 6.0 / 64.0),
            (13.0, 11.0 / 64.0, 11.0 / 128.0),
            (14.0, 10.0 / 64.0, 5.0 / 64.0),
            (15.0, 9.0 / 64.0, 9.0 / 128.0),
            (16.0, 8.0 / 64.0, 4.0 / 64.0),
            (20.0, 4.0 / 64.0, 2.0 / 64.0),
            (24.0, 0.0, 0.0),
            (100.0, 0.0, 0.0),
        ];
        for (ppem, across, down) in rows {
            let want = (across, down);
            assert_eq!(darkening(ppem, 0.0, 0.0, -ppem), want, "{ppem} an em");
            assert_eq!(darkening(-ppem, 0.0, 0.0, ppem), want, "{ppem}, mirrored");
            assert_eq!(darkening(ppem, 0.0, 0.0, ppem), want, "{ppem}, y up");
        }
        let (across, down) = darkening(12.5, 0.0, 0.0, -12.5);
        assert_eq!((across, down), (11.5 / 64.0, 11.5 / 128.0));
        assert!(11.0 / 64.0 < across && across < 12.0 / 64.0);
        for odd in [
            [f64::NAN, 0.0, 0.0, 1.0],
            [f64::INFINITY, 0.0, 0.0, 1.0],
            [1e200, 0.0, 0.0, 1e200],
            [1e200, 1e200, 1e200, 1e200],
            [0.0, 0.0, 0.0, 0.0],
        ] {
            let [a, b, c, d] = odd;
            let want = if a == 0.0 {
                (16.0 / 64.0, 16.0 / 64.0 / 2.0)
            } else {
                (0.0, 0.0)
            };
            assert_eq!(darkening(a, b, c, d), want, "{odd:?}");
        }
    }

    /// **Which axis takes which amount** (FT-04a.3): a quarter turn takes
    /// across on `y`, where its own vertical stems lie, and down on `x`;
    /// a skew, or a turn of any other angle, takes down on both.
    #[test]
    fn a_quarter_turn_swaps_the_axes_and_any_other_angle_takes_down_on_both() {
        let (across, down) = (12.0 / 64.0, 6.0 / 64.0);
        assert_eq!(darkening(0.0, 12.0, 12.0, 0.0), (down, across));
        assert_eq!(darkening(0.0, -12.0, 12.0, 0.0), (down, across));
        assert_eq!(darkening(12.0, 0.0, 3.0, -12.0), (down, down), "a skew");
        let leg = 6.0 * 2f64.sqrt();
        let (horizontal, vertical) = darkening(leg, leg, -leg, leg);
        assert_eq!(horizontal, vertical, "an eighth of a turn");
        assert!((horizontal - down).abs() < 1e-12, "{horizontal}");
    }

    /// **A darkened mask is its outline moved out by the amount**
    /// (FT-04a.3): the em square at 12.5 pixels an em, darkened, is wider
    /// across its middle row by twice across, within the 1/64 pixel the
    /// grid allows a vertical edge pair, and taller down its middle column by
    /// twice down, within the 9/128 it allows a horizontal pair
    /// (`docs/design/hinting.md`); the plain mask is the square's own width
    /// and height. At 24 pixels an em the darkened mask is the plain one,
    /// byte for byte, and the placement says it does not darken.
    #[test]
    fn a_darkened_mask_is_its_outline_moved_out_by_the_amount() {
        let across_row = |mask: &Mask, y: i32| {
            let row = usize::try_from(y - mask.y0).expect("a row of the mask");
            let width = usize::try_from(mask.width).expect("a width");
            let sum: u32 = mask.data[row * width..(row + 1) * width]
                .iter()
                .map(|v| u32::from(*v))
                .sum();
            f64::from(sum) / 255.0
        };
        let down_column = |mask: &Mask, x: i32| {
            let column = usize::try_from(x - mask.x0).expect("a column of the mask");
            let width = usize::try_from(mask.width).expect("a width");
            let sum: u32 = mask
                .data
                .iter()
                .skip(column)
                .step_by(width)
                .map(|v| u32::from(*v))
                .sum();
            f64::from(sum) / 255.0
        };
        let placement = Placement::of(&at(0.0, 0.0)).expect("a placement");
        assert!(placement.darkens());
        let (across, down) = placement.darkening();
        assert_eq!((across, down), (11.5 / 64.0, 11.5 / 128.0));
        let mask = |darken| {
            rasterise(
                &square(),
                &placement,
                0.2,
                8,
                HardEdge::Half,
                None,
                darken,
                None,
                None,
            )
            .expect("a mask")
        };
        let (plain, dark) = (mask(false), mask(true));
        // The square stands over x 0 to 12.5 and y -12.5 to 0; row -7 and
        // column 6 are inside it, clear of its edges.
        for (got, want, within, what) in [
            (across_row(&plain, -7), 12.5, 1.0 / 64.0, "plain width"),
            (down_column(&plain, 6), 12.5, 9.0 / 128.0, "plain height"),
            (
                across_row(&dark, -7),
                12.5 + 2.0 * across,
                1.0 / 64.0,
                "darkened width",
            ),
            (
                down_column(&dark, 6),
                12.5 + 2.0 * down,
                9.0 / 128.0,
                "darkened height",
            ),
        ] {
            assert!((got - want).abs() <= within, "{what}: {got} against {want}");
        }

        let mut large = at(0.0, 0.0);
        large.a = 24.0;
        large.d = -24.0;
        let placement = Placement::of(&large).expect("a placement");
        assert!(!placement.darkens());
        let shape = |mask: Mask| (mask.x0, mask.y0, mask.width, mask.height, mask.data);
        let plain = rasterise(
            &square(),
            &placement,
            0.2,
            8,
            HardEdge::Half,
            None,
            false,
            None,
            None,
        );
        let dark = rasterise(
            &square(),
            &placement,
            0.2,
            8,
            HardEdge::Half,
            None,
            true,
            None,
            None,
        );
        assert_eq!(
            dark.map(shape),
            plain.map(shape),
            "24 pixels an em is not darkened"
        );
    }

    /// **The contrast curve is the design's formula** (RC-10.5): at every
    /// level, each of the 256 coverages is `c + (L·c·(255 − c) + 1020) /
    /// 2040`, computed here in `u64`; level 0 is the identity, every level
    /// keeps the ends, never decreases from one coverage to the next and
    /// never lightens; a half-covered 128 is 144, 160, 176 and 192 at levels
    /// 2, 4, 6 and 8; and a level above 8 reads as 8.
    #[test]
    fn the_contrast_curve_is_the_design_s_formula() {
        for level in 0..=MAX_CONTRAST {
            let table = contrast_table(level);
            for c in 0..=255u64 {
                let want = c + (u64::from(level) * c * (255 - c) + 1020) / 2040;
                assert_eq!(u64::from(table[c as usize]), want, "level {level}, {c}");
            }
            assert_eq!((table[0], table[255]), (0, 255), "level {level}");
            assert!(
                table.windows(2).all(|pair| pair[0] <= pair[1]),
                "level {level}"
            );
            assert!(
                (0..=255u8).all(|c| table[usize::from(c)] >= c),
                "level {level}"
            );
        }
        assert_eq!(contrast_table(0), core::array::from_fn(|c| c as u8));
        let halves: Vec<u8> = [2, 4, 6, 8]
            .map(|level| contrast_table(level)[128])
            .to_vec();
        assert_eq!(halves, [144, 160, 176, 192]);
        assert_eq!(contrast_table(9), contrast_table(8));
    }

    /// **The curve at sixteen bits tops out at the byte curve** (RC-10.5,
    /// `docs/design/sixteen-bit.md`): at every level and every 16-bit
    /// coverage, its top byte is the byte curve's of the coverage's top
    /// byte, it is the formula over `0..=65 535` wherever that falls inside
    /// the byte's interval, and the ends stay where they are.
    #[test]
    fn the_contrast_curve_at_sixteen_bits_tops_out_at_the_byte_curve() {
        for level in 0..=MAX_CONTRAST {
            let table = contrast_table(level);
            for c in 0..=u16::MAX {
                let got = contrast_wide(level, &table, c);
                let byte = table[usize::from(c >> 8)];
                assert_eq!((got >> 8) as u8, byte, "level {level}, {c}");
                let c64 = u64::from(c);
                let formula =
                    c64 + (u64::from(level) * c64 * (65_535 - c64) + 4 * 65_535) / (8 * 65_535);
                let low = 256 * u64::from(byte);
                if (low..=low + 255).contains(&formula) {
                    assert_eq!(u64::from(got), formula, "level {level}, {c}");
                }
            }
            assert_eq!(contrast_wide(level, &table, 0), 0);
            assert_eq!(contrast_wide(level, &table, u16::MAX), u16::MAX);
        }
        let identity = contrast_table(0);
        assert!((0..=u16::MAX).all(|c| contrast_wide(0, &identity, c) == c));
    }
}
