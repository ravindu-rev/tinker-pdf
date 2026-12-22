//! An image's eight-bit samples brought to fewer: the filters
//! [`crate::ImageRecoding::resampling`] names.
//!
//! Every sample that comes out is a weighted mean of samples that went in,
//! summed in integers and rounded once at the end, half up, so that an image
//! comes out the same on every target (ruling 4). A component is filtered by
//! itself, whatever colour it is part of: 8.9.5.2 maps each affinely, so the
//! mean of samples is the mean of what they decode to.
//!
//! - [`blocks`] is the box filter: whole samples by whole rows, each block its
//!   mean.
//! - [`fitted`] brings an image to any smaller size, the weights a
//!   [`Filter`]'s.

use std::collections::VecDeque;
use std::ops::Range;

/// Eight-bit samples, a pixel's components together, rows from the top.
#[derive(Clone, Copy)]
pub(crate) struct Raster<'a> {
    pub samples: &'a [u8],
    pub width: u32,
    pub height: u32,
    pub components: u8,
}

/// What an old sample weighs in a new one, along either axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Filter {
    /// The length of the new sample it covers.
    Area,
    /// Keys' cubic convolution kernel ([`keys`]) at the distance between
    /// their centres, in new samples: as wide as they are, so that every old
    /// sample is weighed.
    Cubic,
}

/// An integer box filter: each output sample is the mean of a block of `fx`
/// samples by `fy` rows, rounded half up, and a partial block at the right or
/// bottom edge is the mean of what it holds. Answers its size with it.
pub(crate) fn blocks(raster: &Raster<'_>, (fx, fy): (u32, u32)) -> (u32, u32, Vec<u8>) {
    let n = usize::from(raster.components);
    let (w, h) = (raster.width as usize, raster.height as usize);
    let (fx, fy) = (fx.max(1) as usize, fy.max(1) as usize);
    let (ow, oh) = (w.div_ceil(fx), h.div_ceil(fy));
    let mut out = Vec::with_capacity(ow * oh * n);
    for oy in 0..oh {
        let rows = oy * fy..((oy + 1) * fy).min(h);
        for ox in 0..ow {
            let cols = ox * fx..((ox + 1) * fx).min(w);
            let count = (rows.len() * cols.len()) as u64;
            for c in 0..n {
                let mut sum = 0u64;
                for y in rows.clone() {
                    for x in cols.clone() {
                        let at = (y * w + x) * n + c;
                        sum += u64::from(raster.samples.get(at).copied().unwrap_or(0));
                    }
                }
                // `count` is at least one: every block holds its first sample.
                out.push(((sum + count / 2) / count.max(1)) as u8);
            }
        }
    }
    (ow as u32, oh as u32, out)
}

/// How many new columns [`fitted`] works on at once: what it holds for each
/// row it has begun is this many sums a component, however wide the image is.
const BAND: usize = 256;

/// The most weights a new column keeps from row to row. One of more, an image
/// of thousands of samples to each that comes out, has each worked out where
/// it is used, so that what is held stays a small part of the samples.
const KEPT_WEIGHTS: usize = 4096;

