//! The most a sample of an irreversible encode may stand from its source
//! (`docs/design/jpx-encoder.md`, "The irreversible bound").
//!
//! Computed and never chosen: from the steps a codestream's QCD carries,
//! T.800's Tables J.1 and J.2 (the 9/7's analysis and synthesis filters),
//! Table F.4's lifting constants, (G-12) to (G-14), and every rounding the
//! encoder's and the decoder's Q12 planes make. It reads no figure out of the
//! crate, so a test that compares a decode with it is comparing the crate with
//! the standard.
//!
//! Everything is in sample units, and in the planes' own scale, which leaves
//! out Table E.1's gain of two a high-pass direction: a high-pass analysis
//! filter is half Table J.1's and a high-pass synthesis one twice Table J.2's.

#![allow(dead_code, reason = "each suite that takes this uses part of it")]

/// Table J.1's analysis filters, from the first tap to the last.
const ANALYSIS_LOW: [f64; 9] = [
    0.026_748_757_410_81,
    -0.016_864_118_442_875,
    -0.078_223_266_528_99,
    0.266_864_118_442_875,
    0.602_949_018_236_36,
    0.266_864_118_442_875,
    -0.078_223_266_528_99,
    -0.016_864_118_442_875,
    0.026_748_757_410_81,
];
const ANALYSIS_HIGH: [f64; 7] = [
    0.091_271_763_114_25,
    -0.057_543_526_228_5,
    -0.591_271_763_114_25,
    1.115_087_052_457,
    -0.591_271_763_114_25,
    -0.057_543_526_228_5,
    0.091_271_763_114_25,
];

/// Table J.2's synthesis filters. Both start at `n = -3`, so equal places in
/// the two arrays reach samples of equal parity.
const SYNTHESIS_LOW: [f64; 7] = [
    -0.091_271_763_114_25,
    -0.057_543_526_228_5,
    0.591_271_763_114_25,
    1.115_087_052_457,
    0.591_271_763_114_25,
    -0.057_543_526_228_5,
    -0.091_271_763_114_25,
];
const SYNTHESIS_HIGH: [f64; 9] = [
    0.026_748_757_410_811,
    0.016_864_118_442_875,
    -0.078_223_266_528_99,
    -0.266_864_118_442_875,
    0.602_949_018_236_36,
    -0.266_864_118_442_875,
    -0.078_223_266_528_99,
    0.016_864_118_442_875,
    0.026_748_757_410_811,
];

/// Table F.4.
const ALPHA: f64 = -1.586134342059924;
const BETA: f64 = -0.052980118572961;
const GAMMA: f64 = 0.882911075530934;
const DELTA: f64 = 0.443506852043971;
const K: f64 = 1.230174104914001;

/// Half a unit of a Q12 plane: the most one rounding into it moves a value.
const HALF_UNIT: f64 = 1.0 / 8192.0;

/// How far a constant stands from itself rounded to Q24: the most a product
/// with it is off by, for each unit it multiplies.
fn residual(constant: f64) -> f64 {
    let scale = f64::from(1u32 << 24);
    ((constant * scale).round() / scale - constant).abs()
}

/// `taps` with `by - 1` zeros between each two of them.
fn upsampled(taps: &[f64], by: usize) -> Vec<f64> {
    let mut out = vec![0.0; (taps.len() - 1) * by + 1];
    for (k, &tap) in taps.iter().enumerate() {
        out[k * by] = tap;
    }
    out
}

fn convolved(a: &[f64], b: &[f64]) -> Vec<f64> {
    let mut out = vec![0.0; a.len() + b.len() - 1];
    for (i, &x) in a.iter().enumerate() {
        for (j, &y) in b.iter().enumerate() {
            out[i + j] += x * y;
        }
    }
    out
}

/// The sum of a filter's magnitudes: the most samples of at most one make of
/// a coefficient.
fn magnitudes(taps: &[f64]) -> f64 {
    taps.iter().map(|t| t.abs()).sum()
}

/// The most coefficients of at most one, `spacing` samples apart, make of a
/// sample: the largest sum of magnitudes over one residue of the spacing.
fn reach(taps: &[f64], spacing: usize) -> f64 {
    (0..spacing)
        .map(|r| taps.iter().skip(r).step_by(spacing).map(|t| t.abs()).sum())
        .fold(0.0, f64::max)
}

/// The four filters' norms at each level, from 0, which is no filter at all.
struct Norms {
    /// The largest coefficient samples of at most one can make: `[low, high]`.
    analysis: Vec<[f64; 2]>,
    /// The largest sample coefficients of at most one can make.
    synthesis: Vec<[f64; 2]>,
}

