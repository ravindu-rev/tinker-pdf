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

use crate::jpx::tier1::encoder::{encode_code_block, run_passes, Decisions};
use crate::jpx::tier1::{pass_at, CodingStyle, Pass};
use crate::jpx::tier2::Orientation;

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
