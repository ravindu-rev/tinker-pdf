//! The forward wavelet (T.800 F.4) against what the standard publishes for
//! it, against the inverse it has to undo, and against its own arithmetic
//! done without rounding.
//!
//! Three kinds of evidence, because the analysis lifts through the row walks
//! the synthesis lifts through and an inverse alone would let the two share a
//! mistake. J.4 prints a tile-component and every coefficient of its two-level
//! decomposition by both filters, and J.10 the coefficients of its nine
//! samples: numbers no code here made. The 5/3's inversion is exact over every
//! shape a tile-component takes. And the 9/7 is held to an `f64` transcription
//! of (F-11) within the residual worked from its roundings.

use super::irreversible::Bound;
use super::writer::Spec;
use crate::jpx::codestream::parse;
use crate::jpx::tier2::{layout_for_test, Orientation};
use crate::jpx::wavelet::{
    analyse, forward_level_shift, from_samples, into_samples, ladder, quantiser, Analysis, Arith,
    Band, Exact, Fixed, Plane, PLANE_BOUND,
};
use tinker_pdf_pool::Parallelism;

/// A plane of `samples`, `width` to a row, from `(x0, y0)`.
fn plane((x0, y0): (u32, u32), width: u32, samples: Vec<i32>) -> Plane {
    let height = samples.len() as u32 / width;
    assert_eq!(samples.len() as u32, width * height, "whole rows");
    Plane {
        x0,
        y0,
        width,
        height,
        samples,
    }
}

fn next(seed: &mut u64) -> u64 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    *seed
}

/// `count` values from `-bound` to `bound - 1`, every eighth of them at one
/// end or the other.
fn noise(seed: &mut u64, count: u32, bound: i32) -> Vec<i32> {
    (0..count)
        .map(|_| {
            let roll = next(seed);
            match roll % 16 {
                0 => -bound,
                1 => bound - 1,
                _ => ((roll >> 8) % (2 * bound as u64)) as i32 - bound,
            }
        })
        .collect()
}

// --- what T.800 publishes -------------------------------------------------

/// **J.10.5's samples analyse to J.10.4's coefficients**: nine samples in a
/// column, level-shifted by (G-1) at eight bits, one level of the 5/3.
#[test]
fn j10_5s_samples_analyse_to_j10_4s_coefficients() {
    let mut samples = plane((0, 0), 1, vec![101, 103, 104, 105, 96, 97, 96, 102, 109]);
    forward_level_shift(&mut samples, 8, false);
    let bands = analyse::<Exact>(from_samples(&samples), 1);
    let of = |orientation| -> Vec<i32> {
        bands
            .iter()
            .filter(|b| b.orientation == orientation)
            .flat_map(|b| b.plane.samples.iter().map(|v| v.sample()))
            .collect()
    };
    assert_eq!(of(Orientation::Ll), [-26, -22, -30, -32, -19]);
    assert_eq!(of(Orientation::Lh), [1, 5, 1, 0]);
    // One column wide from an even one: nothing is high-pass across.
    assert_eq!(of(Orientation::Hl), [0; 0]);
    assert_eq!(of(Orientation::Hh), [0; 0]);
}

/// Table J.3, "Source tile component samples": thirteen wide, seventeen high.
#[rustfmt::skip]
const TABLE_J3: [i32; 13 * 17] = [
     0,  1,  2,  3,  4,  5,  6,  7,  8,  9, 10, 11, 12,
     1,  1,  2,  3,  4,  5,  6,  7,  8,  9, 10, 11, 12,
     2,  2,  2,  3,  4,  5,  6,  7,  8,  9, 10, 11, 12,
     3,  3,  3,  4,  5,  5,  6,  7,  8,  9, 10, 11, 12,
     4,  4,  4,  5,  5,  6,  7,  8,  8,  9, 10, 11, 12,
     5,  5,  5,  5,  6,  7,  7,  8,  9, 10, 11, 12, 13,
     6,  6,  6,  6,  7,  7,  8,  9, 10, 10, 11, 12, 13,
     7,  7,  7,  7,  8,  8,  9,  9, 10, 11, 12, 13, 13,
     8,  8,  8,  8,  8,  9, 10, 10, 11, 12, 12, 13, 14,
     9,  9,  9,  9,  9, 10, 10, 11, 12, 12, 13, 14, 15,
    10, 10, 10, 10, 10, 11, 11, 12, 12, 13, 14, 14, 15,
    11, 11, 11, 11, 11, 12, 12, 13, 13, 14, 14, 15, 16,
    12, 12, 12, 12, 12, 13, 13, 13, 14, 15, 15, 16, 16,
    13, 13, 13, 13, 13, 13, 14, 14, 15, 15, 16, 17, 17,
    14, 14, 14, 14, 14, 14, 15, 15, 16, 16, 17, 17, 18,
    15, 15, 15, 15, 15, 15, 16, 16, 17, 17, 18, 18, 19,
    16, 16, 16, 16, 16, 16, 17, 17, 17, 18, 18, 19, 20,
];

