//! T.81 Annex G's progressive process with Huffman coding: the script a
//! frame's scans follow, and what each scan codes of a block.
//!
//! # The script
//!
//! T.81 publishes none. G.1.1.1 says what one may be: DC coefficients in
//! scans of their own, before any AC scan of a component, and interleaved if
//! the encoder likes; AC coefficients in bands of the zig-zag order, one
//! component a scan; and each band's precision brought down to the last bit
//! by one bit a scan. [`SCRIPT`] is one such, the "full progression" of
//! Annex G's introduction, and every image takes it:
//!
//! | Pass | Components | Band | Bits |
//! | --- | --- | --- | --- |
//! | 1 | all, interleaved | 0 | all but the last |
//! | 2 | each alone | 1 to 5 | all but the last two |
//! | 3 | each alone | 6 to 63 | all but the last two |
//! | 4 | each alone | 1 to 63 | the last but one |
//! | 5 | all, interleaved | 0 | the last |
//! | 6 | each alone | 1 to 63 | the last |
//!
//! Its order is from what a viewer sees most of to what it sees least: the
//! means of the blocks, their two lowest diagonals — which is where the first
//! band ends — the rest of the detail, and then the precision, which costs
//! most and shows least. A component is treated as any other.
//!
//! # The coding
//!
//! Every coefficient is taken through the point transform of the scan's `Al`
//! (A.4): an arithmetic shift of a DC coefficient, a division that drops the
//! fraction of an AC one. A band's first scan is Figure G.3 and its later ones
//! are Figure G.7, in both of which the end of a band is a run over blocks
//! ([`EndOfBand`]).
//!
//! Figure G.7 is departed from in one comparison. It takes a run of more than
//! fifteen zeros to ZRL codes while `K < EOB`, which at the last coefficient
//! that becomes non-zero, `K = EOB`, would leave that coefficient among the
//! correction bits; G.1.2.3's text has it coded, with a run that four bits
//! hold. The run is broken there too.
//!
//! # The tables
//!
//! Every scan has symbols of its own — the first bits of a low band and the
//! last bits of a high one have next to nothing in common — so an optimised
//! frame ([`JpegHuffman::Optimised`]) gives every scan tables of its own: K.2's
//! procedure over that scan's symbols, end-of-band runs among them, defined
//! just before it in place of the last scan's. A run is then as long as Table
//! G.1 has codes for.
//!
//! A frame on Annex K's tables defines them once, before its first scan, and
//! codes no run past one block: K.5 and K.6 have a code for EOB0, which a
//! sequential scan calls EOB, and none for EOB1 to EOB14.

use super::{
    category, define_tables, magnitude_bits, restart_definition, scan_header, walk, Blocks,
    Component, Counts, Grid, JpegHuffman, Next, Segment, Sink, ANNEX_K_TABLES,
};

/// The scans one step of the script takes.
#[derive(Clone, Copy)]
struct Step {
    /// Whether the components share a scan, which only DC coefficients may,
    /// or take one each.
    together: bool,
    /// `Ss` and `Se`.
    band: (u8, u8),
    /// `Ah` and `Al`.
    bits: (u8, u8),
}

/// The default script, and the only one; the module's header is its table.
const SCRIPT: [Step; 6] = [
    Step {
        together: true,
        band: (0, 0),
        bits: (0, 1),
    },
    Step {
        together: false,
        band: (1, 5),
        bits: (0, 2),
    },
    Step {
        together: false,
        band: (6, 63),
        bits: (0, 2),
    },
    Step {
        together: false,
        band: (1, 63),
        bits: (2, 1),
    },
    Step {
        together: true,
        band: (0, 0),
        bits: (1, 0),
    },
    Step {
        together: false,
        band: (1, 63),
        bits: (1, 0),
    },
];

/// The longest end-of-band run Annex K's tables can code.
const ANNEX_K_RUN: u32 = 1;

/// The longest Table G.1 can: EOB14's, all of whose fourteen bits are ones.
const LONGEST_RUN: u32 = 0x7FFF;

