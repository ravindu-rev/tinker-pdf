//! Quality layers: what a coding pass is worth, and which layer it goes into
//! (`docs/design/jpx-encoder.md`, "Quality layers").
//!
//! T.800 says what a layer is (B.8) and leaves an encoder to say which passes
//! one holds. J.13.3 is where it describes an answer: a code-block's passes are
//! points of bytes against error, the ones worth stopping at are the points of
//! their upper convex hull, and one slope along every hull at once is the best
//! that many bytes can do. This is that, in integers: the points are
//! [`super::tier1::encoder::PassEnd`]'s, the hull is found by
//! cross-multiplying them, and a slope is a logarithm in 65 536ths of an
//! octave, so a layer holds the same passes on every target.

use super::tier1::encoder::PassEnd;
use super::tier2::Orientation;

/// An octave of a slope or a weight.
const OCTAVE: i64 = 1 << 16;

/// A place a code-block may stop at the end of a layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Candidate {
    /// The coding passes up to it, and the bytes they decode from.
    pub(crate) passes: u32,
    pub(crate) length: usize,
    /// What the passes since the candidate before it are worth a byte: the
    /// base-two logarithm of the error they take from the image over the bytes
    /// they cost. Never more than the candidate's before.
    pub(crate) slope: i64,
}

/// The points of `ends` on the upper convex hull of error taken away against
/// bytes, from none of either, each with its slope from the one before it plus
/// `weight`, which is what the block's own unit of error is worth to the image.
///
/// A pass that takes nothing away is never one, however short, and one that
/// takes something away in no bytes at all comes before every other.
pub(crate) fn hull(ends: &[PassEnd], weight: i64) -> Vec<Candidate> {
    /// A point: its passes, its bytes and the error taken away.
    type Point = (u32, i128, i128);
    let mut points: Vec<Point> = vec![(0, 0, 0)];
    let mut taken = 0i128;
    for (passes, end) in (1u32..).zip(ends) {
        taken += end.gain;
        let point = (passes, end.length as i128, taken);
        if points.last().is_some_and(|last| point.2 <= last.2) {
            continue;
        }
        while let [.., before, last] = &points[..] {
            // Under the line from the point before it to this one, or on it.
            // The error is under 2^79 and a length under 2^32.
            let under = (point.2 - last.2) * (last.1 - before.1)
                >= (last.2 - before.2) * (point.1 - last.1);
            if !under {
                break;
            }
            points.pop();
        }
        points.push(point);
    }
    let mut slope = i64::MAX;
    points
        .windows(2)
        .map(|pair| {
            let (from, to) = (pair[0], pair[1]);
            let (bytes, error) = ((to.1 - from.1) as u128, (to.2 - from.2) as u128);
            if bytes > 0 {
                // Each logarithm is rounded, so two slopes a hair apart could
                // change places.
                slope = slope.min(log2(error) - log2(bytes) + weight);
            }
            Candidate {
                passes: to.0,
                length: to.1 as usize,
                slope,
            }
        })
        .collect()
}

/// `log2(value)` in 65 536ths, for a value of at least one: its whole part
/// from where its top bit is, then a bit of the fraction for each time what is
/// left is squared, set when the square passes two.
pub(crate) fn log2(value: u128) -> i64 {
    debug_assert!(value > 0, "no logarithm of zero");
    let whole = value.max(1).ilog2();
    // One to two, with thirty-one bits after the point.
    let mut rest = if whole >= 31 {
        (value >> (whole - 31)) as u64
    } else {
        (value as u64) << (31 - whole)
    };
    let mut fraction = 0;
    for _ in 0..16 {
        rest = (rest * rest) >> 31;
        fraction <<= 1;
        if rest >> 32 != 0 {
            rest >>= 1;
            fraction |= 1;
        }
    }
    i64::from(whole) * OCTAVE + fraction
}

/// `log2` of the squared norm of the synthesis filter from each decomposition
/// level, 1 to 8, to the image, in 65 536ths: the low-pass one's, and the
/// high-pass one's. What a unit of error in one coefficient puts into the
/// samples along one direction (J.13.4.1).
type Norms = [[i64; 8]; 2];

/// The 5/3's, linearised, in T.800's own scale.
const NORMS_53: Norms = [
    [
        38_336, 95_645, 159_008, 223_992, 289_390, 354_891, 420_419, 485_953,
    ],
    [
        -31_224, -7_691, 43_603, 105_217, 169_746, 235_029, 300_501, 366_021,
    ],
];

/// The 9/7's, in the scale of the plane the encoder quantises, whose high-pass
/// coefficients leave out Table E.1's gain and whose synthesis puts it back.
const NORMS_97: Norms = [
    [
        63_910, 133_922, 201_409, 267_517, 333_203, 398_777, 464_323, 529_861,
    ],
    [
        69_284, 127_920, 200_282, 268_992, 335_466, 401_249, 466_848, 532_400,
    ],
];

/// `log2` of what a unit of squared error in one coefficient of a sub-band is
/// of squared error over the samples of its component, in 65 536ths.
pub(crate) fn band_weight(reversible: bool, orientation: Orientation, level: u8) -> i64 {
    let norms = if reversible { &NORMS_53 } else { &NORMS_97 };
    let along = |high: bool| {
        let row = &norms[usize::from(high)];
        match usize::from(level).checked_sub(1) {
            // No decomposition: the coefficient is the sample.
            None => 0,
            // Each level past the table's is another octave, which its last
            // entries are within a thousandth of.
            Some(at) => row
                .get(at)
                .copied()
                .unwrap_or(row[7] + (i64::from(level) - 8) * OCTAVE),
        }
    };
    let (across, down) = match orientation {
        Orientation::Ll => (false, false),
        Orientation::Hl => (true, false),
        Orientation::Lh => (false, true),
        Orientation::Hh => (true, true),
    };
    along(across) + along(down)
}

/// `log2` of what a unit of squared error in a sample of component `c` is over
/// the three samples the inverse component transform makes of it, in 65 536ths:
/// the squared norm of its column of (G-6) to (G-8), linearised, or of (G-12)
/// to (G-14). A component past the third is its own.
pub(crate) const fn component_weight(reversible: bool, c: usize) -> i64 {
    match (c, reversible) {
        // One of each of the three, either way.
        (0, _) => 103_872,
        // A quarter less of two of them and three quarters of the third.
        (1 | 2, true) => -35_427,
        (1, false) => 111_684,
        (2, false) => 85_706,
        _ => 0,
    }
}

/// `log2` of the square of a step of (E-3) without the band's gain, in sample
/// units, in 65 536ths.
pub(crate) fn step_weight(precision: u8, (exponent, mantissa): (u8, u16)) -> i64 {
    let whole = i64::from(precision) - i64::from(exponent) - 11;
    2 * (whole * OCTAVE + log2(2048 + u128::from(mantissa)))
}