fn norms(levels: usize) -> Norms {
    let halved: Vec<f64> = ANALYSIS_HIGH.iter().map(|t| t / 2.0).collect();
    let doubled: Vec<f64> = SYNTHESIS_HIGH.iter().map(|t| t * 2.0).collect();
    let (mut analysis, mut synthesis) = (vec![[1.0, 1.0]], vec![[1.0, 1.0]]);
    let mut low = vec![1.0];
    // Down the synthesis from one coefficient of level `n`: its own filter,
    // then the low-pass one at each finer spacing.
    let mut below = vec![1.0];
    for level in 1..=levels {
        let spacing = 1 << (level - 1);
        let high = convolved(&low, &upsampled(&halved, spacing));
        low = convolved(&low, &upsampled(&ANALYSIS_LOW, spacing));
        analysis.push([magnitudes(&low), magnitudes(&high)]);
        let from_high = convolved(&below, &upsampled(&doubled, spacing));
        below = convolved(&below, &upsampled(&SYNTHESIS_LOW, spacing));
        synthesis.push([reach(&below, 2 * spacing), reach(&from_high, 2 * spacing)]);
    }
    Norms {
        analysis,
        synthesis,
    }
}

/// A line's samples of one parity inside a pass: the most a magnitude can be,
/// and the most one can be off by.
#[derive(Clone, Copy)]
struct Line {
    magnitude: f64,
    error: f64,
}

impl Line {
    /// One lifting step, `x + c (a + b)` rounded to Q12: what the two
    /// neighbours are off by, the constant's own residual times what it
    /// multiplies, and the rounding.
    fn lifted(self, neighbours: Line, c: f64) -> Line {
        Line {
            magnitude: self.magnitude + 2.0 * c.abs() * neighbours.magnitude,
            error: self.error
                + 2.0 * c.abs() * neighbours.error
                + 2.0 * neighbours.magnitude * residual(c)
                + HALF_UNIT,
        }
    }

    /// A scaling by `c`, whose Q24 constant is `shipped`'s and is halved after
    /// the product where `c` is half of it.
    fn scaled(self, c: f64, shipped: f64) -> Line {
        Line {
            magnitude: self.magnitude * c,
            error: self.error * c + self.magnitude * residual(shipped) * (c / shipped) + HALF_UNIT,
        }
    }
}

/// What one pass of the analysis over samples of at most `magnitude` puts into
/// a low-pass coefficient and into a high-pass one beyond the filter's own
/// value (F-11).
fn analysis_pass(magnitude: f64) -> [f64; 2] {
    let line = Line {
        magnitude,
        error: 0.0,
    };
    let high = line.lifted(line, ALPHA);
    let low = line.lifted(high, BETA);
    let high = high.lifted(low, GAMMA);
    let low = low.lifted(high, DELTA);
    [
        low.scaled(1.0 / K, 2.0 / K).error,
        high.scaled(K / 2.0, K).error,
    ]
}

/// The most one pass of the synthesis over coefficients of at most `magnitude`
/// puts into a sample beyond the filters' own value (F-7).
fn synthesis_pass(magnitude: f64) -> f64 {
    let line = Line {
        magnitude,
        error: 0.0,
    };
    let (low, high) = (line.scaled(K, K), line.scaled(2.0 / K, 2.0 / K));
    let low = low.lifted(high, DELTA);
    let high = high.lifted(low, GAMMA);
    let low = low.lifted(high, BETA);
    let high = high.lifted(low, ALPHA);
    low.error.max(high.error)
}

/// The bound for one tile-component, `levels` decompositions of samples of
/// `precision` bits.
pub struct Bound {
    levels: usize,
    /// The levels after which it is one sample wide and one high. What is
    /// decomposed past them is a line of one sample either way, which a pass
    /// leaves as it is, so a deeper sub-band's coefficient is the LL's here.
    still: usize,
    /// The largest level-shifted sample, and a part in sixty-four over it,
    /// which the errors worked out below never reach: the magnitudes a pass
    /// meets are the exact ones with those errors in them.
    peak: f64,
    norms: Norms,
}

impl Bound {
    /// For a tile-component of `extent` samples, across and down, or fewer.
    ///
    /// A level takes the even indices of a line, of which `n` consecutive ones
    /// have at most `ceil(n / 2)`, so a line of `n` is one sample after
    /// `ceil(log2(n))` levels wherever it stands.
    pub fn new(precision: u8, levels: u8, extent: (u32, u32)) -> Bound {
        let levels = usize::from(levels);
        let longest = extent.0.max(extent.1).max(1);
        let still = levels.min((u32::BITS - (longest - 1).leading_zeros()) as usize);
        Bound {
            levels,
            still,
            peak: 2f64.powi(i32::from(precision) - 1) * (1.0 + 1.0 / 64.0),
            norms: norms(still.max(1)),
        }
    }

    /// The sub-band whose filters a sub-band of `level` and `high` has: its
    /// own, or the LL of the level past which nothing is filtered.
    fn filtered(&self, level: usize, high: (bool, bool)) -> (usize, (bool, bool)) {
        if level > self.still {
            (self.still, (false, false))
        } else {
            (level, high)
        }
    }