/// `raster` brought to `size`, at least a sample and at most what it has on
/// each axis: each new sample the mean of the old ones about it, weighed on
/// each axis by `filter` and the two weights multiplied. The mean is exact, in
/// the weights as they are kept, rounded half up and held to 0 to 255, which a
/// kernel that is negative in places can pass.
pub(crate) fn fitted(raster: &Raster<'_>, size: (u32, u32), filter: Filter) -> Vec<u8> {
    let n = usize::from(raster.components).max(1);
    let (columns, rows) = (size.0 as usize, size.1 as usize);
    let across = Axis::new(filter, raster.width, size.0);
    let down = Axis::new(filter, raster.height, size.1);
    let stride = (raster.width as usize * n).max(1);
    let mut out = vec![0u8; columns * rows * n];
    for start in (0..columns).step_by(BAND) {
        let band: Vec<Column> = (start..columns.min(start + BAND))
            .map(|at| Column::of(&across, at))
            .collect();
        // What one old row comes to in each new column.
        let mut row = vec![0i64; band.len() * n];
        // The new rows begun and not ended, first to last.
        let mut begun: VecDeque<Row> = VecDeque::new();
        let mut next = 0;
        for (y, old) in raster.samples.chunks_exact(stride).enumerate() {
            for (column, sums) in band.iter().zip(row.chunks_exact_mut(n)) {
                column.sum(&across, old, sums);
            }
            while next < rows && down.window(next).start <= y {
                begun.push_back(Row {
                    at: next,
                    weight: 0,
                    sums: vec![0; row.len()],
                });
                next += 1;
            }
            for new in &mut begun {
                let weight = i128::from(down.weight(new.at, y));
                new.weight += weight;
                for (sum, value) in new.sums.iter_mut().zip(&row) {
                    *sum += weight * i128::from(*value);
                }
            }
            let over = |new: &Row| down.window(new.at).end <= y + 1;
            while begun.front().is_some_and(over) {
                let Some(ended) = begun.pop_front() else {
                    break;
                };
                let cells = out[(ended.at * columns + start) * n..].chunks_exact_mut(n);
                for ((cell, sums), column) in cells.zip(ended.sums.chunks_exact(n)).zip(&band) {
                    let weight = column.weight * ended.weight;
                    for (value, sum) in cell.iter_mut().zip(sums) {
                        let mean = (2 * sum + weight).div_euclid(2 * weight);
                        *value = mean.clamp(0, 255) as u8;
                    }
                }
            }
        }
    }
    out
}

/// A new column: which old ones it is a mean of, and how they weigh in it.
struct Column {
    at: usize,
    window: Range<usize>,
    weights: Option<Vec<i64>>,
    /// What the weights add up to, which is more than nothing: the old sample
    /// nearest the middle of the new one weighs more than all that weigh
    /// against it.
    weight: i128,
}

impl Column {
    fn of(across: &Axis, at: usize) -> Column {
        let window = across.window(at);
        let weights = || window.clone().map(|x| across.weight(at, x));
        Column {
            at,
            weight: weights().map(i128::from).sum(),
            weights: (window.len() <= KEPT_WEIGHTS).then(|| weights().collect()),
            window,
        }
    }

    /// The weighted sum of the samples of `old`, a row, one a component.
    fn sum(&self, across: &Axis, old: &[u8], sums: &mut [i64]) {
        sums.fill(0);
        let n = sums.len();
        let mut add = |cell: &[u8], weight: i64| {
            for (sum, sample) in sums.iter_mut().zip(cell) {
                *sum += weight * i64::from(*sample);
            }
        };
        let cells = old[self.window.start * n..self.window.end * n].chunks_exact(n);
        match &self.weights {
            Some(weights) => cells
                .zip(weights)
                .for_each(|(cell, weight)| add(cell, *weight)),
            None => cells
                .zip(self.window.clone())
                .for_each(|(cell, x)| add(cell, across.weight(self.at, x))),
        }
    }
}

/// A new row, as far as the old ones read go.
struct Row {
    at: usize,
    /// What their weights add up to.
    weight: i128,
    /// A sum a component of each column of the band.
    sums: Vec<i128>,
}

/// One axis: `from` old samples and `to` new ones over the same length, no
/// more new than old.
///
/// Lengths along it are told in a `2 * from * to`th of it, in which both grids
/// and every centre fall on whole numbers: an old sample is `2 * to` long, and
/// a new one `2 * from`.
#[derive(Clone, Copy)]
struct Axis {
    filter: Filter,
    from: i128,
    to: i128,
}

impl Axis {
    fn new(filter: Filter, from: u32, to: u32) -> Axis {
        Axis {
            filter,
            from: from.into(),
            to: to.into(),
        }
    }

    /// The centre of new sample `i`.
    fn centre(&self, i: usize) -> i128 {
        (2 * i as i128 + 1) * self.from
    }

    /// The old samples that weigh anything in new sample `i`: those it lies
    /// on, or those whose centres are less than two new samples from its own.
    fn window(&self, i: usize) -> Range<usize> {
        let (centre, old) = (self.centre(i), 2 * self.to);
        let (first, end) = match self.filter {
            Filter::Area => (
                (centre - self.from).div_euclid(old),
                (centre + self.from + old - 1).div_euclid(old),
            ),
            Filter::Cubic => (
                (centre - 4 * self.from - self.to).div_euclid(old) + 1,
                (centre + 4 * self.from + self.to - 1).div_euclid(old),
            ),
        };
        first.max(0) as usize..end.min(self.from) as usize
    }

