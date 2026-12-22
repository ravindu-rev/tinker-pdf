//! Tier-1's encoder against what T.800 publishes for it.
//!
//! J.10.3 and J.10.4 print, for each of J.10's two code-blocks, the bit-planes
//! and passes its packet header signals, the bytes, every decision they decode
//! to with its context's label (Tables J.22 and J.23), and the coefficients.
//! The decoder's tests read that from the bytes; these read it from the
//! coefficients. Nothing here is a round trip: the standard's numbers go in
//! and the standard's bytes are asked for, which is what holds the contexts
//! that the encoder and the decoder form through the same functions (gap 17's
//! limit, `tier1::encoder`'s header).

use crate::jpx::codestream::parse;
use crate::jpx::rate::{band_weight, component_weight, hull, log2, step_weight, Candidate};
use crate::jpx::tier1::encoder::{
    encode_code_block, encode_measured, run_passes, Decisions, PassEnd,
};
use crate::jpx::tier1::{decode_code_block, initial_contexts, pass_at, CodingStyle, Decoded, Pass};
use crate::jpx::tier2::{decode_tiles, Orientation, Segment};
use crate::jpx::{
    jpx_encode, JpxCoding, JpxColour, JpxGrid, JpxOptions, JpxSource, JpxStep, JpxSteps, Refusal,
};

/// J.10.1: "There are 2 guard bits".
const GUARD_BITS: u32 = 2;

/// One of J.10's code-blocks, as J.10 publishes it.
struct Published {
    /// What J.10.4 calls it.
    name: &'static str,
    /// J.10.4's coefficients, one column of them.
    coefficients: &'static [i32],
    orientation: Orientation,
    /// J.10.1's exponent for the sub-band: 8 for LL and 9 for LH, of
    /// "{8, 9, 9, 10}".
    exponent: u32,
    /// Tables J.20 and J.21: the zero bit-planes, and the coding passes.
    zero_planes: u32,
    passes: u32,
    /// J.10.4's bytes.
    bytes: &'static [u8],
    /// Tables J.22 and J.23, a context label and a bit a row.
    decisions: &'static [(usize, u8)],
}

const J10: [Published; 2] = [
    Published {
        name: "the low-pass coefficients of the first packet",
        coefficients: &[-26, -22, -30, -32, -19],
        orientation: Orientation::Ll,
        exponent: 8,
        zero_planes: 3,
        passes: 16,
        bytes: &[0x01, 0x8F, 0x0D, 0xC8, 0x75, 0x5D],
        decisions: &[
            // The run, the fourth coefficient's place in it and its sign; then
            // the fifth.
            (17, 1),
            (18, 1),
            (18, 1),
            (9, 1),
            (3, 0),
            // The third and the fifth in the significance pass.
            (3, 1),
            (10, 0),
            (3, 1),
            (10, 0),
            // The fourth refined.
            (15, 0),
            // The first and the second in the cleanup pass.
            (0, 1),
            (9, 1),
            (4, 1),
            (10, 0),
            // Four planes in which all five are refined.
            (15, 1),
            (15, 0),
            (15, 1),
            (16, 0),
            (15, 0),
            (16, 0),
            (16, 1),
            (16, 1),
            (16, 0),
            (16, 0),
            (16, 1),
            (16, 1),
            (16, 1),
            (16, 0),
            (16, 1),
            (16, 0),
            (16, 0),
            (16, 0),
            (16, 0),
            (16, 1),
        ],
    },
    Published {
        name: "the vertical high-pass coefficients of the second packet",
        coefficients: &[1, 5, 1, 0],
        orientation: Orientation::Lh,
        exponent: 9,
        zero_planes: 7,
        passes: 7,
        bytes: &[0x0F, 0xB1, 0x76],
        decisions: &[
            (17, 1),
            (18, 0),
            (18, 1),
            (9, 0),
            (3, 0),
            (0, 0),
            (3, 0),
            (3, 0),
            (14, 0),
            (0, 0),
            (3, 1),
            (10, 0),
            (3, 1),
            (10, 0),
            (3, 0),
            (16, 1),
        ],
    },
];