    /// How far a coefficient of the fixed-point analysis may stand from the
    /// filters' own, in the plane's scale, for a sub-band of decomposition
    /// level `level` that is high-pass across, down, or both as `high` says.
    ///
    /// Each pass adds [`analysis_pass`]'s, and what it adds goes through the
    /// filters after it: a level's columns through its rows, and a level's LL
    /// through every level below.
    pub fn analysis(&self, level: usize, high: (bool, bool)) -> f64 {
        let (level, high) = self.filtered(level, high);
        let norm = |levels: usize, high: bool| self.norms.analysis[levels][usize::from(high)];
        let widest = norm(1, false).max(norm(1, true));
        let mut total = 0.0;
        for from in 1..=level {
            let entering = self.peak * norm(from - 1, false).powi(2);
            let columns = analysis_pass(entering);
            let rows = analysis_pass(entering * widest);
            total += if from == level {
                columns[usize::from(high.1)] * norm(1, high.0) + rows[usize::from(high.0)]
            } else {
                (columns[0] * norm(1, false) + rows[0])
                    * norm(level - from, high.0)
                    * norm(level - from, high.1)
            };
        }
        total
    }

    /// Every sub-band in F.3.1's order, the order a QCD's steps come in: its
    /// level, and which directions it is high-pass in.
    fn bands(&self) -> Vec<(usize, (bool, bool))> {
        let mut out = vec![(self.levels, (false, false))];
        for level in (1..=self.levels).rev() {
            out.extend([(true, false), (false, true), (true, true)].map(|high| (level, high)));
        }
        out
    }

    /// The most a decoded sample may be off by before its last rounding, for
    /// `steps` in [`Bound::bands`]' order ([`step`]).
    pub fn component(&self, steps: &[f64]) -> f64 {
        let bands = self.bands();
        assert_eq!(steps.len(), bands.len(), "a step a sub-band");
        let (mut from_steps, mut from_analysis) = (0.0, 0.0);
        for ((level, high), step) in bands.into_iter().zip(steps) {
            let (filters, sides) = self.filtered(level, high);
            let reach = |high: bool| self.norms.synthesis[filters][usize::from(high)];
            let weight = reach(sides.0) * reach(sides.1);
            // An index of zero drops up to a whole step; any other stands
            // within half of one of the middle the decoder takes.
            from_steps += weight * step;
            from_analysis += weight * (self.analysis(level, high) + HALF_UNIT);
        }
        // The synthesis's own roundings: a level's rows through its columns,
        // and its LL through every level above.
        let parity = |taps: &[f64], odd: usize| -> f64 {
            taps.iter().skip(odd).step_by(2).map(|t| t.abs()).sum()
        };
        let through = (0..2)
            .map(|odd| parity(&SYNTHESIS_LOW, odd) + 2.0 * parity(&SYNTHESIS_HIGH, odd))
            .fold(0.0, f64::max);
        let widest = self
            .norms
            .analysis
            .iter()
            .flatten()
            .fold(0.0, |a: f64, &b| a.max(b));
        let pass = synthesis_pass(self.peak * widest * widest + from_steps);
        let from_synthesis: f64 = (0..self.still)
            .map(|above| (pass * through + pass) * self.norms.synthesis[above][0].powi(2))
            .sum();
        from_steps + from_analysis + from_synthesis
    }
}

/// (E-3) without Table E.1's gain: the step of a sub-band whose QCD entry is
/// `exponent` and `mantissa`, in the plane's scale.
pub fn step(precision: u8, exponent: u8, mantissa: u16) -> f64 {
    2f64.powi(i32::from(precision) - i32::from(exponent)) * (1.0 + f64::from(mantissa) / 2048.0)
}

/// What three components' errors, [`Bound::component`]'s each, make of a red,
/// a green and a blue sample through the ICT and back.
///
/// The forward transform inverts (G-12) to (G-14), so what it adds is its
/// roundings and its constants' residuals; the inverse combines the three by
/// its own rows and adds its own. (G-13) prints its two multipliers to five
/// places, and a decoder's stand no further from the inverse of the forward
/// transform than those do.
pub fn through_the_ict(precision: u8, components: [f64; 3]) -> [f64; 3] {
    // The most two samples differ by, and the most a chrominance can be.
    let range = 2f64.powi(i32::from(precision)) * (1.0 + 1.0 / 64.0);
    let chrominance = range / 2.0;
    let luminance = 2.0 * HALF_UNIT + range * (residual(0.299) + residual(0.114));
    let forward = [
        luminance,
        luminance / 1.772 + HALF_UNIT + range * residual(1.0 / 1.772),
        luminance / 1.402 + HALF_UNIT + range * residual(1.0 / 1.402),
    ];
    let y = [0, 1, 2].map(|i| components[i] + forward[i]);
    let (from_blue, from_red) = (0.114 * 1.772 / 0.587, 0.299 * 1.402 / 0.587);
    let printed: f64 = (0.34413f64 - from_blue).abs() + (0.71414f64 - from_red).abs();
    [
        y[0] + 1.402 * y[2] + HALF_UNIT + chrominance * residual(1.402),
        y[0] + from_blue * y[1]
            + from_red * y[2]
            + 2.0 * HALF_UNIT
            + chrominance * (printed + 2f64.powi(-24)),
        y[0] + 1.772 * y[1] + HALF_UNIT + chrominance * residual(1.772),
    ]
}

/// The most two integers can differ by when the value one of them was rounded
/// from is within `error` of the other.
pub fn whole(error: f64) -> i32 {
    (error + 0.5).floor() as i32
}
