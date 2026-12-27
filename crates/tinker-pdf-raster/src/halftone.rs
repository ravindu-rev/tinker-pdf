//! Screening a grey plane to one bit a pixel (`docs/design/output-pixel-models.md`,
//! "1-bit monochrome"): by a threshold array tiled over device space from an
//! origin ([`Cell`], [`screen`], and [`screen_each`] for a cell chosen pixel
//! by pixel), and by Floyd–Steinberg error diffusion fed a page a strip at a
//! time ([`Diffusion`]).
//!
//! A grey plane is bytes, a pixel each, 0 black and 255 white; the bits are
//! packed rows from the top, in each pixels from the left, the most
//! significant bit first, a set bit black and a clear one white, and the bits
//! past the width in a row's last byte clear. Everything is integers (ruling
//! 4), and nothing here knows a PDF (ruling 8): the default screen is a
//! dispersed-dot matrix, and a document's halftone becomes a [`Cell`] in its
//! caller — 8- or 16-bit thresholds in one rectangle, in two, or in the two
//! squares an angled cell is cut into.

/// A screen: thresholds tiled over device space from an origin.
///
/// A cell is one rectangle of thresholds ([`Cell::new`]) or two, the
/// second's first row right under the first's last row and starting in its
/// column ([`Cell::two_rectangles`]; [`Cell::two_squares`], the two squares
/// an angled cell is cut into), its first threshold at device pixel
/// `origin`. Two rectangles, `w × h` above `w₂ × h₂`, tile device space by
/// the lattice of `(w, −h₂)` and `(w₂, h)`: the copy one step along either
/// fills the notch the narrower rectangle leaves beside the wider, and the
/// two cover a period, `w·h + w₂·h₂` pixels, once.
///
/// Every shape is held one way, as a *brick*: `band` rows of `period`
/// thresholds, the threshold at device pixel `(x, y)` the brick's at row `r`
/// and column `(x − ox − q × shift) mod period`, where `y − oy = q × band + r`
/// and `0 ≤ r < band` — each band of rows the band above moved `shift` pixels
/// right. A rectangle is a brick of its own rows with no shift; two are a
/// brick of `gcd(h, h₂)` rows of `(w·h + w₂·h₂) / gcd(h, h₂)` thresholds,
/// `shift` the `x` of the lattice's vector whose `y` is the band, taken mod
/// the period. So the threshold is a function of the device pixel alone, a
/// few integer divisions away, and a tile reads the page's (ruling 5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    /// The thresholds a row of the brick holds, which repeat along a device
    /// row.
    period: u32,
    /// The brick's rows.
    band: u32,
    /// How far right of the band above a band's thresholds stand, below
    /// `period`.
    shift: u32,
    /// The brick, row by row, `period` a row: sixteen-bit thresholds, an
    /// 8-bit one widened by 257, none 0 (a threshold of 0 reads as 1, 10.6.4).
    thresholds: Vec<u16>,
    origin: (i32, i32),
}

/// The side of the default screen's matrix.
const DEFAULT_SIDE: u32 = 16;

/// The most pixels a spot-function cell may hold ([`Cell::spot`]).
pub const MAX_SPOT_PIXELS: u64 = 1 << 20;

/// Why [`Cell::spot`] made no cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpotRefusal {
    /// A side that is not a positive number, an angle that is not finite, or
    /// a cell that, turned and quantised to whole pixels, holds none.
    NoCell,
    /// A cell of more than [`MAX_SPOT_PIXELS`] pixels.
    TooLarge,
}

impl core::fmt::Display for SpotRefusal {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            SpotRefusal::NoCell => f.write_str("the side and the angle make no cell of pixels"),
            SpotRefusal::TooLarge => write!(f, "the cell has more than {MAX_SPOT_PIXELS} pixels"),
        }
    }
}

impl std::error::Error for SpotRefusal {}

impl Cell {
    /// A cell of one rectangle, `width` by `height` thresholds row by row,
    /// anchored at device pixel `origin`: the threshold at `(x, y)` is the
    /// one at `((x − ox) mod width, (y − oy) mod height)`. `None` for no
    /// thresholds or a count other than `width × height`. A threshold is
    /// sixteen-bit, an 8-bit one passed widened by 257; one of 0 is held as
    /// 1, as 10.6.4 reads it.
    #[must_use]
    pub fn new(width: u32, height: u32, thresholds: Vec<u16>, origin: (i32, i32)) -> Option<Cell> {
        let count = (width as usize).checked_mul(height as usize)?;
        if count == 0 || thresholds.len() != count {
            return None;
        }
        Some(Cell {
            period: width,
            band: height,
            shift: 0,
            thresholds: thresholds.into_iter().map(|t| t.max(1)).collect(),
            origin,
        })
    }

    /// A cell of two rectangles: `first`, `(w, h)`, its first threshold at
    /// device pixel `origin`, and below it `second`, `(w₂, h₂)`, its first
    /// row right under the first's last row and starting in its column —
    /// tiled by the lattice of `(w, −h₂)` and `(w₂, h)` ([`Cell`]).
    /// `thresholds` holds the first rectangle's row by row and then the
    /// second's, as [`Cell::new`] takes them. A rectangle with no pixels is
    /// no rectangle: the cell is the other alone, as [`Cell::new`] makes it.
    /// `None` for no thresholds or a count other than `w·h + w₂·h₂`.
    #[must_use]
    pub fn two_rectangles(
        first: (u32, u32),
        second: (u32, u32),
        thresholds: Vec<u16>,
        origin: (i32, i32),
    ) -> Option<Cell> {
        let (w, h) = first;
        let (w2, h2) = second;
        let upper = u64::from(w) * u64::from(h);
        let lower = u64::from(w2) * u64::from(h2);
        if lower == 0 {
            return Cell::new(w, h, thresholds, origin);
        }
        if upper == 0 {
            return Cell::new(w2, h2, thresholds, origin);
        }
        let area = upper + lower;
        if thresholds.len() as u64 != area {
            return None;
        }
        // The band is gcd(h, h₂), and Euclid's coefficients give the
        // lattice's vector whose `y` it is: −a·h₂ + b·h = band.
        let (band, b, c) = euclid(i128::from(h), i128::from(h2));
        let a = -c;
        let period = i128::from(area) / band;
        let shift = (a * i128::from(w) + b * i128::from(w2)).rem_euclid(period);
        let (w, upper) = (i128::from(w), i128::from(upper));
        let (w2, h) = (i128::from(w2), i128::from(h));
        let mut brick = vec![0u16; thresholds.len()];
        for (index, threshold) in thresholds.into_iter().enumerate() {
            let index = index as i128;
            // The threshold's pixel `(u, v)` in the pair.
            let (u, v) = if index < upper {
                (index % w, index / w)
            } else {
                let k = index - upper;
                (k % w2, h + k / w2)
            };
            let row = v % band;
            let column = (u - (v / band) * shift).rem_euclid(period);
            let slot = usize::try_from(row * period + column).ok()?;
            match brick.get_mut(slot) {
                // A slot written twice would mean the pair does not tile by
                // the lattice, which it does; refused rather than trusted.
                Some(held) if *held == 0 => *held = threshold.max(1),
                _ => return None,
            }
        }
        Some(Cell {
            period: u32::try_from(period).ok()?,
            band: u32::try_from(band).ok()?,
            shift: u32::try_from(shift).ok()?,
            thresholds: brick,
            origin,
        })
    }