impl Published {
    /// The bit-planes the block codes: (E-2)'s `Mb`, less the zero ones the
    /// packet header signals.
    fn planes(&self) -> u32 {
        GUARD_BITS + self.exponent - 1 - self.zero_planes
    }
}

/// **J.10.4's coefficients encode to J.10.4's bytes**, in the sixteen and the
/// seven passes Tables J.20 and J.21 signal, at the bit-planes J.10's QCD and
/// packet headers leave.
#[test]
fn j10_4s_coefficients_encode_to_j10s_code_block_bytes() {
    for block in &J10 {
        // The planes the headers give are the ones the largest magnitude
        // needs, so an encoder that finds them itself finds these.
        let largest = block.coefficients.iter().map(|c| c.unsigned_abs()).max();
        assert_eq!(
            Some(block.planes()),
            largest.map(|m| 32 - m.leading_zeros()),
            "{}",
            block.name
        );
        let (bytes, passes) = encode_code_block(
            block.coefficients,
            1,
            block.coefficients.len(),
            block.planes(),
            block.orientation,
            CodingStyle::default(),
        );
        assert_eq!(passes, block.passes, "{}: coding passes", block.name);
        assert_eq!(bytes, block.bytes, "{}", block.name);
    }
}

/// A record of the decisions the passes make.
#[derive(Default)]
struct Record(Vec<(usize, u8)>);

impl Decisions for Record {
    fn decide(&mut self, context: usize, decision: u8) {
        self.0.push((context, decision));
    }

    fn restart(&mut self) {}
}

/// **Every decision is the one Tables J.22 and J.23 print**, context label
/// and bit, in order.
///
/// The bytes alone pin a decision only through the coder's state, and two
/// contexts in one state code alike. These rows name the labels, which are
/// Annex D's own and this crate's: a neighbourhood sent to the wrong context
/// of Table D.1, D.3 or D.4 is a wrong number here whatever it codes to.
#[test]
fn j10_4s_decisions_are_tables_j22_and_j23s() {
    for block in &J10 {
        let mut record = Record::default();
        run_passes(
            block.coefficients,
            1,
            block.coefficients.len(),
            block.planes(),
            block.orientation,
            CodingStyle::default(),
            &mut record,
            |_, _| {},
        );
        assert_eq!(record.0, block.decisions, "{}", block.name);
    }
}

/// T.800 Table D.6: "Example of sub-bit-plane coding order and significance
/// propagation", the coefficients 10, 1, 3 and −7 in one column. The table
/// says in which pass each bit is coded, and prints the bit.
#[test]
fn table_d6s_column_is_coded_in_the_passes_the_table_gives() {
    // The table's rows, a pass each: `(row, bit)` for every cell filled in,
    // the coefficients numbered from the top. A `1` with a sign beside it is
    // a coefficient becoming significant.
    let rows: [&[(usize, u8)]; 10] = [
        // Cleanup: 1+ 0 0 0
        &[(0, 1), (1, 0), (2, 0), (3, 0)],
        // Significance, refinement, cleanup.
        &[(1, 0)],
        &[(0, 0)],
        &[(2, 0), (3, 1)],
        &[(1, 0), (2, 1)],
        &[(0, 1), (3, 1)],
        &[],
        &[(1, 1)],
        &[(0, 0), (2, 1), (3, 1)],
        &[],
    ];
    let values = [10i32, 1, 3, -7];
    // What each pass coded, read off the state it left: a coefficient's σ and
    // π before and after say which pass took it, and the bit is its
    // magnitude's in that pass's plane.
    let mut before = [(false, false, false, false); 4];
    let mut coded: Vec<Vec<(usize, u8)>> = Vec::new();
    let passes = run_passes(
        &values,
        1,
        4,
        4,
        Orientation::Ll,
        CodingStyle::default(),
        &mut Record::default(),
        |i, block| {
            let (pass, plane) = pass_at(i, 4);
            let mut took = Vec::new();
            for (row, flags) in before.iter_mut().enumerate() {
                let (significant, _, visited, _) = *flags;
                *flags = block.flags_at(0, row);
                let coded = match pass {
                    Pass::Significance => flags.2,
                    Pass::Refinement => significant && !visited,
                    Pass::Cleanup => !significant && !visited,
                };
                if coded {
                    let bit = (values[row].unsigned_abs() >> plane) & 1;
                    took.push((row, bit as u8));
                }
            }
            coded.push(took);
        },
    );
    assert_eq!(passes, 10, "Table D.6's ten rows");
    for (i, (got, want)) in coded.iter().zip(rows).enumerate() {
        assert_eq!(got, want, "pass {i}");
    }
}