    /// What old sample `j`, one of [`Axis::window`]'s, weighs in new sample
    /// `i`: a length for [`Filter::Area`], and for [`Filter::Cubic`] the
    /// kernel in 2^-20ths.
    fn weight(&self, i: usize, j: usize) -> i64 {
        let (centre, start) = (self.centre(i), 2 * self.to * j as i128);
        match self.filter {
            Filter::Area => {
                let ends = (start + 2 * self.to).min(centre + self.from);
                (ends - start.max(centre - self.from)) as i64
            }
            Filter::Cubic => {
                let apart = (start + self.to - centre).unsigned_abs() as f64;
                (keys(apart / (2 * self.from) as f64) * f64::from(1 << 20)).round() as i64
            }
        }
    }
}

/// Keys' cubic convolution kernel at `a` = -1/2 ("Cubic convolution
/// interpolation for digital image processing", 1981), `t` from its middle: a
/// polynomial, which IEEE 754 pins to the bit.
fn keys(t: f64) -> f64 {
    if t <= 1.0 {
        (1.5 * t - 2.5) * t * t + 1.0
    } else if t < 2.0 {
        ((2.5 - 0.5 * t) * t - 4.0) * t + 2.0
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Samples with hard edges among them, so that a kernel's negative weights
    /// show and pass both ends of a byte.
    fn samples(width: usize, height: usize, n: usize) -> Vec<u8> {
        (0..width * height * n)
            .map(|i| match i {
                _ if i % 11 < 3 => 255,
                _ if i % 7 < 2 => 0,
                _ => (i * 7919 + i / 13 * 31) as u8,
            })
            .collect()
    }

    /// Keys' kernel `d / u` from its middle in 2^-20ths, worked out as a
    /// fraction: to the nearest, a half away from zero.
    fn kernel(d: i128, u: i128) -> i128 {
        let twice = if d <= u {
            3 * d * d * d - 5 * d * d * u + 2 * u * u * u
        } else if d < 2 * u {
            -d * d * d + 5 * d * d * u - 8 * d * u * u + 4 * u * u * u
        } else {
            0
        };
        let (over, under) = (twice << 20, 2 * u * u * u);
        over.signum() * ((2 * over.abs() + under) / (2 * under))
    }

    /// What `filter`'s definition gives old sample `j` in new sample `i` of an
    /// axis, any `j`, worked out by itself: a length in the units [`Axis`]
    /// tells one in, and the kernel in its own.
    fn weight(filter: Filter, (from, to): (usize, usize), i: usize, j: usize) -> i128 {
        let (from, to, i, j) = (from as i128, to as i128, i as i128, j as i128);
        match filter {
            Filter::Area => {
                let ends = ((j + 1) * to).min((i + 1) * from);
                2 * (ends - (j * to).max(i * from)).max(0)
            }
            Filter::Cubic => kernel(((2 * j + 1) * to - (2 * i + 1) * from).abs(), 2 * from),
        }
    }

    /// Every new sample out of every old one.
    fn directly(
        old: &[u8],
        (w, h): (usize, usize),
        n: usize,
        (nw, nh): (usize, usize),
        filter: Filter,
    ) -> Vec<u8> {
        let mut out = Vec::new();
        for (ny, nx) in (0..nh).flat_map(|ny| (0..nw).map(move |nx| (ny, nx))) {
            let across: Vec<i128> = (0..w).map(|x| weight(filter, (w, nw), nx, x)).collect();
            let down: Vec<i128> = (0..h).map(|y| weight(filter, (h, nh), ny, y)).collect();
            let all = across.iter().sum::<i128>() * down.iter().sum::<i128>();
            for c in 0..n {
                let mut sum = 0;
                for (y, down) in down.iter().enumerate() {
                    for (x, across) in across.iter().enumerate() {
                        sum += across * down * i128::from(old[(y * w + x) * n + c]);
                    }
                }
                out.push((2 * sum + all).div_euclid(2 * all).clamp(0, 255) as u8);
            }
        }
        out
    }

    /// Each filter's output is what weighing every old sample in every new
    /// one gives, over sizes that divide and sizes that do not, one that is a
    /// column more than is worked on at once, and one of more samples to a new
    /// one than its weights are kept for.
    #[test]
    fn a_fitted_image_is_the_weighted_means_its_filter_defines() {
        for ((w, h), n, (nw, nh)) in [
            ((13, 9), 1, (5, 4)),
            ((12, 9), 3, (6, 3)),
            ((7, 8), 4, (6, 8)),
            ((10, 6), 2, (1, 1)),
            ((5, 5), 1, (5, 4)),
            ((BAND + 40, 3), 1, (BAND + 1, 2)),
            ((2 * KEPT_WEIGHTS + 100, 2), 1, (2, 1)),
        ] {
            let old = samples(w, h, n);
            let raster = Raster {
                samples: &old,
                width: w as u32,
                height: h as u32,
                components: n as u8,
            };
            for filter in [Filter::Area, Filter::Cubic] {
                let got = fitted(&raster, (nw as u32, nh as u32), filter);
                let want = directly(&old, (w, h), n, (nw, nh), filter);
                assert!(
                    got == want,
                    "{filter:?}, {w} x {h} x {n} to {nw} x {nh}: {} apart",
                    got.iter()
                        .zip(&want)
                        .filter(|(got, want)| got != want)
                        .count()
                );
            }
        }
    }

    /// An image of one value keeps it, to its edges, and one brought to the
    /// size it has is the image it was.
    #[test]
    fn what_a_filter_has_nothing_to_do_to_it_leaves() {
        for filter in [Filter::Area, Filter::Cubic] {
            for value in [0, 1, 127, 254, 255] {
                let even = [value; 17 * 9];
                let raster = Raster {
                    samples: &even,
                    width: 17,
                    height: 9,
                    components: 1,
                };
                let out = fitted(&raster, (6, 5), filter);
                assert_eq!(out, [value; 6 * 5], "{filter:?}");
            }
            let old = samples(9, 6, 3);
            let raster = Raster {
                samples: &old,
                width: 9,
                height: 6,
                components: 3,
            };
            assert_eq!(fitted(&raster, (9, 6), filter), old, "{filter:?}");
        }
    }

    /// Over every pair of sizes up to forty: a window holds exactly the
    /// samples that weigh anything, each weight is the one its definition
    /// gives, and what they add up to is never nothing.
    #[test]
    fn a_window_holds_every_sample_that_weighs_anything() {
        for filter in [Filter::Area, Filter::Cubic] {
            for (from, to) in (1..=40).flat_map(|from| (1..=from).map(move |to| (from, to))) {
                let axis = Axis::new(filter, from as u32, to as u32);
                for i in 0..to {
                    let window = axis.window(i);
                    let weigh = |j| weight(filter, (from, to), i, j);
                    for j in 0..from {
                        if window.contains(&j) {
                            assert_eq!(i128::from(axis.weight(i, j)), weigh(j), "{from} to {to}");
                        } else {
                            assert_eq!(weigh(j), 0, "{filter:?}, {from} to {to}: {j} in {i}");
                        }
                    }
                    assert!(window.map(weigh).sum::<i128>() > 0, "{from} to {to}");
                }
            }
        }
    }

    /// The box filter, by hand: a 5 x 3 grey image at 2 x 2 is 3 x 2, its
    /// right and bottom blocks partial.
    #[test]
    fn a_box_filter_is_its_blocks_means_rounded_half_up() {
        #[rustfmt::skip]
        let samples = [
            0, 1, 2, 3, 250,
            4, 5, 6, 8, 251,
            9, 10, 11, 12, 13,
        ];
        let raster = Raster {
            samples: &samples,
            width: 5,
            height: 3,
            components: 1,
        };
        let (w, h, out) = blocks(&raster, (2, 2));
        assert_eq!((w, h), (3, 2));
        // (0+1+4+5)/4 = 2.5 -> 3; (2+3+6+8)/4 = 4.75 -> 5;
        // (250+251)/2 = 250.5 -> 251; (9+10)/2 = 9.5 -> 10;
        // (11+12)/2 = 11.5 -> 12; 13.
        assert_eq!(out, vec![3, 5, 251, 10, 12, 13]);
    }
}
