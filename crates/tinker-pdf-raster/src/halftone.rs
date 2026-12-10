//! Screening a grey plane to one bit a pixel (`docs/design/output-pixel-models.md`,
//! "1-bit monochrome"): by a threshold array tiled over device space from an
//! origin ([`Cell`], [`screen`]), and by Floyd–Steinberg error diffusion fed
//! a page a strip at a time ([`Diffusion`]).
//!
//! A grey plane is bytes, a pixel each, 0 black and 255 white; the bits are
//! packed rows from the top, in each pixels from the left, the most
//! significant bit first, a set bit black and a clear one white, and the bits
//! past the width in a row's last byte clear. Everything is integers (ruling
//! 4), and nothing here knows a PDF (ruling 8): the default screen is a
//! dispersed-dot matrix, and a document's halftone becomes a [`Cell`] in its
//! caller.

/// A screen: thresholds tiled over device space from an origin. The
/// threshold at device pixel `(x, y)` is the one at
/// `((x − ox) mod width, (y − oy) mod height)`, each remainder taken
/// non-negative, so it is a function of the device pixel alone and a tile
/// reads the page's (ruling 5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    width: u32,
    height: u32,
    /// Row by row, `width` a row: sixteen-bit thresholds, an 8-bit one
    /// widened by 257, none 0 (a threshold of 0 reads as 1, 10.6.4).
    thresholds: Vec<u16>,
    origin: (i32, i32),
}

/// The side of the default screen's matrix.
const DEFAULT_SIDE: u32 = 16;

impl Cell {
    /// A cell of `width` by `height` thresholds, row by row, anchored at
    /// device pixel `origin`; `None` for no thresholds or a count other than
    /// `width × height`. A threshold of 0 is held as 1, as 10.6.4 reads it.
    #[must_use]
    pub fn new(width: u32, height: u32, thresholds: Vec<u16>, origin: (i32, i32)) -> Option<Cell> {
        let count = (width as usize).checked_mul(height as usize)?;
        if count == 0 || thresholds.len() != count {
            return None;
        }
        Some(Cell {
            width,
            height,
            thresholds: thresholds.into_iter().map(|t| t.max(1)).collect(),
            origin,
        })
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
            width: DEFAULT_SIDE,
            height: DEFAULT_SIDE,
            thresholds,
            origin: (0, 0),
        }
    }

    /// The threshold at device pixel `(x, y)`.
    fn at(&self, x: i64, y: i64) -> u16 {
        let i = (x - i64::from(self.origin.0)).rem_euclid(i64::from(self.width)) as usize;
        let j = (y - i64::from(self.origin.1)).rem_euclid(i64::from(self.height)) as usize;
        self.thresholds
            .get(j * self.width as usize + i)
            .copied()
            .unwrap_or(1)
    }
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
/// pixel the plane is short of reads as white.
#[must_use]
pub fn screen(grey: &[u8], width: u32, height: u32, at: (i32, i32), cell: &Cell) -> Vec<u8> {
    let stride = row_bytes(width);
    let mut bits = vec![0u8; stride.saturating_mul(height as usize)];
    for row in 0..height as usize {
        let y = i64::from(at.1) + row as i64;
        for col in 0..width as usize {
            let g = grey.get(row * width as usize + col).copied().unwrap_or(255);
            let x = i64::from(at.0) + col as i64;
            if 257 * u32::from(g) < u32::from(cell.at(x, y)) {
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
}