/// A block of zeros has no planes and is no passes and no bytes: a packet
/// leaves it out (B.10.4) rather than coding it.
#[test]
fn a_block_of_no_planes_is_not_coded() {
    assert_eq!(
        encode_code_block(&[0; 12], 4, 3, 0, Orientation::Hh, CodingStyle::default()),
        (Vec::new(), 0)
    );
}

// --- what a pass is worth (D.4.3, J.13.3, J.13.4) --------------------------

fn next(seed: &mut u64) -> u64 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    *seed
}

/// `count` coefficients like a sub-band's: mostly small, a few large, within
/// `planes` bits.
fn coefficients(seed: &mut u64, count: usize, planes: u32) -> Vec<i32> {
    (0..count)
        .map(|_| {
            let roll = next(seed);
            let magnitude =
                ((roll >> 20) as i32 & ((1 << planes) - 1)) >> (roll % u64::from(planes));
            if roll >> 63 == 1 {
                -magnitude
            } else {
                magnitude
            }
        })
        .collect()
}

/// The first `passes` coding passes of a code-block decoded from `bytes`.
fn decoded(bytes: &[u8], (w, h): (usize, usize), passes: u32, orientation: Orientation) -> Decoded {
    decode_code_block(
        &Segment::single(bytes, passes),
        w as u32,
        h as u32,
        passes,
        orientation,
        CodingStyle::default(),
        &mut initial_contexts(),
        &mut u64::MAX.clone(),
    )
    .expect("the block decodes")
}

/// The squared error that decoding `passes` passes takes away from `values`,
/// in quarters of a squared step: a decoder's own coefficients put back by
/// (E-6), or (E-7) and (E-8), against where each value is.
fn taken_away(values: &[i32], planes: u32, got: &Decoded, reversible: bool) -> i128 {
    let missing = planes - got.planes;
    values
        .iter()
        .zip(got.coefficients.iter().zip(&got.half_planes))
        .map(|(&value, (&coefficient, &half))| {
            let place = missing + u32::from(half);
            let known = i128::from(coefficient.unsigned_abs()) << missing;
            // In half steps: an irreversible index is a coefficient anywhere in
            // its step, taken to be in the middle of it.
            let rebuilt = match (known, place) {
                (0, _) => 0,
                (_, 0) if reversible => 2 * known,
                _ => 2 * known + (1 << place),
            };
            let at = 2 * i128::from(value.unsigned_abs()) + i128::from(!reversible && value != 0);
            at * at - (at - rebuilt) * (at - rebuilt)
        })
        .sum()
}