    /// A cell of two squares, the first of side `x` and below it the second
    /// of side `y`, its first row right under the first's last row and
    /// starting in its column — [`Cell::two_rectangles`] of `(x, x)` and
    /// `(y, y)`, tiled by the lattice of `(x, −y)` and its quarter turn
    /// `(y, x)`: an angled cell of `x² + y²` pixels, turned `atan(y / x)`
    /// from the device's axes.
    #[must_use]
    pub fn two_squares(x: u32, y: u32, thresholds: Vec<u16>, origin: (i32, i32)) -> Option<Cell> {
        Cell::two_rectangles((x, x), (y, y), thresholds, origin)
    }

    /// **A spot-function screen's cell** (10.6.3): a square cell `side`
    /// device pixels a side, turned `angle` degrees from the device's `x`
    /// axis towards its `y` axis, its corner at device pixel `origin`, its
    /// pixels whitened in the order `spot` gives.
    ///
    /// The cell is quantised to whole pixels: the step to the next cell is
    /// `(X, Y) = (round(side × cos θ), round(side × sin θ))`, the sine and
    /// cosine `tinker_pdf_math`'s (ruling 4), and the cells lie on the
    /// lattice of it and its quarter turn `(−Y, X)`, `X² + Y²` pixels each.
    /// They are held as two squares ([`Cell::two_squares`]) of the same
    /// lattice: with `(p, q)` the step turned by quarter turns to `p ≥ 0` and
    /// `q > 0`, the first of side `q` and the second of side `p`.
    ///
    /// Each pixel of the two — the first's row by row, then the second's —
    /// stands in the cell at `(2u − 1, 2v − 1)`, where `u` and `v` are the
    /// fractional parts of its centre's projections on the step and its
    /// quarter turn, over `X² + Y²`: worked out in integers and divided once,
    /// so each lies in −1 to 1 as 10.6.3's cell coordinates do. `spot` there
    /// gives the pixel's place, the lowest value whitened first; a value
    /// outside −1 to 1 counts as its nearer end, one that is not a number as
    /// 0, and equal values whiten in the pixels' order. The pixel of rank `r`
    /// of `n` takes the threshold `ceil((r + 1) × 65 535 / n)`, so a flat grey
    /// `g` whitens `floor(g × n / 255)` of them (10.6.2).
    ///
    /// Refused as [`SpotRefusal::NoCell`] for a side that is not a positive
    /// number, an angle that is not finite, or a step that rounds to none;
    /// and as [`SpotRefusal::TooLarge`] for a cell of more than
    /// [`MAX_SPOT_PIXELS`] pixels.
    pub fn spot(
        side: f64,
        angle: f64,
        mut spot: impl FnMut(f64, f64) -> f64,
        origin: (i32, i32),
    ) -> Result<Cell, SpotRefusal> {
        if side.is_nan() || side <= 0.0 || !angle.is_finite() {
            return Err(SpotRefusal::NoCell);
        }
        if side.is_infinite() {
            return Err(SpotRefusal::TooLarge);
        }
        let theta = tinker_pdf_math::to_radians(angle);
        let x = (side * tinker_pdf_math::cos(theta)).round();
        let y = (side * tinker_pdf_math::sin(theta)).round();
        if x * x + y * y > MAX_SPOT_PIXELS as f64 {
            return Err(SpotRefusal::TooLarge);
        }
        // Whole numbers no larger than 1 024 in magnitude, so exact.
        let (x, y) = (x as i64, y as i64);
        let d = x * x + y * y;
        let (p, q) = [(x, y), (-y, x), (-x, -y), (y, -x)]
            .into_iter()
            .find(|&(p, q)| p >= 0 && q > 0)
            .ok_or(SpotRefusal::NoCell)?;
        let pixels = (0..q)
            .flat_map(|j| (0..q).map(move |i| (i, j)))
            .chain((0..p).flat_map(|j| (0..p).map(move |i| (i, q + j))));
        let mut ranked: Vec<(f64, usize)> = pixels
            .enumerate()
            .map(|(index, (i, j))| {
                let along = ((2 * i + 1) * x + (2 * j + 1) * y).rem_euclid(2 * d);
                let across = ((2 * j + 1) * x - (2 * i + 1) * y).rem_euclid(2 * d);
                let value = spot(
                    (along - d) as f64 / d as f64,
                    (across - d) as f64 / d as f64,
                );
                // −0 and +0 are one place.
                let value = if value.is_nan() {
                    0.0
                } else {
                    value.clamp(-1.0, 1.0) + 0.0
                };
                (value, index)
            })
            .collect();
        // Every key differs in its index, so the order is the one order.
        ranked.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let count = ranked.len() as u64;
        let mut thresholds = vec![0u16; ranked.len()];
        for (rank, (_, index)) in ranked.into_iter().enumerate() {
            let threshold = ((rank as u64 + 1) * 65_535).div_ceil(count);
            if let Some(slot) = thresholds.get_mut(index) {
                *slot = u16::try_from(threshold).unwrap_or(u16::MAX);
            }
        }
        let side = |v: i64| u32::try_from(v).map_err(|_| SpotRefusal::TooLarge);
        Cell::two_squares(side(q)?, side(p)?, thresholds, origin).ok_or(SpotRefusal::TooLarge)
    }