/// A progressive frame from its restart interval on: the script's scans, and
/// the Huffman tables they are coded with.
pub(super) fn segments(
    mut out: Vec<u8>,
    components: &[Component],
    blocks: &mut impl Blocks,
    grid: Grid,
    huffman: JpegHuffman,
) -> Vec<u8> {
    if huffman == JpegHuffman::AnnexK {
        define_tables(&mut out, components, &ANNEX_K_TABLES);
    }
    restart_definition(&mut out, grid.restart_interval);
    let every: Vec<usize> = (0..components.len()).collect();
    for step in SCRIPT {
        let per_scan = if step.together { every.len() } else { 1 };
        for parts in every.chunks(per_scan) {
            let headed: Vec<(u8, u8, u8)> = parts
                .iter()
                .filter_map(|&at| components.get(at))
                // A scan names a destination of either class, and codes with
                // one of them.
                .map(|c| match step.band.0 {
                    0 => (c.id, c.table, 0),
                    _ => (c.id, 0, c.table),
                })
                .collect();
            let (longest, built) = match huffman {
                JpegHuffman::AnnexK => (ANNEX_K_RUN, None),
                JpegHuffman::Optimised => {
                    let mut counts = Counts::new();
                    code(
                        components,
                        parts,
                        step,
                        blocks,
                        grid,
                        LONGEST_RUN,
                        &mut counts,
                    );
                    (LONGEST_RUN, Some(counts.tables()))
                }
            };
            let tables = match &built {
                None => ANNEX_K_TABLES,
                Some(built) => {
                    let tables = built.specs();
                    define_tables(&mut out, components, &tables);
                    tables
                }
            };
            scan_header(&mut out, &headed, step.band, step.bits);
            let mut segment = Segment::after(out, &tables);
            code(components, parts, step, blocks, grid, longest, &mut segment);
            out = segment.finish();
        }
    }
    out
}

/// Codes one scan: `parts` of `components`, in `step`'s band and bits, with
/// end-of-band runs of at most `longest` blocks.
fn code(
    components: &[Component],
    parts: &[usize],
    step: Step,
    blocks: &mut impl Blocks,
    grid: Grid,
    longest: u32,
    sink: &mut impl Sink,
) {
    let (high, low) = step.bits;
    let mut predictors = [0i32; 3];
    let mut ending = EndOfBand::new(longest);
    walk(components, parts, grid, |next| match next {
        Next::Restart(index) => {
            // G.1.2.2: "at the end of each restart interval any remaining EOB
            // run is coded".
            ending.write(sink);
            sink.restart(index);
            predictors = [0; 3];
        }
        Next::Block {
            component,
            table,
            bx,
            by,
        } => {
            let block = blocks.block(component, bx, by);
            ending.table = table;
            match (step.band.0, high) {
                (0, 0) => {
                    // G.1.2.1: F.1.2.1's differences, of the shifted values.
                    let value = block[0] >> low;
                    if let Some(predictor) = predictors.get_mut(component) {
                        let diff = value - *predictor;
                        *predictor = value;
                        let size = category(diff);
                        sink.dc(table, size);
                        sink.bits(magnitude_bits(diff, size), size);
                    }
                }
                // G.1.2.1: the next bit down, as it is.
                (0, _) => sink.bits(((block[0] >> low) & 1) as u16, 1),
                (_, 0) => ending.first(band_of(&block, step.band), low, sink),
                (_, _) => ending.later(band_of(&block, step.band), low, sink),
            }
        }
    });
    ending.write(sink);
}

/// The coefficients of `block` from `Ss` to `Se`.
fn band_of(block: &[i32; 64], (start, end): (u8, u8)) -> &[i32] {
    block
        .get(usize::from(start)..=usize::from(end))
        .unwrap_or(&[])
}