/// **Every pass decodes from its own length and from no less** (D.4.3), and is
/// worth the error it takes away: over code-blocks of several shapes and every
/// orientation, each prefix the encoder names decodes to what the whole
/// codeword does at that many passes, the prefix a byte shorter does not, and
/// the gains add up to what the decoder's own reconstruction gains.
#[test]
fn every_pass_decodes_from_its_own_length_and_gains_what_it_says() {
    let mut seed = 0x5041_5353_454E_4453;
    let mut cut = 0;
    for (k, shape) in [(1, 1), (4, 4), (7, 5), (16, 16), (32, 8), (3, 40)]
        .into_iter()
        .cycle()
        .take(48)
        .enumerate()
    {
        let orientation = [
            Orientation::Ll,
            Orientation::Hl,
            Orientation::Lh,
            Orientation::Hh,
        ][k % 4];
        let values = coefficients(&mut seed, shape.0 * shape.1, 1 + k as u32 % 13);
        let largest = values.iter().map(|v| v.unsigned_abs()).max().unwrap_or(0);
        let planes = 32 - largest.leading_zeros();
        let reversible = k % 3 != 0;
        let (bytes, ends) =
            encode_measured(&values, shape.0, shape.1, planes, orientation, reversible);
        // The same codeword as with nothing measured.
        let style = CodingStyle::default();
        let (plain, passes) =
            encode_code_block(&values, shape.0, shape.1, planes, orientation, style);
        assert_eq!((&bytes, ends.len()), (&plain, passes as usize));
        assert_eq!(ends.last().map_or(0, |end| end.length), bytes.len());

        let mut gained = 0;
        for (n, end) in (1u32..).zip(&ends) {
            let whole = decoded(&bytes, shape, n, orientation);
            assert_eq!(
                decoded(&bytes[..end.length], shape, n, orientation),
                whole,
                "block {k}: {n} passes from {} bytes",
                end.length
            );
            if n < passes && end.length > 0 {
                assert_ne!(
                    decoded(&bytes[..end.length - 1], shape, n, orientation),
                    whole,
                    "block {k}: {n} passes from a byte less"
                );
                cut += 1;
            }
            gained += end.gain;
            assert_eq!(
                gained,
                taken_away(&values, planes, &whole, reversible),
                "block {k}: the error {n} passes take away"
            );
        }
    }
    assert!(cut > 500, "only {cut} lengths tried a byte short");
}

/// The points of `ends` on their upper convex hull, found from what a hull is:
/// a point no other reaches as far in as few bytes, and no line between two
/// others passes over or through. Of passes that end at one point, the first.
fn hull_by_definition(ends: &[PassEnd]) -> Vec<u32> {
    let mut points = vec![(0i128, 0i128)];
    for end in ends {
        let taken = points[points.len() - 1].1 + end.gain;
        points.push((end.length as i128, taken));
    }
    let on_it = |k: usize| {
        let (bytes, taken) = points[k];
        let beaten = points.iter().enumerate().any(|(j, &(b, t))| {
            j != k && b <= bytes && (t > taken || (t == taken && (b < bytes || j < k)))
        });
        let under = points.iter().any(|&(b0, t0)| {
            points.iter().any(|&(b1, t1)| {
                b0 < bytes
                    && bytes < b1
                    && t0 * (b1 - bytes) + t1 * (bytes - b0) >= taken * (b1 - b0)
            })
        });
        !beaten && !under
    };
    (1..points.len())
        .filter(|&k| on_it(k))
        .map(|k| k as u32)
        .collect()
}

/// A slope the encoder gives in 65 536ths of an octave, as `f64` has it.
fn slope_of(from: (usize, i128), to: (usize, i128)) -> f64 {
    ((to.1 - from.1) as f64 / (to.0 - from.0) as f64).log2() * 65_536.0
}