    /// **The default screen**: the 16 × 16 dispersed-dot matrix,
    /// `B₁ = [0 2; 3 1]` and `B₂ₙ = [4Bₙ 4Bₙ+2; 4Bₙ+3 4Bₙ+1]`, so `B₁₆` holds
    /// each of 0 to 255 once; its threshold at `(i, j)` is
    /// `min(B₁₆(i, j) + 1, 255)` — `B₁₆`'s row `i`, column `j`, at the
    /// device pixel `(x, y)` with `i` from `x` and `j` from `y` — widened by
    /// 257, and its origin the page frame's `(0, 0)`. A flat grey `g` (a
    /// byte) whitens `floor(g × 256 / 255)` of its 256 pixels (10.6.2).
    #[must_use]
    pub fn default_screen() -> Cell {
        let side = DEFAULT_SIDE as usize;
        let mut thresholds = vec![0u16; side * side];
        for i in 0..side {
            for j in 0..side {
                let level = dispersed(i, j, side);
                // Row `j` (from `y`), column `i` (from `x`).
                thresholds[j * side + i] = 257 * (level + 1).min(255);
            }
        }
        Cell {
            period: DEFAULT_SIDE,
            band: DEFAULT_SIDE,
            shift: 0,
            thresholds,
            origin: (0, 0),
        }
    }

    /// Where device row `y`'s thresholds start in the brick, and the column
    /// of that brick row device pixel `x` reads: `y − oy = q × band + r`, the
    /// row `r`, and the column `(x − ox − q × shift) mod period`. Both are
    /// below the brick's length, so an index made of them is inside it.
    fn row(&self, x: i64, y: i64) -> (usize, usize) {
        let band = i128::from(self.band.max(1));
        let period = i128::from(self.period.max(1));
        let dy = i128::from(y) - i128::from(self.origin.1);
        let (q, r) = (dy.div_euclid(band), dy.rem_euclid(band));
        let dx = i128::from(x) - i128::from(self.origin.0) - q * i128::from(self.shift);
        let column = dx.rem_euclid(period);
        ((r * period) as usize, column as usize)
    }
}

/// Euclid's algorithm extended, for `a` and `b` not negative and not both
/// zero: `(g, s, t)` with `g = gcd(a, b) = s·a + t·b`.
fn euclid(a: i128, b: i128) -> (i128, i128, i128) {
    let (mut r0, mut r1) = (a, b);
    let (mut s0, mut s1) = (1i128, 0i128);
    let (mut t0, mut t1) = (0i128, 1i128);
    while r1 != 0 {
        let q = r0 / r1;
        (r0, r1) = (r1, r0 - q * r1);
        (s0, s1) = (s1, s0 - q * s1);
        (t0, t1) = (t1, t0 - q * t1);
    }
    (r0, s0, t0)
}

/// `B_side(i, j)`, the dispersed-dot matrix of side `side` (a power of two):
/// `B₁ = [0 2; 3 1]`, `B₂ₙ = [4Bₙ 4Bₙ+2; 4Bₙ+3 4Bₙ+1]`.
fn dispersed(i: usize, j: usize, side: usize) -> u16 {
    if side <= 1 {
        return 0;
    }
    let half = side / 2;
    let quadrant = match (i / half, j / half) {
        (0, 0) => 0,
        (0, _) => 2,
        (_, 0) => 3,
        _ => 1,
    };
    4 * dispersed(i % half, j % half, half) + quadrant
}

/// The bytes a packed row of `width` bits takes.
#[must_use]
pub fn row_bytes(width: u32) -> usize {
    (width as usize).div_ceil(8)
}

/// Screens `grey` — `width` × `height` bytes, row by row, standing at device
/// pixel `at` — into packed bits ([`row_bytes`] a row), each black where its
/// grey is below the cell's threshold at that device pixel: `257 × g < t`,
/// one comparison in integers whatever the thresholds' depth. A row or a
/// pixel the plane is short of reads as white. [`screen_each`] with one cell.
#[must_use]
pub fn screen(grey: &[u8], width: u32, height: u32, at: (i32, i32), cell: &Cell) -> Vec<u8> {
    screen_each(grey, width, height, at, core::slice::from_ref(cell), &[])
}

/// Screens `grey` as [`screen`] does, each pixel against the cell its byte
/// of `choice` names in `cells` — `choice` a byte a pixel, row by row as
/// `grey` — and against the first where `choice` is short of the pixel or
/// names no cell: a plane each of whose pixels a different screen painted
/// screens as each of them would screen it alone. With no cells every pixel
/// is white.
#[must_use]
pub fn screen_each(
    grey: &[u8],
    width: u32,
    height: u32,
    at: (i32, i32),
    cells: &[Cell],
    choice: &[u8],
) -> Vec<u8> {
    let stride = row_bytes(width);
    let mut bits = vec![0u8; stride.saturating_mul(height as usize)];
    // Each cell's brick row and the column the row's first pixel reads,
    // worked out once a row and only for a cell the row uses.
    let mut rows: Vec<Option<(usize, usize)>> = vec![None; cells.len()];
    for row in 0..height as usize {
        let y = i64::from(at.1) + row as i64;
        rows.fill(None);
        for col in 0..width as usize {
            let at_pixel = row * width as usize + col;
            let g = grey.get(at_pixel).copied().unwrap_or(255);
            let named = choice.get(at_pixel).map_or(0, |&c| usize::from(c));
            let which = if named < cells.len() { named } else { 0 };
            let (Some(cell), Some(slot)) = (cells.get(which), rows.get_mut(which)) else {
                continue;
            };
            let (start, first) = *slot.get_or_insert_with(|| cell.row(i64::from(at.0), y));
            let column = (first as u64 + col as u64) % u64::from(cell.period.max(1));
            let threshold = cell
                .thresholds
                .get(start + column as usize)
                .copied()
                .unwrap_or(1);
            if 257 * u32::from(g) < u32::from(threshold) {
                if let Some(byte) = bits.get_mut(row * stride + col / 8) {
                    *byte |= 0x80 >> (col % 8);
                }
            }
        }
    }
    bits
}