/// The end-of-band run an AC scan is in: the blocks since the last code whose
/// bands had, or have left, no coefficient to code, and the correction bits
/// that go after the run's own code (G.1.2.2 and G.1.2.3).
struct EndOfBand {
    /// The AC table the scan's one component is coded with.
    table: u8,
    /// EOBRUN.
    blocks: u32,
    /// The run a code is written at.
    longest: u32,
    /// The BE bits of Figure G.7, one to a byte.
    corrections: Vec<u8>,
    /// Its BR bits, which are one block's and gone by the end of it.
    passed: Vec<u8>,
}

impl EndOfBand {
    fn new(longest: u32) -> EndOfBand {
        EndOfBand {
            table: 0,
            blocks: 0,
            longest,
            corrections: Vec::new(),
            passed: Vec::new(),
        }
    }

    /// Encode_EOBRUN and Append_BE_bits (Figures G.4 and G.8): a run of `r`
    /// blocks is EOBn, with `n` the bits of `r` below its first, and then
    /// those bits.
    fn write(&mut self, sink: &mut impl Sink) {
        if self.blocks != 0 {
            let size = self.blocks.ilog2() as u8;
            sink.ac(self.table, size << 4);
            sink.bits(self.blocks as u16, size);
            self.blocks = 0;
        }
        append(&mut self.corrections, sink);
    }

    /// Takes one more block into the run, and writes it at its longest.
    fn extend(&mut self, sink: &mut impl Sink) {
        self.blocks += 1;
        if self.blocks == self.longest {
            self.write(sink);
        }
    }

    /// Figure G.3: a band's first scan, at bit position `low`.
    fn first(&mut self, band: &[i32], low: u8, sink: &mut impl Sink) {
        let mut run = 0u8;
        for &coefficient in band {
            // A.4: "an integer divide by 2^Al".
            let value = coefficient / (1 << low);
            if value == 0 {
                run += 1;
                continue;
            }
            self.write(sink);
            while run > 15 {
                sink.ac(self.table, 0xF0);
                run -= 16;
            }
            let size = category(value);
            sink.ac(self.table, (run << 4) | (size & 0x0F));
            sink.bits(magnitude_bits(value, size), size);
            run = 0;
        }
        if run > 0 {
            self.extend(sink);
        }
    }

    /// Figure G.7: a later scan of a band, which brings it down to bit
    /// position `low`.
    ///
    /// A coefficient an earlier scan coded has one correction bit; one that is
    /// first non-zero here is a run of the zeros before it, a sign, and then
    /// the correction bits of the coefficients that run passed over.
    fn later(&mut self, band: &[i32], low: u8, sink: &mut impl Sink) {
        let magnitude = |coefficient: i32| coefficient.unsigned_abs() >> low;
        // The figure's EOB: past it nothing becomes non-zero, and the zeros
        // left belong to the end of the band.
        let last = band.iter().rposition(|&c| magnitude(c) == 1);
        let mut run = 0u8;
        for (at, &coefficient) in band.iter().enumerate() {
            let magnitude = magnitude(coefficient);
            if magnitude == 0 {
                run += 1;
                continue;
            }
            while run > 15 && last.is_some_and(|last| at <= last) {
                self.write(sink);
                sink.ac(self.table, 0xF0);
                append(&mut self.passed, sink);
                run -= 16;
            }
            if magnitude > 1 {
                self.passed.push((magnitude & 1) as u8);
                continue;
            }
            self.write(sink);
            sink.ac(self.table, (run << 4) | 1);
            sink.bits(u16::from(coefficient > 0), 1);
            append(&mut self.passed, sink);
            run = 0;
        }
        if run > 0 || !self.passed.is_empty() {
            self.corrections.append(&mut self.passed);
            self.extend(sink);
        }
    }
}

/// Append_BE_bits and Append_BR_bits (Figures G.8 and G.9): the buffered
/// correction bits, which leave the buffer.
fn append(corrections: &mut Vec<u8>, sink: &mut impl Sink) {
    for bit in corrections.drain(..) {
        sink.bits(u16::from(bit), 1);
    }
}