/// `log2` of the squared norm of the response of one coefficient of `level`,
/// along one direction, in 65 536ths: Table J.2's filters for the 9/7, twice
/// the high-pass one's since the plane leaves Table E.1's gain out of the
/// coefficient, and (F-5) and (F-6)'s own for the 5/3.
fn norm(reversible: bool, high: bool, level: u32) -> f64 {
    const LOW_97: [f64; 7] = [
        -0.091_271_763_114_25,
        -0.057_543_526_228_5,
        0.591_271_763_114_25,
        1.115_087_052_457,
        0.591_271_763_114_25,
        -0.057_543_526_228_5,
        -0.091_271_763_114_25,
    ];
    const HIGH_97: [f64; 9] = [
        0.053_497_514_821_622,
        0.033_728_236_885_75,
        -0.156_446_533_057_98,
        -0.533_728_236_885_75,
        1.205_898_036_472_72,
        -0.533_728_236_885_75,
        -0.156_446_533_057_98,
        0.033_728_236_885_75,
        0.053_497_514_821_622,
    ];
    let filter = |high: bool| -> &[f64] {
        match (reversible, high) {
            (true, false) => &[0.5, 1.0, 0.5],
            (true, true) => &[-0.125, -0.25, 0.75, -0.25, -0.125],
            (false, false) => &LOW_97,
            (false, true) => &HIGH_97,
        }
    };
    // From the coefficient up: its own filter, then the low-pass one a level.
    let mut response = vec![1.0];
    for at in 0..level {
        let taps = filter(high && at == 0);
        let mut up = vec![0.0; 2 * response.len() - 1 + taps.len() - 1];
        for (i, r) in response.iter().enumerate() {
            for (j, t) in taps.iter().enumerate() {
                up[2 * i + j] += r * t;
            }
        }
        response = up;
    }
    response.iter().map(|r| r * r).sum::<f64>().log2() * 65_536.0
}

/// The weights a slope is given are the filters' and the transforms' own
/// (J.13.4.1), recomputed: every level's norms from the filters, past the
/// levels the table has; the three columns of (G-6) to (G-8) and of (G-12) to
/// (G-14); and a step's square from (E-3).
#[test]
fn the_slopes_weights_are_recomputed_not_restated() {
    for reversible in [true, false] {
        for level in 0..=12 {
            for (orientation, across, down) in [
                (Orientation::Ll, false, false),
                (Orientation::Hl, true, false),
                (Orientation::Lh, false, true),
                (Orientation::Hh, true, true),
            ] {
                let want = norm(reversible, across, level) + norm(reversible, down, level);
                let got = band_weight(reversible, orientation, level as u8) as f64;
                // Half a unit a norm in the table, and past it what those
                // levels fall short of an octave each.
                let off = if level <= 8 { 1.0 } else { 16.0 };
                assert!(
                    (got - want).abs() <= off,
                    "{orientation:?} of level {level}, reversible {reversible}: {got}, {want}"
                );
            }
        }
    }
    let columns = [
        (true, 0, 3.0),
        // A chrominance less a quarter of itself in one component, and minus a
        // quarter in the other two.
        (true, 1, 0.5625 + 0.0625 + 0.0625),
        (true, 2, 0.5625 + 0.0625 + 0.0625),
        (false, 0, 3.0),
        (false, 1, 0.344_136 * 0.344_136 + 1.772 * 1.772),
        (false, 2, 1.402 * 1.402 + 0.714_136 * 0.714_136),
        (true, 3, 1.0),
        (false, 9, 1.0),
    ];
    for (reversible, c, squared) in columns {
        let want = f64::log2(squared) * 65_536.0;
        let got = component_weight(reversible, c) as f64;
        assert!((got - want).abs() <= 0.5, "component {c}: {got}, {want}");
    }
    for (precision, exponent, mantissa) in [(8, 8, 0), (8, 0, 2047), (16, 31, 1), (1, 9, 1000)] {
        let step = 2f64.powi(i32::from(precision) - i32::from(exponent))
            * (1.0 + f64::from(mantissa) / 2048.0);
        let want = (step * step).log2() * 65_536.0;
        let got = step_weight(precision, (exponent, mantissa)) as f64;
        assert!((got - want).abs() <= 2.0, "{got}, {want}");
    }
}