/// Sixteenths of a level: the unit [`Diffusion`] carries error in.
const SIXTEENTHS: i32 = 16;

/// Floyd–Steinberg error diffusion over a page `width` pixels wide, from its
/// first row, fed the page's rows of grey a strip at a time: of each
/// pixel's error, 7/16 to the right, 3/16 below-left, 5/16 below and the
/// rest below-right, in raster order, all in integers. The error carried
/// into a pixel is a count of sixteenths of a level; the pixel is white where
/// `16 × grey + carried ≥ 16 × 128`, its error that total less 16 times its
/// output, 255 or 0; the shares are `(7E).div_euclid(16)`, `(3E).div_euclid(16)`
/// and `(5E).div_euclid(16)` with the below-right neighbour taking `E` less
/// the three, so no sixteenth is lost inside the page. A share that would
/// land left or right of the page is dropped and counted ([`Diffusion::dropped`]).
#[derive(Clone, Debug)]
pub struct Diffusion {
    width: usize,
    /// The sixteenths carried into the next row, a pixel each.
    below: Vec<i32>,
    /// The sixteenths dropped at the page's left and right edges so far.
    dropped: i64,
}

impl Diffusion {
    /// Diffusion over a page `width` pixels wide, nothing carried yet.
    #[must_use]
    pub fn new(width: u32) -> Diffusion {
        Diffusion {
            width: width as usize,
            below: vec![0; width as usize],
            dropped: 0,
        }
    }

    /// Diffuses the page's next `rows` rows of grey — `width` bytes a row, a
    /// row or a pixel the plane is short of read as white — and hands back
    /// their packed bits ([`row_bytes`] a row).
    pub fn rows(&mut self, grey: &[u8], rows: u32) -> Vec<u8> {
        let width = self.width;
        let stride = width.div_ceil(8);
        let mut bits = vec![0u8; stride.saturating_mul(rows as usize)];
        let mut current = vec![0i32; width];
        for row in 0..rows as usize {
            // What the row above carried into this one; the row below starts
            // empty.
            std::mem::swap(&mut current, &mut self.below);
            self.below.fill(0);
            for x in 0..width {
                let g = grey.get(row * width + x).copied().unwrap_or(255);
                let total = SIXTEENTHS * i32::from(g) + current[x];
                let white = total >= SIXTEENTHS * 128;
                if !white {
                    if let Some(byte) = bits.get_mut(row * stride + x / 8) {
                        *byte |= 0x80 >> (x % 8);
                    }
                }
                let error = total - SIXTEENTHS * if white { 255 } else { 0 };
                let right = (7 * error).div_euclid(16);
                let below_left = (3 * error).div_euclid(16);
                let below = (5 * error).div_euclid(16);
                let below_right = error - right - below_left - below;
                if x + 1 < width {
                    current[x + 1] += right;
                    self.below[x + 1] += below_right;
                } else {
                    self.dropped += i64::from(right) + i64::from(below_right);
                }
                if x > 0 {
                    self.below[x - 1] += below_left;
                } else {
                    self.dropped += i64::from(below_left);
                }
                self.below[x] += below;
            }
        }
        bits
    }