/// One of J.4's printed sub-bands: its name's level and orientation, its
/// width and its coefficients.
type Printed = (u8, Orientation, u32, &'static [i32]);

/// Tables J.4 to J.10, the 9/7's sub-bands of Table J.3, "rounded to the
/// nearest integer".
#[rustfmt::skip]
const TABLES_J4_TO_J10: [Printed; 7] = [
    (2, Orientation::Ll, 4, &[
         1,  4,  8, 11,
         4,  5,  8, 11,
         8,  9, 11, 13,
        12, 12, 14, 16,
        15, 15, 17, 18,
    ]),
    (2, Orientation::Hl, 3, &[
        0, 0, 0,
        0, 0, 0,
        0, 0, 0,
        0, 0, 0,
        0, 0, 0,
    ]),
    (2, Orientation::Lh, 4, &[
        0, 0, 0, 0,
        0, 0, 0, 0,
        0, 0, 0, 0,
        0, 0, 0, 0,
    ]),
    (2, Orientation::Hh, 3, &[
        -1,  0, 0,
         0, -1, 0,
         0,  0, 0,
         0,  0, 0,
    ]),
    (1, Orientation::Hl, 6, &[
        0,  0,  0,  0,  0,  0,
        0,  0,  0,  0,  0,  0,
        0,  0,  0,  0,  0,  0,
        0, -1,  0,  0,  0,  0,
        0,  0,  0, -1,  0,  0,
        0,  0,  1,  1,  0, -1,
        0,  0,  0,  0,  0,  0,
        0,  0, -1, -1, -1,  0,
        0,  0,  0,  0,  0,  0,
    ]),
    (1, Orientation::Lh, 7, &[
        0, 0, 0,  0,  0, 0, 0,
        0, 0, 0, -1,  0, 0, 0,
        0, 0, 0,  0,  0, 1, 1,
        0, 0, 0,  0, -1, 1, 0,
        0, 0, 0,  0,  0, 0, 1,
        0, 0, 0,  0,  0, 0, 0,
        0, 0, 0,  0,  0, 0, 0,
        0, 0, 0,  0,  0, 0, 0,
    ]),
    (1, Orientation::Hh, 6, &[
        -1,  0,  0, 0,  0, 0,
         0,  0, -1, 0,  0, 0,
         0, -1,  1, 0,  0, 0,
         0,  0,  0, 0,  0, 1,
         0,  0,  0, 0, -1, 0,
         0,  0,  0, 0,  0, 0,
         0,  0, -1, 0, -1, 1,
         0,  0,  0, 0, -1, 0,
    ]),
];

/// Tables J.11 to J.17, the 5/3's.
#[rustfmt::skip]
const TABLES_J11_TO_J17: [Printed; 7] = [
    (2, Orientation::Ll, 4, &[
         0,  4,  8, 12,
         4,  5,  8, 12,
         8,  8, 11, 15,
        12, 12, 14, 18,
        16, 16, 18, 20,
    ]),
    (2, Orientation::Hl, 3, &[
        0, 0, 0,
        0, 1, 0,
        0, 1, 0,
        0, 0, 1,
        0, 0, 0,
    ]),
    (2, Orientation::Lh, 4, &[
        0, 0, 0, 0,
        0, 1, 1, 1,
        0, 0, 0, 0,
        0, 0, 0, 0,
    ]),
    (2, Orientation::Hh, 3, &[
        -1,  0, 0,
         0, -1, 0,
         0,  1, 0,
         0,  0, 0,
    ]),
    (1, Orientation::Hl, 6, &[
        0, 0, 0, 0,  0,  0,
        0, 0, 0, 0,  0,  0,
        0, 1, 0, 1,  0,  0,
        0, 0, 0, 0, -1,  1,
        0, 0, 0, 0,  1,  1,
        0, 0, 1, 1,  0, -1,
        0, 0, 1, 0,  1,  1,
        0, 0, 0, 0,  0,  0,
        0, 0, 0, 0,  0,  0,
    ]),
    (1, Orientation::Lh, 7, &[
        0, 0, 0, 0, 0, 0, 0,
        0, 0, 1, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 1, 1,
        0, 0, 1, 0, 0, 1, 1,
        0, 0, 0, 0, 1, 0, 2,
        0, 0, 0, 0, 0, 0, 1,
        0, 0, 0, 0, 0, 0, 1,
        0, 0, 0, 0, 1, 1, 0,
    ]),
    (1, Orientation::Hh, 6, &[
        0, 0, 0, 0,  0, 0,
        0, 0, 0, 0,  0, 0,
        0, 0, 1, 0,  1, 0,
        0, 0, 0, 0,  0, 1,
        0, 0, 0, 0,  0, 1,
        0, 0, 0, 1,  0, 0,
        0, 0, 0, 0,  0, 1,
        0, 0, 0, 0, -1, 0,
    ]),
];

/// The two directions `orientation` is high-pass in, across and down.
fn high(orientation: Orientation) -> (bool, bool) {
    match orientation {
        Orientation::Ll => (false, false),
        Orientation::Hl => (true, false),
        Orientation::Lh => (false, true),
        Orientation::Hh => (true, true),
    }
}

/// Table E.1's gain: two for each direction the band is high-pass in, which
/// T.800's coefficients carry and a 9/7 plane here does not.
fn gain(orientation: Orientation) -> f64 {
    let (across, down) = high(orientation);
    f64::from(1 << (u8::from(across) + u8::from(down)))
}

/// **J.4's worked decomposition, by both filters**: Table J.3's image to
/// Tables J.4 to J.17, coefficient for coefficient. The 5/3's are exact and
/// the 9/7's are to the nearest integer the standard prints.
#[test]
fn j_4s_tables_are_the_analysis_of_table_j_3() {
    let source = plane((0, 0), 13, TABLE_J3.to_vec());

    let reversible = analyse::<Exact>(from_samples(&source), 2);
    assert_eq!(reversible.len(), TABLES_J11_TO_J17.len());
    for (band, (level, orientation, width, printed)) in reversible.iter().zip(TABLES_J11_TO_J17) {
        assert_eq!((band.level, band.orientation), (level, orientation));
        assert_eq!(band.plane.width, width);
        let got: Vec<i32> = band.plane.samples.iter().map(|v| v.sample()).collect();
        assert_eq!(got, printed, "{level}{orientation:?}, 5/3");
    }

    let irreversible = analyse::<Fixed>(from_samples(&source), 2);
    assert_eq!(irreversible.len(), TABLES_J4_TO_J10.len());
    for (band, (level, orientation, width, printed)) in irreversible.iter().zip(TABLES_J4_TO_J10) {
        assert_eq!((band.level, band.orientation), (level, orientation));
        assert_eq!(band.plane.width, width);
        let got: Vec<i32> = band
            .plane
            .samples
            .iter()
            .map(|v| (f64::from(v.q12()) / 4096.0 * gain(orientation)).round() as i32)
            .collect();
        assert_eq!(got, printed, "{level}{orientation:?}, 9/7");
    }
}

// --- the shape of a decomposition -----------------------------------------

/// A tile-component's corner coordinates: every parity, and every residue of
/// four so that the level below starts at either parity too.
const ORIGINS: [u32; 5] = [0, 1, 2, 3, 6];

/// Widths and heights, one sample among them.
const EXTENTS: [u32; 7] = [1, 2, 3, 4, 5, 9, 14];

/// Every origin, extent and level count the shape tests walk, as
/// `(x0, y0, width, height, levels)`.
fn shapes() -> impl Iterator<Item = (u32, u32, u32, u32, u8)> {
    ORIGINS.into_iter().flat_map(|x0| {
        ORIGINS.into_iter().flat_map(move |y0| {
            EXTENTS.into_iter().flat_map(move |width| {
                EXTENTS
                    .into_iter()
                    .flat_map(move |height| (0..=5).map(move |n| (x0, y0, width, height, n)))
            })
        })
    })
}

/// **Every sub-band stands on (B-15)'s rectangle**, in F.3.1's order.
///
/// `tbx0 = ceil((tcx0 - 2^(nb-1) xob) / 2^nb)`, and the same down and at the
/// far corner, with Table B.1's offsets; a band no sample falls in is empty.
#[test]
fn every_band_is_on_b_15s_rectangle() {
    let ceil_div = |a: i64, b: i64| (a + b - 1).div_euclid(b);
    for (x0, y0, width, height, levels) in shapes() {
        let count = (width * height) as usize;
        let bands = analyse::<Exact>(
            from_samples(&plane((x0, y0), width, vec![0; count])),
            levels,
        );
        let mut order = vec![(levels, Orientation::Ll)];
        for level in (1..=levels).rev() {
            order.extend(
                [Orientation::Hl, Orientation::Lh, Orientation::Hh].map(|band| (level, band)),
            );
        }
        let got: Vec<(u8, Orientation)> = bands.iter().map(|b| (b.level, b.orientation)).collect();
        assert_eq!(got, order);
        let mut held = 0;
        for band in &bands {
            let nb = i64::from(band.level);
            let (across, down) = high(band.orientation);
            let edge = |at: u32, high: bool| {
                // A band of level 0 is the component itself, with no offset.
                let offset = if high { 1i64 << (nb - 1) } else { 0 };
                ceil_div(i64::from(at) - offset, 1 << nb)
            };
            let at = &band.plane;
            assert_eq!(
                [at.x0, at.y0, at.x0 + at.width, at.y0 + at.height].map(i64::from),
                [
                    edge(x0, across),
                    edge(y0, down),
                    edge(x0 + width, across),
                    edge(y0 + height, down)
                ],
                "{}{:?} of ({x0}, {y0}) {width}x{height}",
                band.level,
                band.orientation
            );
            assert_eq!(at.samples.len(), (at.width * at.height) as usize);
            held += at.samples.len();
        }
        assert_eq!(held, count, "critically sampled");
    }
}

// --- the 5/3 --------------------------------------------------------------

/// `bands` through the decoder: the tile Annex B lays out for a component on
/// `(x0, y0)` to `(x1, y1)`, each code-block filled with its coefficients as
/// tier-1 would leave them, and the decoder's own ladder up it.
fn up_the_ladder((x0, y0, x1, y1): (u32, u32, u32, u32), bands: &[Band<Exact>]) -> Vec<i32> {
    let levels = (bands.len() / 3) as u8;
    let headers = Spec {
        xsiz: x1,
        ysiz: y1,
        xosiz: x0,
        yosiz: y0,
        xtsiz: x1,
        ytsiz: y1,
        levels,
        // Blocks of eight, so a band is several of them.
        xcb: 1,
        ycb: 1,
        ..Spec::default()
    }
    .codestream(&[]);
    let mut stream = parse(&headers).expect("the headers parse");
    // Room in (E-2)'s Mb for a coefficient of any size here.
    for step in &mut stream.qcd.steps {
        *step = (27, 0);
    }
    let mb = u32::from(stream.qcd.guard_bits) + 27 - 1;
    let (mut tile, _) = layout_for_test(&stream, 0).expect("the tile lays out");
    let mut analysed = bands.iter();
    for resolution in &mut tile.components[0].resolutions {
        for band in &mut resolution.bands {
            let from = analysed.next().expect("a band of the analysis for each");
            let at = &from.plane;
            assert_eq!(band.orientation, from.orientation);
            assert_eq!(
                (band.x0, band.y0, band.x1, band.y1),
                (at.x0, at.y0, at.x0 + at.width, at.y0 + at.height)
            );
            for block in band.precincts.iter_mut().flat_map(|p| &mut p.blocks) {
                let values: Vec<i32> = (block.y0..block.y1)
                    .flat_map(|y| (block.x0..block.x1).map(move |x| (x, y)))
                    .map(|(x, y)| at.at(x - at.x0, y - at.y0).sample())
                    .collect();
                let largest = values.iter().map(|v| v.unsigned_abs()).max();
                let planes = largest.map_or(0, |m| 32 - m.leading_zeros());
                block.planes = planes as u8;
                block.zero_planes = (mb - planes) as u8;
                block.passes = (3 * planes).saturating_sub(2);
                block.half_planes = vec![0; values.len()];
                block.coefficients = values;
            }
        }
    }
    assert!(analysed.next().is_none(), "every band was placed");
    let mut clamped = false;
    let plane = ladder::<Exact>(
        &stream,
        &tile,
        0,
        0,
        None,
        &Parallelism::Serial,
        &mut clamped,
    )
    .expect("the ladder");
    assert!(!clamped);
    into_samples(plane).samples
}

/// **The 5/3 is undone to the bit by the decoder**, at every parity of origin
/// and size and from no level to five, one-sample rows and columns among them.
///
/// Seventeen bits a sample, which is what sixteen through the RCT makes.
#[test]
fn the_5_3_analysis_is_inverted_exactly_by_the_ladder() {
    let mut seed = 0x0053_4C41_4446_5552;
    let mut ran = 0;
    for (x0, y0, width, height, levels) in shapes() {
        let samples = noise(&mut seed, width * height, 1 << 16);
        let bands = analyse::<Exact>(
            from_samples(&plane((x0, y0), width, samples.clone())),
            levels,
        );
        assert_eq!(
            up_the_ladder((x0, y0, x0 + width, y0 + height), &bands),
            samples,
            "({x0}, {y0}) {width}x{height}, {levels} levels"
        );
        ran += 1;
    }
    assert_eq!(ran, 5 * 5 * 7 * 7 * 6, "every shape");
}

// --- the 9/7 --------------------------------------------------------------

/// Table F.4 as it is printed: each of (F-11)'s four lifting steps adds.
const ALPHA: f64 = -1.586134342059924;
const BETA: f64 = -0.052980118572961;
const GAMMA: f64 = 0.882911075530934;
const DELTA: f64 = 0.443506852043971;
const K: f64 = 1.230174104914001;

/// F.4.8.2 along one line from absolute index `i0`, as (F-11) writes it, in
/// the standard's own scale: four lifting steps and the two scalings, over a
/// line extended by reflecting an index at its two ends (F.4.7). F.4.6 takes a
/// lone sample as it is at an even index and doubles it at an odd one.
fn forward_97(line: &mut [f64], i0: u32) {
    let n = line.len() as i64;
    if n == 1 {
        if i0 % 2 == 1 {
            line[0] *= 2.0;
        }
        return;
    }
    let reflect = |k: i64| -> usize {
        let within = k.rem_euclid(2 * (n - 1));
        within.min(2 * (n - 1) - within) as usize
    };
    // The odd samples of the signal are at the line's indices of this parity.
    let odd = i64::from((i0 + 1) % 2);
    for (first, c) in [
        (odd, ALPHA),
        (1 - odd, BETA),
        (odd, GAMMA),
        (1 - odd, DELTA),
    ] {
        for k in (first..n).step_by(2) {
            line[k as usize] += c * (line[reflect(k - 1)] + line[reflect(k + 1)]);
        }
    }
    for (k, v) in line.iter_mut().enumerate() {
        *v = if k as i64 % 2 == odd { *v * K } else { *v / K };
    }
}

/// One decomposition of `samples` on `(x0, y0)`, `width` to a row, as F.4.2
/// draws it: every column, then every row, then each coefficient to its band
/// by the parity of its place. The four bands, by `(high across, high down)`.
fn forward_2d(samples: &[f64], (x0, y0): (u32, u32), (width, height): (u32, u32)) -> [Vec<f64>; 4] {
    let mut plane = samples.to_vec();
    for x in 0..width as usize {
        let mut column: Vec<f64> = plane
            .iter()
            .skip(x)
            .step_by(width as usize)
            .copied()
            .collect();
        forward_97(&mut column, y0);
        for (y, v) in column.into_iter().enumerate() {
            plane[y * width as usize + x] = v;
        }
    }
    for row in plane.chunks_mut(width as usize) {
        forward_97(row, x0);
    }
    let mut bands: [Vec<f64>; 4] = Default::default();
    for y in 0..height {
        for x in 0..width {
            let band = ((x0 + x) % 2 + 2 * ((y0 + y) % 2)) as usize;
            bands[band].push(plane[(y * width + x) as usize]);
        }
    }
    bands
}

/// Holds a decomposition of `samples` by the shipped 9/7 to the same one done
/// without rounding, within the residual [`Bound::analysis`] works out, and
/// returns the largest share of it any coefficient used.
fn tracks(at: (u32, u32), width: u32, samples: Vec<i32>, precision: u8, levels: u8) -> f64 {
    let extent = (width, samples.len() as u32 / width);
    let bound = Bound::new(precision, levels, extent);
    let mut reference: Vec<f64> = samples.iter().map(|&v| f64::from(v)).collect();
    let source = plane(at, width, samples);
    let (mut origin, mut extent) = (at, (width, source.height));
    let fixed = analyse::<Fixed>(from_samples(&source), levels);
    let find = |level: u8, orientation: Orientation| {
        fixed
            .iter()
            .find(|b| (b.level, b.orientation) == (level, orientation))
            .expect("the band")
    };
    let mut used = 0.0f64;
    let mut compare = |level: u8, orientation: Orientation, want: &[f64]| {
        let band = find(level, orientation);
        let allowed = bound.analysis(usize::from(level), high(orientation)) * gain(orientation);
        assert_eq!(band.plane.samples.len(), want.len());
        for (k, (got, want)) in band.plane.samples.iter().zip(want).enumerate() {
            let got = f64::from(got.q12()) / 4096.0 * gain(orientation);
            // At no level the plane is the samples and there is no rounding
            // to allow for.
            let off = (got - want).abs();
            assert!(
                off <= allowed,
                "{level}{orientation:?} coefficient {k} of {width}x{} at {at:?}: {got} is {off} \
                 from {want}, past {allowed}",
                source.height
            );
            if allowed > 0.0 {
                used = used.max(off / allowed);
            }
        }
    };
    for level in 1..=levels {
        if extent.0 == 0 || extent.1 == 0 {
            break;
        }
        let [ll, hl, lh, hh] = forward_2d(&reference, origin, extent);
        compare(level, Orientation::Hl, &hl);
        compare(level, Orientation::Lh, &lh);
        compare(level, Orientation::Hh, &hh);
        let far = (origin.0 + extent.0, origin.1 + extent.1);
        origin = (origin.0.div_ceil(2), origin.1.div_ceil(2));
        extent = (far.0.div_ceil(2) - origin.0, far.1.div_ceil(2) - origin.1);
        reference = ll;
    }
    compare(levels, Orientation::Ll, &reference);
    used
}

/// **The fixed-point 9/7 is (F-11) within its own residual**: every rounding
/// of the Q12 plane and every constant's, and nothing else, at one, eight,
/// twelve and sixteen bits, over the shapes a tile-component takes.
///
/// The residual is worked out in `tests/jpx_support/bound.rs` from the
/// standard's numbers. At eight bits and five levels it is a twentieth of a
/// sample unit, against coefficients of hundreds, so a wrong constant, sign,
/// gain or extension is far outside it.
#[test]
fn the_fixed_point_9_7_analysis_tracks_an_f64_reference() {
    let mut seed = 0x3937_464C_4F41_5421;
    let mut used = 0.0f64;
    for (at, (x0, y0, width, height, levels)) in shapes().enumerate() {
        // Every shape at one precision, the precisions in turn.
        let precision = [1u8, 8, 12, 16][at % 4];
        let samples = noise(&mut seed, width * height, 1 << (precision - 1));
        used = used.max(tracks((x0, y0), width, samples, precision, levels));
    }
    for precision in [8, 16] {
        for (x0, y0) in [(0, 0), (1, 3)] {
            let samples = noise(&mut seed, 97 * 71, 1 << (precision - 1));
            used = used.max(tracks((x0, y0), 97, samples, precision, 5));
        }
    }
    // The residual is a worst case and noise is not, but a bound nothing came
    // near would hold nothing.
    assert!(
        (0.02..1.0).contains(&used),
        "the nearest a coefficient came to its residual was {used} of it"
    );
}

/// The plane never leaves its `i32`, or the bound the header proves for what
/// enters a pass, on the inputs that push it furthest: samples at the two ends
/// of sixteen bits, signed as Table J.1's filters are about one place across
/// and down, so that every tap adds. `plane_entry` asserts each intermediate.
#[test]
fn the_9_7_analysis_of_sixteen_bits_stays_in_its_plane() {
    let low = [1, -1, -1, 1, 1, 1, -1, -1, 1];
    let high = [1, 1, -1, -1, 1, -1, -1, 1, 1];
    let mut largest = 0;
    for across in [low, high] {
        for down in [low, high] {
            for (x0, y0) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
                let samples = (0..45 * 45)
                    .map(|k| {
                        let sign = across[(k % 45) % 9] * down[(k / 45) % 9];
                        // -2^15 and 2^15 - 1, the ends of the range.
                        if sign < 0 {
                            -32_768
                        } else {
                            32_767
                        }
                    })
                    .collect();
                for band in analyse::<Fixed>(from_samples(&plane((x0, y0), 45, samples)), 5) {
                    let peak = band.plane.samples.iter().map(|v| v.q12().unsigned_abs());
                    largest = largest.max(peak.max().unwrap_or(0));
                }
            }
        }
    }
    let proved = (1.3804f64 * 1.3804 * f64::from(1u32 << 27)) as u32;
    assert!(largest <= proved, "{largest} past {proved}");
    assert!(i64::from(proved) < PLANE_BOUND);
    // The pattern is the filter's own, so it does reach the filter's norm.
    assert!(largest > proved / 10 * 9, "{largest} of {proved}");
}