/// The integer logarithm is the real one rounded down, to a unit, from one to
/// the largest number a `u128` holds.
#[test]
fn the_integer_logarithm_is_the_real_one_rounded_down() {
    let mut seed = 0x4C4F_4732_4C4F_4732;
    let near = (1..2000u128).chain((0..126).flat_map(|shift| {
        let value = 1u128 << shift;
        [value, value + value / 3, 2 * value - 1]
    }));
    let far = (0..2000).map(|k| {
        let wide = u128::from(next(&mut seed)) << 64 | u128::from(next(&mut seed));
        (wide >> (k % 128)).max(1)
    });
    for value in near.chain(far.collect::<Vec<_>>()) {
        let want = (value as f64).log2() * 65_536.0;
        let got = log2(value) as f64;
        assert!(
            got <= want + 1e-6 && want - got < 2.0,
            "{value}: {got}, {want}"
        );
    }
    assert_eq!(log2(1), 0);
    assert_eq!(log2(1 << 100), 100 << 16);
}

/// **The points a layer may stop at are the hull's**, for code-blocks alone:
/// the passes [`hull`] keeps are the ones the hull's definition does, and each
/// slope is the logarithm of its error over its bytes.
#[test]
fn a_code_blocks_hull_is_the_one_its_definition_gives() {
    let mut seed = 0x4855_4C4C_4855_4C4C;
    let (mut kept, mut left) = (0, 0);
    for k in 0..200usize {
        let shape = [(1, 1), (2, 3), (8, 8), (16, 11), (30, 4)][k % 5];
        let values = coefficients(&mut seed, shape.0 * shape.1, 1 + k as u32 % 12);
        let largest = values.iter().map(|v| v.unsigned_abs()).max().unwrap_or(0);
        let planes = 32 - largest.leading_zeros();
        let orientation = [Orientation::Ll, Orientation::Hh][k % 2];
        let (_, ends) = encode_measured(&values, shape.0, shape.1, planes, orientation, k % 3 != 0);
        let got = hull(&ends, 0);
        let passes: Vec<u32> = got.iter().map(|c| c.passes).collect();
        assert_eq!(passes, hull_by_definition(&ends), "block {k}: {ends:?}");
        kept += got.len();
        left += ends.len() - got.len();

        let taken = |n: u32| ends[..n as usize].iter().map(|end| end.gain).sum::<i128>();
        let mut from = (0, 0);
        let mut before = i64::MAX;
        for candidate in got {
            let to = (candidate.length, taken(candidate.passes));
            assert_eq!(candidate.length, ends[candidate.passes as usize - 1].length);
            if to.0 == from.0 {
                assert_eq!(candidate.slope, i64::MAX, "something for no bytes");
            } else {
                let want = slope_of(from, to);
                assert!(
                    (candidate.slope as f64 - want).abs() < 3.0,
                    "block {k}: {} for {want}",
                    candidate.slope
                );
            }
            assert!(candidate.slope <= before, "the slopes fall");
            (from, before) = (to, candidate.slope);
        }
    }
    assert!(
        kept > 500 && left > 500,
        "{kept} on a hull and {left} off it"
    );
}

/// Where the packets of tile `t`'s first `layers` layers end in its data, in a
/// codestream whose packets are in layer order.
///
/// The reader says. A tile's packets consume its data exactly or are refused:
/// for want of a byte when there are too few, and for the length when there is
/// one over.
fn layers_end(codestream: &[u8], t: u16, layers: u16) -> usize {
    let mut stream = parse(codestream).expect("it parses");
    stream.cod.layers = layers;
    // No other tile is read.
    stream.short_tiles = vec![true; stream.tile_parts.len()];
    stream.short_tiles[usize::from(t)] = false;
    let part = usize::from(t);
    let whole = stream.tile_parts[part].data;
    let (mut short, mut long) = (0, whole.len() + 1);
    loop {
        let middle = short + (long - short) / 2;
        stream.tile_parts[part].data = &whole[..middle];
        match decode_tiles(&stream) {
            Ok(_) => return middle,
            Err(Refusal::Truncated(_)) => short = middle + 1,
            Err(Refusal::PacketLength) => long = middle,
            Err(other) => panic!("{middle} bytes of {}: {other:?}", whole.len()),
        }
        assert!(short < long, "no length reads as {layers} layers");
    }
}