    /// The sixteenths dropped at the left and right edges so far, and those
    /// carried into the row below the last one diffused, which leave the
    /// page if it ends there.
    #[must_use]
    pub fn dropped(&self) -> i64 {
        self.dropped + self.below.iter().map(|&e| i64::from(e)).sum::<i64>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// So that `?` hands each on as it does any other error, and each says what it is.
    #[test]
    fn what_a_call_refuses_with_is_a_std_error() {
        let all: [Box<dyn std::error::Error + Send + Sync>; 2] =
            [SpotRefusal::NoCell.into(), SpotRefusal::TooLarge.into()];
        for error in &all {
            assert!(error.to_string().contains(' '), "{error:?}");
        }
    }

    /// **The default screen holds each level once, and a flat grey dithers
    /// to its own share of black** (10.6.2): over one 256-pixel period, a
    /// grey `g` whitens `floor(g × 256 / 255)` pixels — `g` of them up to 254
    /// and all 256 at 255 — wherever the period stands, since a period's
    /// thresholds are the matrix's whatever its origin.
    #[test]
    fn a_flat_grey_dithers_to_its_own_share_of_black() {
        let cell = Cell::default_screen();
        let mut levels: Vec<u16> = (0..16)
            .flat_map(|i| (0..16).map(move |j| dispersed(i, j, 16)))
            .collect();
        levels.sort_unstable();
        assert_eq!(
            levels,
            (0..256).collect::<Vec<u16>>(),
            "B16 holds each of 0 to 255 once"
        );
        for at in [(0, 0), (7, -3), (-40, 21)] {
            for g in 0..=255u8 {
                let grey = vec![g; 256];
                let bits = screen(&grey, 16, 16, at, &cell);
                let black: u32 = bits.iter().map(|b| b.count_ones()).sum();
                let whites = 256 - black;
                assert_eq!(
                    whites,
                    u32::from(g) * 256 / 255,
                    "grey {g} at {at:?} whitens floor(g × 256 / 255) pixels"
                );
            }
        }
    }

    /// **A threshold is the device pixel's**: a plane screened standing at an
    /// offset reads the thresholds the whole page's plane reads there, so a
    /// window of it is the page's bits there (ruling 5); and the bits past a
    /// row's width are clear.
    #[test]
    fn a_window_screens_as_the_page_under_it() {
        let cell = Cell::default_screen();
        let (w, h) = (37u32, 29u32);
        let grey: Vec<u8> = (0..w * h).map(|i| ((i * 37 + i / 7) % 256) as u8).collect();
        let page = screen(&grey, w, h, (0, 0), &cell);
        let bit = |bits: &[u8], stride: usize, x: usize, y: usize| {
            bits[y * stride + x / 8] & (0x80 >> (x % 8)) != 0
        };
        let (x0, y0, ww, wh) = (5usize, 3usize, 19usize, 11usize);
        let window: Vec<u8> = (0..wh)
            .flat_map(|y| (0..ww).map(move |x| (y, x)))
            .map(|(y, x)| grey[(y0 + y) * w as usize + x0 + x])
            .collect();
        let tile = screen(&window, ww as u32, wh as u32, (x0 as i32, y0 as i32), &cell);
        for y in 0..wh {
            for x in 0..ww {
                assert_eq!(
                    bit(&tile, row_bytes(ww as u32), x, y),
                    bit(&page, row_bytes(w), x0 + x, y0 + y)
                );
            }
            // Past the width, clear.
            for x in ww..row_bytes(ww as u32) * 8 {
                assert!(!bit(&tile, row_bytes(ww as u32), x, y));
            }
        }
    }

    /// **A flat grey diffuses to its own share of black** — the conservation
    /// the integer shares keep: over a field `W` wide and `H` tall of grey
    /// `g`, `16 × 255 × whites = 16 × g × W × H − L`, `L` the sixteenths
    /// dropped off the field's edges and carried below its last row, the
    /// only term the diffusion supplies; and the field fed a row at a time
    /// diffuses as fed whole.
    #[test]
    fn a_flat_grey_diffuses_to_its_own_share_of_black() {
        let (w, h) = (53u32, 41u32);
        for g in [0u8, 1, 37, 127, 128, 200, 254, 255] {
            let grey = vec![g; (w * h) as usize];
            let mut whole = Diffusion::new(w);
            let bits = whole.rows(&grey, h);
            let black: i64 = bits.iter().map(|b| i64::from(b.count_ones())).sum();
            let whites = i64::from(w * h) - black;
            assert_eq!(
                16 * 255 * whites,
                16 * i64::from(g) * i64::from(w * h) - whole.dropped(),
                "grey {g}"
            );
            let mut fed = Diffusion::new(w);
            let mut by_rows = Vec::new();
            for row in 0..h as usize {
                let start = row * w as usize;
                by_rows.extend(fed.rows(&grey[start..start + w as usize], 1));
            }
            assert_eq!(by_rows, bits, "grey {g}: fed a row at a time");
            assert_eq!(fed.dropped(), whole.dropped());
        }
    }

    /// The test's values: a linear congruential generator, so every plane
    /// and array below is the same on every run.
    struct Lcg(u64);

    impl Lcg {
        fn next(&mut self) -> u32 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (self.0 >> 33) as u32
        }
    }

    /// A cell's shape, as the test lays it.
    #[derive(Clone, Copy, Debug)]
    enum Shape {
        /// One rectangle, `(w, h)`.
        One(u32, u32),
        /// Two rectangles, the first above the second.
        Two((u32, u32), (u32, u32)),
        /// Two squares, of sides `x` and `y`.
        Squares(u32, u32),
    }

    impl Shape {
        /// The first rectangle and the second, `(0, 0)` for none.
        fn rectangles(self) -> ((u32, u32), (u32, u32)) {
            match self {
                Shape::One(w, h) => ((w, h), (0, 0)),
                Shape::Two(first, second) => (first, second),
                Shape::Squares(x, y) => ((x, x), (y, y)),
            }
        }

        /// How many thresholds the shape holds.
        fn count(self) -> usize {
            let ((w, h), (w2, h2)) = self.rectangles();
            (w * h + w2 * h2) as usize
        }

        /// The cell of this shape, through the constructor its kind names.
        fn cell(self, thresholds: Vec<u16>, origin: (i32, i32)) -> Cell {
            match self {
                Shape::One(w, h) => Cell::new(w, h, thresholds, origin),
                Shape::Two(first, second) => {
                    Cell::two_rectangles(first, second, thresholds, origin)
                }
                Shape::Squares(x, y) => Cell::two_squares(x, y, thresholds, origin),
            }
            .expect("a cell of the shape")
        }
    }

    /// Every shape the tests screen with: one rectangle, two rectangles —
    /// the second wider, narrower and of another height than the first — and
    /// two squares, the larger first and second.
    const SHAPES: [Shape; 10] = [
        Shape::One(5, 3),
        Shape::One(1, 1),
        Shape::One(7, 2),
        Shape::Two((4, 3), (2, 5)),
        Shape::Two((3, 2), (5, 1)),
        Shape::Two((1, 4), (6, 2)),
        Shape::Two((6, 6), (6, 6)),
        Shape::Squares(3, 2),
        Shape::Squares(5, 4),
        Shape::Squares(1, 3),
    ];