// --- E.2 --------------------------------------------------------------------

/// **(E-9) at every step a QCD can carry**: `sign(a) floor(|a| / step)`, with
/// the coefficient and the step of (E-3) and (E-4) as one fraction of
/// integers, at the entries either side of where the index changes.
///
/// A quantiser that rounded to the nearest index instead would stand inside
/// the bound on what a decode is off by, since the decoder's half step takes it
/// back, and lose the dead zone about zero that (E-9) has. So it is asked for
/// the index itself.
#[test]
fn the_quantiser_is_e_9s_floor_at_every_step_a_qcd_can_carry() {
    for precision in 1..=16u8 {
        // The largest entry the analysis makes at this precision.
        let most = (1.9054 * f64::from(1u32 << (precision + 11))) as i64;
        for exponent in 0..=31u8 {
            for mantissa in [0u16, 1, 1000, 2047] {
                // `|a| / step`, with the band's gain in both and so in
                // neither: `|entry| 2^-12` over `2^(R - exponent) (2048 +
                // mantissa) / 2048`.
                let over = |entry: i64| u128::from(entry.unsigned_abs()) << (exponent + 11);
                let under = (2048 + u128::from(mantissa)) << (precision + 12);
                let index = quantiser(precision, (exponent, mantissa));
                let mut entries = vec![0, 1, most - 1, most];
                for multiple in [1, 2, 3, 100] {
                    // The first entry of the `multiple`th step.
                    let first = (multiple * under).div_ceil(1 << (exponent + 11));
                    entries.extend([first as i64 - 1, first as i64]);
                }
                for entry in entries.into_iter().filter(|&entry| entry <= most) {
                    let want = (over(entry) / under) as i64;
                    assert!(want < 1 << exponent, "{want} past 2^{exponent}");
                    for sign in [1, -1] {
                        assert_eq!(
                            i64::from(index(Fixed::dyadic(sign * entry, -12))),
                            sign * want,
                            "{precision} bits, step ({exponent}, {mantissa}), entry {entry}"
                        );
                    }
                }
            }
        }
    }
}