/// **What each layer of a codestream holds of each code-block is a point of
/// that code-block's hull**, and one slope chose them all.
///
/// The hulls are recomputed here from the codestream: the coefficients its
/// code-blocks decode to, coded and measured again, the points kept by the
/// definition of a hull, and each segment's slope in the image's own units —
/// the step, the filters' norms, the component transform's columns and the
/// separations — in `f64`. For each layer with a budget the least slope any
/// code-block's layer went down to is then not below the most any left behind,
/// to the rounding of the encoder's integers.
#[test]
fn the_chosen_truncation_points_are_on_the_hull() {
    let mut seed = 0x5452_554E_4341_5445;
    let (width, height) = (72u32, 60u32);
    let data: Vec<u8> = (0..width * height * 3)
        .map(|k| {
            let (x, y) = (k / 3 % width, k / 3 / width);
            let edge = if (x / 9 + y / 13) % 2 == 0 { 60 } else { 0 };
            (30 + x + y + edge + (next(&mut seed) % 24) as u32) as u8
        })
        .collect();
    let source = JpxSource {
        width,
        height,
        components: 3,
        precision: 8,
        signed: false,
        colour: JpxColour::Unstated,
        stride: 3 * width as usize,
        data: &data,
    };
    let steps: Vec<JpxStep> = (0..7)
        .map(|k| JpxStep {
            exponent: 9 + k % 2,
            mantissa: 300 * u16::from(k),
        })
        .collect();
    let mut held = 0;
    for reversible in [true, false] {
        for (component_transform, subsampling) in
            [(true, vec![]), (false, vec![(1, 1), (2, 2), (2, 1)])]
        {
            let options = JpxOptions {
                coding: if reversible {
                    JpxCoding::Reversible
                } else {
                    JpxCoding::Irreversible(JpxSteps::Expounded(steps.clone()))
                },
                component_transform,
                levels: 2,
                code_block: (4, 3),
                layers: vec![900, 2000, 4500],
                grid: JpxGrid {
                    tile_size: Some((40, 60)),
                    ..JpxGrid::default()
                },
                subsampling: subsampling.clone(),
                ..JpxOptions::default()
            };
            let codestream = jpx_encode(&source, &options).expect("it encodes");
            let stream = parse(&codestream).expect("it parses");
            let tiles_to = |layers: u16| {
                let mut stream = parse(&codestream).expect("it parses");
                stream.cod.layers = layers;
                for part in &mut stream.tile_parts {
                    part.data = &part.data[..layers_end(&codestream, part.tile, layers)];
                }
                decode_tiles(&stream).expect("the layers read")
            };
            let whole = tiles_to(4);
            let layers = [tiles_to(1), tiles_to(2), tiles_to(3)];

            // `(least slope taken, most left)` a layer, over every code-block.
            let mut bounds = [(f64::INFINITY, f64::NEG_INFINITY); 3];
            for (t, tile) in whole.iter().enumerate() {
                for (c, component) in tile.components.iter().enumerate() {
                    let resolutions = component.resolutions.iter().enumerate();
                    for (r, b, band) in resolutions.flat_map(|(r, at)| {
                        at.bands.iter().enumerate().map(move |(b, s)| (r, b, s))
                    }) {
                        let index = if r == 0 { 0 } else { 3 * (r - 1) + 1 + b };
                        let (exponent, mantissa) = stream.qcd.steps[index];
                        let step = if reversible {
                            1.0
                        } else {
                            2f64.powi(8 - i32::from(exponent))
                                * (1.0 + f64::from(mantissa) / 2048.0)
                        };
                        let column = match (component_transform, reversible, c) {
                            (false, ..) => 1.0,
                            (_, _, 0) => 3.0,
                            (_, true, _) => 0.6875,
                            (_, false, 1) => 0.344_136 * 0.344_136 + 1.772 * 1.772,
                            _ => 1.402 * 1.402 + 0.714_136 * 0.714_136,
                        };
                        let (dx, dy) = subsampling.get(c).copied().unwrap_or((1, 1));
                        let (across, down) = match band.orientation {
                            Orientation::Ll => (false, false),
                            Orientation::Hl => (true, false),
                            Orientation::Lh => (false, true),
                            Orientation::Hh => (true, true),
                        };
                        let level = u32::from(band.level);
                        let weight = (step * step * column * f64::from(dx) * f64::from(dy)).log2()
                            * 65_536.0
                            + norm(reversible, across, level)
                            + norm(reversible, down, level);
                        for (p, precinct) in band.precincts.iter().enumerate() {
                            for (i, block) in precinct.blocks.iter().enumerate() {
                                let shape = (block.width() as usize, block.height() as usize);
                                let bytes: Vec<u8> = block
                                    .segments
                                    .iter()
                                    .flat_map(|s| s.bytes.clone())
                                    .collect();
                                if block.passes == 0 {
                                    continue;
                                }
                                let got = decoded(&bytes, shape, block.passes, band.orientation);
                                let (_, ends) = encode_measured(
                                    &got.coefficients,
                                    shape.0,
                                    shape.1,
                                    got.planes,
                                    band.orientation,
                                    reversible,
                                );
                                let on_hull = hull_by_definition(&ends);
                                let point = |n: u32| {
                                    let taken =
                                        ends[..n as usize].iter().map(|end| end.gain).sum::<i128>();
                                    let length =
                                        n.checked_sub(1).map_or(0, |at| ends[at as usize].length);
                                    (length, taken)
                                };
                                for (layer, bounds) in layers.iter().zip(&mut bounds) {
                                    let at = &layer[t].components[c].resolutions[r].bands[b]
                                        .precincts[p]
                                        .blocks[i];
                                    let sent: usize =
                                        at.segments.iter().map(|s| s.bytes.len()).sum();
                                    if at.passes > 0 {
                                        assert!(
                                            on_hull.contains(&at.passes),
                                            "{} passes, of a hull at {on_hull:?}",
                                            at.passes
                                        );
                                        assert_eq!(sent, point(at.passes).0, "and its bytes");
                                        held += 1;
                                    }
                                    let taken = on_hull.partition_point(|&n| n <= at.passes);
                                    let slope = |k: usize| {
                                        let from = k.checked_sub(1).map_or(0, |k| on_hull[k]);
                                        let (from, to) = (point(from), point(on_hull[k]));
                                        if from.0 == to.0 {
                                            f64::INFINITY
                                        } else {
                                            slope_of(from, to) + weight
                                        }
                                    };
                                    if taken > 0 {
                                        bounds.0 = bounds.0.min(slope(taken - 1));
                                    }
                                    if taken < on_hull.len() {
                                        bounds.1 = bounds.1.max(slope(taken));
                                    }
                                }
                            }
                        }
                    }
                }
            }
            for (layer, (least, most)) in bounds.into_iter().enumerate() {
                assert!(
                    least > most - 16.0,
                    "layer {layer}: went down to {least} and left {most}"
                );
            }
        }
    }
    assert!(held > 300, "only {held} code-blocks were part way through");
}

/// A code-block with nothing to take away has no point to stop at, and one
/// whose every pass is free has one.
#[test]
fn a_hull_of_nothing_is_no_point_and_of_free_passes_is_one() {
    assert_eq!(hull(&[], 0), []);
    let end = |length, gain| PassEnd { length, gain };
    assert_eq!(hull(&[end(3, 0), end(4, -5)], 0), []);
    assert_eq!(
        hull(&[end(0, 4), end(0, 4), end(0, -1), end(2, 0)], 7),
        [Candidate {
            passes: 2,
            length: 0,
            slope: i64::MAX
        }]
    );
}