    /// The test's own tiling of `shape`: its rectangles — the first's first
    /// pixel at `origin`, the second's first row right under the first's last
    /// row, from its column — laid there and at every point
    /// `a·(w, −h₂) + b·(w₂, h)` of the lattice from it. For each device pixel
    /// of the window `[x0, x0 + w) × [y0, y0 + h)`, row by row, the index into
    /// the thresholds — the first rectangle's row by row, then the second's —
    /// of the copy's pixel lying on it. Asserts every pixel of the window lies
    /// under exactly one copy: the copies tile.
    fn tiled(shape: Shape, origin: (i32, i32), window: (i32, i32, u32, u32)) -> Vec<usize> {
        let ((w, h), (w2, h2)) = shape.rectangles();
        let (w, h, w2, h2) = (i64::from(w), i64::from(h), i64::from(w2), i64::from(h2));
        let (ox, oy) = (i64::from(origin.0), i64::from(origin.1));
        let (x0, y0) = (i64::from(window.0), i64::from(window.1));
        let (ww, wh) = (i64::from(window.2), i64::from(window.3));
        let mut under: Vec<Option<usize>> = vec![None; (ww * wh) as usize];
        // Every coefficient of a copy over the window is within the window's
        // reach from the origin and the copy's own extent.
        let reach = [x0 - ox, x0 + ww - ox, y0 - oy, y0 + wh - oy]
            .iter()
            .map(|v| v.abs())
            .max()
            .unwrap_or(0)
            + w
            + h
            + w2
            + h2
            + 2;
        for a in -reach..=reach {
            for b in -reach..=reach {
                let (cx, cy) = (ox + a * w + b * w2, oy - a * h2 + b * h);
                if cx + w.max(w2) <= x0 || cx >= x0 + ww || cy + h + h2 <= y0 || cy >= y0 + wh {
                    continue;
                }
                let pixels = (0..h)
                    .flat_map(|v| (0..w).map(move |u| (u, v)))
                    .chain((0..h2).flat_map(|v| (0..w2).map(move |u| (u, h + v))));
                for (index, (u, v)) in pixels.enumerate() {
                    let (x, y) = (cx + u, cy + v);
                    if x < x0 || x >= x0 + ww || y < y0 || y >= y0 + wh {
                        continue;
                    }
                    let slot = &mut under[((y - y0) * ww + (x - x0)) as usize];
                    assert!(slot.is_none(), "{shape:?}: ({x}, {y}) under two copies");
                    *slot = Some(index);
                }
            }
        }
        under
            .into_iter()
            .enumerate()
            .map(|(i, index)| index.unwrap_or_else(|| panic!("{shape:?}: pixel {i} under no copy")))
            .collect()
    }

    /// Whether pixel `(x, y)` of packed bits `stride` bytes a row is black.
    fn black_at(bits: &[u8], stride: usize, x: usize, y: usize) -> bool {
        bits[y * stride + x / 8] & (0x80 >> (x % 8)) != 0
    }