// --- G.1 --------------------------------------------------------------------

/// (G-1): an unsigned sample loses half its range and a signed one nothing.
#[test]
fn the_level_shift_centres_an_unsigned_component_and_leaves_a_signed_one() {
    for precision in 1..=16u8 {
        let half = 1i32 << (precision - 1);
        let mut unsigned = plane((0, 0), 1, vec![0, half, 2 * half - 1]);
        forward_level_shift(&mut unsigned, precision, false);
        assert_eq!(unsigned.samples, [-half, 0, half - 1]);
        let mut signed = plane((0, 0), 1, vec![-half, 0, half - 1]);
        forward_level_shift(&mut signed, precision, true);
        assert_eq!(signed.samples, [-half, 0, half - 1]);
    }
}

/// An empty tile-component decomposes to empty bands and nothing else.
#[test]
fn a_plane_of_no_samples_is_bands_of_none() {
    fn empty<A: Analysis>() {
        for (width, height) in [(0, 0), (0, 5), (5, 0)] {
            let bands = analyse::<A>(
                Plane {
                    x0: 3,
                    y0: 4,
                    width,
                    height,
                    samples: Vec::new(),
                },
                3,
            );
            assert_eq!(bands.len(), 10);
            assert!(bands.iter().all(|b| b.plane.samples.is_empty()));
        }
    }
    empty::<Exact>();
    empty::<Fixed>();
}