    /// **A screened plane is its threshold comparison at every pixel**
    /// (10.6.4, 10.6.5.3 to 10.6.5.5): each shape — one rectangle, two
    /// rectangles, two squares — at 8 and 16 bits and from four origins
    /// screens a plane of greys standing at three corners to the comparison
    /// the test makes at each pixel with the threshold its own tiling lays
    /// there: black where the grey is below it, a threshold of 0 read as 1,
    /// an 8-bit array compared with the grey in 8 bits and a 16-bit one with
    /// the grey at `257 × g`.
    #[test]
    fn a_screened_plane_is_its_threshold_comparison_at_every_pixel() {
        let mut values = Lcg(7);
        let (w, h) = (37u32, 29u32);
        for shape in SHAPES {
            for sixteen in [false, true] {
                let top = if sixteen { 65_536 } else { 256 };
                // Every array holds a 0 and its depth's white among the rest.
                let array: Vec<u32> = (0..shape.count())
                    .map(|i| match i % 7 {
                        0 => 0,
                        3 => top - 1,
                        _ => values.next() % top,
                    })
                    .collect();
                let thresholds: Vec<u16> = array
                    .iter()
                    .map(|&t| if sixteen { t as u16 } else { 257 * t as u16 })
                    .collect();
                for origin in [(0, 0), (3, -2), (-7, 11), (40, 25)] {
                    let cell = shape.cell(thresholds.clone(), origin);
                    for at in [(0, 0), (-5, 13), (17, -9)] {
                        let grey: Vec<u8> = (0..w * h)
                            .map(|i| match i % 11 {
                                0 => 0,
                                5 => 255,
                                _ => (values.next() % 256) as u8,
                            })
                            .collect();
                        let bits = screen(&grey, w, h, at, &cell);
                        let laid = tiled(shape, origin, (at.0, at.1, w, h));
                        let stride = row_bytes(w);
                        for y in 0..h as usize {
                            for x in 0..w as usize {
                                let g = u32::from(grey[y * w as usize + x]);
                                let t = array[laid[y * w as usize + x]].max(1);
                                let black = if sixteen { 257 * g < t } else { g < t };
                                assert_eq!(
                                    black_at(&bits, stride, x, y),
                                    black,
                                    "{shape:?}, {} bits, origin {origin:?}, at {at:?}: \
                                     pixel ({x}, {y}), grey {g}, threshold {t}",
                                    if sixteen { 16 } else { 8 }
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    /// **A screened tile is the screened page under it** (ruling 5): each
    /// shape, its cell standing at an origin no tile corner shares, screens a
    /// page and then the page in tiles of 7 and of 11 pixels a side — sizes
    /// no period of a cell here divides, the last tile of each row and
    /// column partial — each standing at its corner of the page; every tile
    /// is the page's bits in its window, and its bits past its width clear.
    #[test]
    fn a_screened_tile_is_the_screened_page_under_it() {
        let mut values = Lcg(11);
        let (w, h) = (61u32, 47u32);
        for shape in SHAPES {
            let thresholds: Vec<u16> = (0..shape.count())
                .map(|_| (values.next() % 65_536) as u16)
                .collect();
            let cell = shape.cell(thresholds, (3, -4));
            let grey: Vec<u8> = (0..w * h).map(|_| (values.next() % 256) as u8).collect();
            let page = screen(&grey, w, h, (0, 0), &cell);
            let page_stride = row_bytes(w);
            for tile in [7u32, 11] {
                for ty in (0..h).step_by(tile as usize) {
                    for tx in (0..w).step_by(tile as usize) {
                        let (tw, th) = (tile.min(w - tx), tile.min(h - ty));
                        let window: Vec<u8> = (0..th)
                            .flat_map(|y| (0..tw).map(move |x| (x, y)))
                            .map(|(x, y)| grey[((ty + y) * w + tx + x) as usize])
                            .collect();
                        let bits = screen(&window, tw, th, (tx as i32, ty as i32), &cell);
                        let stride = row_bytes(tw);
                        for y in 0..th as usize {
                            for x in 0..tw as usize {
                                assert_eq!(
                                    black_at(&bits, stride, x, y),
                                    black_at(&page, page_stride, tx as usize + x, ty as usize + y),
                                    "{shape:?}, tiles of {tile}: the tile at ({tx}, {ty}), \
                                     pixel ({x}, {y})"
                                );
                            }
                            for x in tw as usize..stride * 8 {
                                assert!(!black_at(&bits, stride, x, y), "{shape:?}: padding");
                            }
                        }
                    }
                }
            }
        }
    }

    /// **Each pixel is screened against the cell it names**: a plane whose
    /// pixels name, at random, the default screen, a rectangle, two
    /// rectangles, or no cell at all — which screens against the first —
    /// is at every pixel the screen of the cell its pixel names; a choice
    /// shorter than the plane leaves the rest to the first cell, and no cells
    /// leave every pixel white.
    #[test]
    fn each_pixel_is_screened_against_the_cell_it_names() {
        let mut values = Lcg(23);
        let (w, h) = (45u32, 31u32);
        let mut array = |count: usize| -> Vec<u16> {
            (0..count)
                .map(|_| (values.next() % 65_536) as u16)
                .collect()
        };
        let cells = [
            Cell::default_screen(),
            Cell::new(5, 3, array(15), (2, 9)).expect("a rectangle"),
            Cell::two_rectangles((4, 3), (2, 5), array(22), (-6, 1)).expect("two rectangles"),
        ];
        let mut values = Lcg(29);
        let grey: Vec<u8> = (0..w * h).map(|_| (values.next() % 256) as u8).collect();
        let choice: Vec<u8> = (0..w * h).map(|_| (values.next() % 4) as u8).collect();
        let at = (13, -7);
        let alone: Vec<Vec<u8>> = cells
            .iter()
            .map(|cell| screen(&grey, w, h, at, cell))
            .collect();
        let stride = row_bytes(w);
        let short = &choice[..choice.len() / 2];
        let each = screen_each(&grey, w, h, at, &cells, &choice);
        let shortened = screen_each(&grey, w, h, at, &cells, short);
        for y in 0..h as usize {
            for x in 0..w as usize {
                let i = y * w as usize + x;
                let named = usize::from(choice[i]);
                let which = if named < cells.len() { named } else { 0 };
                assert_eq!(
                    black_at(&each, stride, x, y),
                    black_at(&alone[which], stride, x, y),
                    "pixel ({x}, {y}) names {named}"
                );
                let which = if i < short.len() { which } else { 0 };
                assert_eq!(
                    black_at(&shortened, stride, x, y),
                    black_at(&alone[which], stride, x, y),
                    "pixel ({x}, {y}) of a short choice"
                );
            }
        }
        assert!(
            screen_each(&grey, w, h, at, &[], &choice)
                .iter()
                .all(|&byte| byte == 0),
            "no cells: every pixel white"
        );
    }

    /// **A rectangle with no pixels leaves the other alone**: two rectangles
    /// or two squares of which one has no pixels make the cell of the other,
    /// and a count of thresholds other than the pair's makes none.
    #[test]
    fn a_rectangle_with_no_pixels_leaves_the_other() {
        let array = |count: u16| -> Vec<u16> { (1..=count).map(|t| t * 1_000).collect() };
        let origin = (3, -1);
        assert_eq!(
            Cell::two_rectangles((5, 3), (0, 4), array(15), origin),
            Cell::new(5, 3, array(15), origin)
        );
        assert_eq!(
            Cell::two_rectangles((0, 2), (4, 3), array(12), origin),
            Cell::new(4, 3, array(12), origin)
        );
        assert_eq!(
            Cell::two_squares(4, 0, array(16), origin),
            Cell::new(4, 4, array(16), origin)
        );
        assert_eq!(
            Cell::two_squares(0, 3, array(9), origin),
            Cell::new(3, 3, array(9), origin)
        );
        assert!(Cell::two_rectangles((2, 2), (3, 3), array(12), origin).is_none());
        assert!(Cell::two_squares(0, 0, Vec::new(), origin).is_none());
        assert!(Cell::new(0, 4, Vec::new(), origin).is_none());
    }

    /// A spot function of the cell's coordinates.
    type Spot = fn(f64, f64) -> f64;

    /// The test's spot functions: a round dot, a line and a skewed one.
    const SPOTS: [(&str, Spot); 3] = [
        ("round", |x, y| 1.0 - (x * x + y * y)),
        ("line", |_, y| -y.abs()),
        ("skew", |x, y| x * 0.6 + y * y * 0.3),
    ];

    /// The sides and angles the spot-cell tests turn: whole and not, at no
    /// angle, a right one, between, past a right angle and below none.
    const TURNS: [(f64, f64); 8] = [
        (6.0, 0.0),
        (6.0, 30.0),
        (8.0, 45.0),
        (7.3, 75.0),
        (6.0, 90.0),
        (5.5, 135.0),
        (6.2, -20.0),
        (9.0, 200.0),
    ];

    /// The test's own reading of a turned cell: its step
    /// `(round(side cos θ), round(side sin θ))`; the two squares of its
    /// lattice, the step turned by quarter turns to `(p, q)` with `p ≥ 0` and
    /// `q > 0`, the first of side `q`, their pixels the first's row by row and
    /// then the second's; and each pixel's threshold, ranked by `spot` at its
    /// place in the cell, ties in that order, rank `r` of `n` at
    /// `ceil((r + 1) × 65 535 / n)`.
    struct Turned {
        step: (i64, i64),
        squares: (u32, u32),
        pixels: Vec<(i64, i64)>,
        thresholds: Vec<u32>,
    }

    impl Turned {
        fn new(side: f64, angle: f64, spot: Spot) -> Turned {
            let theta = tinker_pdf_math::to_radians(angle);
            let (x, y) = (
                (side * tinker_pdf_math::cos(theta)).round() as i64,
                (side * tinker_pdf_math::sin(theta)).round() as i64,
            );
            let (p, q) = [(x, y), (-y, x), (-x, -y), (y, -x)]
                .into_iter()
                .find(|&(p, q)| p >= 0 && q > 0)
                .expect("a step of some length");
            let pixels: Vec<(i64, i64)> = (0..q)
                .flat_map(|j| (0..q).map(move |i| (i, j)))
                .chain((0..p).flat_map(|j| (0..p).map(move |i| (i, q + j))))
                .collect();
            let turned = Turned {
                step: (x, y),
                squares: (q as u32, p as u32),
                pixels,
                thresholds: Vec::new(),
            };
            let value = |pixel: (i64, i64)| {
                let (u, v) = turned.place(pixel);
                let d = turned.area();
                let value = spot((u - d) as f64 / d as f64, (v - d) as f64 / d as f64);
                value.clamp(-1.0, 1.0) + 0.0
            };
            let mut order: Vec<usize> = (0..turned.pixels.len()).collect();
            order.sort_by(|&a, &b| {
                value(turned.pixels[a])
                    .total_cmp(&value(turned.pixels[b]))
                    .then(a.cmp(&b))
            });
            let n = order.len() as u32;
            let mut thresholds = vec![0u32; order.len()];
            for (rank, &index) in order.iter().enumerate() {
                thresholds[index] = ((rank as u32 + 1) * 65_535).div_ceil(n);
            }
            Turned {
                thresholds,
                ..turned
            }
        }

        /// The pixels a cell holds, `X² + Y²`.
        fn area(&self) -> i64 {
            self.step.0 * self.step.0 + self.step.1 * self.step.1
        }

        /// Where the pixel `(i, j)` from the origin stands in its cell: its
        /// centre's projections on the step and its quarter turn, twice over
        /// and reduced mod twice the area, so that `(2u − 1, 2v − 1)` is
        /// `(a − D, b − D) / D`.
        fn place(&self, (i, j): (i64, i64)) -> (i64, i64) {
            let (x, y) = self.step;
            let d = self.area();
            (
                ((2 * i + 1) * x + (2 * j + 1) * y).rem_euclid(2 * d),
                ((2 * j + 1) * x - (2 * i + 1) * y).rem_euclid(2 * d),
            )
        }
    }

    /// **A spot cell ranks its pixels by their place in the turned cell**
    /// (10.6.3, 10.6.5.2): at each side and angle, each spot function, a
    /// plane screens to the comparison the test makes with the threshold of
    /// the pixel of its own two squares that its own tiling lays at each
    /// pixel — and that pixel stands at the same place in its cell as the
    /// pixel it lies on, so the two squares tile the turned cell's lattice.
    #[test]
    fn a_spot_cell_ranks_its_pixels_by_their_place_in_the_turned_cell() {
        let mut values = Lcg(31);
        let (w, h, at) = (41u32, 37u32, (-9, 4));
        let origin = (5, -3);
        for (side, angle) in TURNS {
            for (name, spot) in SPOTS {
                let turned = Turned::new(side, angle, spot);
                let cell = Cell::spot(side, angle, spot, origin).expect("a cell");
                let (q, p) = turned.squares;
                let laid = tiled(Shape::Squares(q, p), origin, (at.0, at.1, w, h));
                let grey: Vec<u8> = (0..w * h).map(|_| (values.next() % 256) as u8).collect();
                let bits = screen(&grey, w, h, at, &cell);
                let stride = row_bytes(w);
                for row in 0..h as usize {
                    for col in 0..w as usize {
                        let k = row * w as usize + col;
                        let here = (
                            i64::from(at.0) + col as i64 - i64::from(origin.0),
                            i64::from(at.1) + row as i64 - i64::from(origin.1),
                        );
                        assert_eq!(
                            turned.place(turned.pixels[laid[k]]),
                            turned.place(here),
                            "{name} at {side} and {angle}: the squares' pixel on ({col}, {row})"
                        );
                        let black = 257 * u32::from(grey[k]) < turned.thresholds[laid[k]];
                        assert_eq!(
                            black_at(&bits, stride, col, row),
                            black,
                            "{name} at {side} and {angle}: pixel ({col}, {row})"
                        );
                    }
                }
            }
        }
    }

    /// **A flat grey whitens its share of a spot cell** (10.6.2): over the
    /// two squares of a cell of `n` pixels, a grey `g` whitens
    /// `floor(g × n / 255)` of them, whichever spot function orders them.
    #[test]
    fn a_flat_grey_whitens_its_share_of_a_spot_cell() {
        for (side, angle) in TURNS {
            for (name, spot) in SPOTS {
                let cell = Cell::spot(side, angle, spot, (0, 0)).expect("a cell");
                let (q, p) = Turned::new(side, angle, spot).squares;
                let n = q * q + p * p;
                for g in [0u8, 1, 64, 127, 128, 200, 254, 255] {
                    // The first square, and the second under it.
                    let whites: u32 = [(q, 0), (p, q)]
                        .iter()
                        .map(|&(s, top)| {
                            let plane = vec![g; (s * s) as usize];
                            let bits = screen(&plane, s, s, (0, top as i32), &cell);
                            s * s - bits.iter().map(|b| b.count_ones()).sum::<u32>()
                        })
                        .sum();
                    assert_eq!(
                        whites,
                        u32::from(g) * n / 255,
                        "{name} at {side} and {angle}: grey {g} over {n} pixels"
                    );
                }
            }
        }
    }

    /// **A spot cell that cannot be made is refused by name**: no side, a
    /// side that is not a number, an angle that is not finite and a side
    /// rounding to no step make no cell; one past `MAX_SPOT_PIXELS` is too
    /// large, and one of exactly that many is made.
    #[test]
    fn a_spot_cell_that_cannot_be_made_is_refused_by_name() {
        let round = SPOTS[0].1;
        for (side, angle) in [
            (0.0, 0.0),
            (-3.0, 0.0),
            (f64::NAN, 0.0),
            (6.0, f64::NAN),
            (6.0, f64::INFINITY),
            (0.3, 20.0),
        ] {
            assert_eq!(
                Cell::spot(side, angle, round, (0, 0)),
                Err(SpotRefusal::NoCell),
                "{side} at {angle}"
            );
        }
        for side in [1024.6, 5000.0, f64::INFINITY] {
            assert_eq!(
                Cell::spot(side, 0.0, round, (0, 0)),
                Err(SpotRefusal::TooLarge),
                "{side}"
            );
        }
        assert!(Cell::spot(1024.4, 0.0, round, (0, 0)).is_ok());
    }
}
