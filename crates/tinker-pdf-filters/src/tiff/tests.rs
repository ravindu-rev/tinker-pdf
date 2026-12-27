//! Fixtures written byte by byte from TIFF 6.0, and the decoder held to them.
//!
//! There is no `.tif` in this repository and none is fetched, so every file
//! below is assembled from the specification's own field layouts — the eight
//! byte header of p.13, the twelve byte directory entry of p.14, the strip and
//! tile geometry of p.39 and p.67 — and every coded strip from the coding
//! specification that owns it. A reader tested only against what its own
//! writer emits proves less than it looks, and the encoders here are written
//! from T.4, T.6, TIFF 6.0 §9 and §13 and T.81 rather than from `tiff.rs`.
//!
//! Three of them are worth naming, because they are the parts a fixture author
//! would otherwise be tempted to skip:
//!
//! - [`encode_ccitt`] is a real T.4/T.6 coder — one-dimensional runs from
//!   Table 1's terminating codes, and the changing-element algorithm of T.6
//!   §2.2 with pass, vertical and horizontal modes. It is what makes
//!   "compression 2, 3, 3-with-2D and 4 all decode" a claim about four
//!   different code paths rather than four names for one.
//! - [`encode_lzw`] emits both bit orders and both width rules from one code
//!   stream, which is the only way to test [`super::transcode_old_style_lzw`]
//!   against something that is not itself. Its packer, [`pack_lzw`], is the
//!   crate's one LZW encoder, and `lzw.rs`'s tests pack their code streams
//!   with it.
//! - [`flat_jpeg`] is a baseline T.81 datastream in the abbreviated form
//!   TIFF Technical Note 2 describes, so the `JPEGTables` splice has two halves
//!   to put together.

use super::*;
use crate::{tiff_decode, tiff_scan, Limits};

const CAP: Limits = Limits::new(1 << 24);

// ---- writing a TIFF ----------------------------------------------------

/// One field's values, before a byte order has been chosen for them.
#[derive(Clone)]
enum Values {
    /// TIFF type 1 (BYTE) or, with `kind` overridden, 7 (UNDEFINED).
    Bytes(Vec<u8>),
    /// Type 3, SHORT.
    Shorts(Vec<u16>),
    /// Type 4, LONG.
    Longs(Vec<u32>),
    /// Type 5, RATIONAL: two LONGs, numerator first.
    Rationals(Vec<(u32, u32)>),
}

impl Values {
    fn count(&self) -> u32 {
        match self {
            Values::Bytes(v) => v.len() as u32,
            Values::Shorts(v) => v.len() as u32,
            Values::Longs(v) => v.len() as u32,
            Values::Rationals(v) => v.len() as u32,
        }
    }

    fn encode(&self, little: bool) -> Vec<u8> {
        let mut out = Vec::new();
        match self {
            Values::Bytes(v) => out.extend_from_slice(v),
            Values::Shorts(v) => {
                for &x in v {
                    out.extend_from_slice(&if little {
                        x.to_le_bytes()
                    } else {
                        x.to_be_bytes()
                    });
                }
            }
            Values::Longs(v) => {
                for &x in v {
                    out.extend_from_slice(&if little {
                        x.to_le_bytes()
                    } else {
                        x.to_be_bytes()
                    });
                }
            }
            Values::Rationals(v) => {
                for &(n, d) in v {
                    for x in [n, d] {
                        out.extend_from_slice(&if little {
                            x.to_le_bytes()
                        } else {
                            x.to_be_bytes()
                        });
                    }
                }
            }
        }
        out
    }
}

#[derive(Clone)]
struct Tag {
    tag: u16,
    kind: u16,
    values: Values,
}

fn short(tag: u16, v: u16) -> Tag {
    Tag {
        tag,
        kind: 3,
        values: Values::Shorts(vec![v]),
    }
}

fn shorts(tag: u16, v: &[u16]) -> Tag {
    Tag {
        tag,
        kind: 3,
        values: Values::Shorts(v.to_vec()),
    }
}

fn long(tag: u16, v: u32) -> Tag {
    Tag {
        tag,
        kind: 4,
        values: Values::Longs(vec![v]),
    }
}

fn undefined(tag: u16, v: &[u8]) -> Tag {
    Tag {
        tag,
        kind: 7,
        values: Values::Bytes(v.to_vec()),
    }
}

fn rational(tag: u16, n: u32, d: u32) -> Tag {
    Tag {
        tag,
        kind: 5,
        values: Values::Rationals(vec![(n, d)]),
    }
}

/// A TIFF under construction: p.13's header, p.14's directory and a data area.
#[derive(Clone)]
struct TiffFile {
    little: bool,
    tags: Vec<Tag>,
    segments: Vec<Vec<u8>>,
    /// Whether the segments are tiles (324/325) rather than strips (273/279).
    tiled: bool,
}

impl TiffFile {
    fn new(little: bool) -> TiffFile {
        TiffFile {
            little,
            tags: Vec::new(),
            segments: Vec::new(),
            tiled: false,
        }
    }

    fn tag(mut self, t: Tag) -> TiffFile {
        self.tags.push(t);
        self
    }

    fn segments(mut self, segments: Vec<Vec<u8>>, tiled: bool) -> TiffFile {
        self.segments = segments;
        self.tiled = tiled;
        self
    }

    /// Lays the file out: header, one directory, then every external payload
    /// and every segment.
    fn build(mut self) -> Vec<u8> {
        let (offsets_tag, counts_tag) = if self.tiled {
            (324u16, 325u16)
        } else {
            (273, 279)
        };
        let counts: Vec<u32> = self.segments.iter().map(|s| s.len() as u32).collect();
        if !counts.is_empty() {
            self.tags.push(Tag {
                tag: counts_tag,
                kind: 4,
                values: Values::Longs(counts),
            });
            // The offsets are not known until the layout is; the payload's
            // *length* is, which is all the layout needs.
            self.tags.push(Tag {
                tag: offsets_tag,
                kind: 4,
                values: Values::Longs(vec![0; self.segments.len()]),
            });
        }
        self.tags.sort_by_key(|t| t.tag);

        let n = self.tags.len();
        let data_start = 8 + 2 + 12 * n + 4;

        // p.15: a value of more than four bytes lives outside the entry, "on a
        // word boundary".
        let mut external: Vec<(usize, Vec<u8>)> = Vec::new();
        let mut at = data_start;
        for tag in &self.tags {
            let payload = tag.values.encode(self.little);
            if payload.len() > 4 {
                external.push((at, payload.clone()));
                at += payload.len() + payload.len() % 2;
            } else {
                external.push((0, payload));
            }
        }

        let mut segment_at = Vec::new();
        for segment in &self.segments {
            segment_at.push(at as u32);
            at += segment.len() + segment.len() % 2;
        }

        // Now the offsets are known, so the placeholder payload is rewritten in
        // place — its length is unchanged, so nothing above moves.
        if !segment_at.is_empty() {
            let mut tags = self.tags.iter();
            let offsets_index = tags
                .position(|t| t.tag == offsets_tag)
                .expect("just pushed");
            self.tags[offsets_index].values = Values::Longs(segment_at.clone());
            let payload = self.tags[offsets_index].values.encode(self.little);
            external[offsets_index].1 = payload;
        }

        let mut out = Vec::new();
        out.extend_from_slice(if self.little { b"II" } else { b"MM" });
        out.extend_from_slice(&self.u16(42));
        out.extend_from_slice(&self.u32(8));
        out.extend_from_slice(&self.u16(n as u16));
        for (index, tag) in self.tags.iter().enumerate() {
            out.extend_from_slice(&self.u16(tag.tag));
            out.extend_from_slice(&self.u16(tag.kind));
            out.extend_from_slice(&self.u32(tag.values.count()));
            let (offset, payload) = &external[index];
            if payload.len() > 4 {
                out.extend_from_slice(&self.u32(*offset as u32));
            } else {
                // p.15: "the value is left-justified within the 4-byte field".
                let mut four = payload.clone();
                four.resize(4, 0);
                out.extend_from_slice(&four);
            }
        }
        out.extend_from_slice(&self.u32(0)); // no next IFD

        for (offset, payload) in &external {
            if payload.len() > 4 {
                assert_eq!(out.len(), *offset, "external payload misplaced");
                out.extend_from_slice(payload);
                if payload.len() % 2 == 1 {
                    out.push(0);
                }
            }
        }
        for (index, segment) in self.segments.iter().enumerate() {
            assert_eq!(out.len() as u32, segment_at[index], "segment misplaced");
            out.extend_from_slice(segment);
            if segment.len() % 2 == 1 {
                out.push(0);
            }
        }
        out
    }

    fn u16(&self, v: u16) -> [u8; 2] {
        if self.little {
            v.to_le_bytes()
        } else {
            v.to_be_bytes()
        }
    }

    fn u32(&self, v: u32) -> [u8; 4] {
        if self.little {
            v.to_le_bytes()
        } else {
            v.to_be_bytes()
        }
    }
}

/// The eight numbers a one-strip fixture needs, as one value rather than as
/// eight positional arguments — which is also the shape a reader can check a
/// call against without counting commas.
#[derive(Clone, Copy)]
struct Simple {
    little: bool,
    width: u32,
    height: u32,
    depth: u16,
    samples: u16,
    photometric: u16,
    compression: u16,
}

/// The common case: one strip, RGB or grey, uncompressed unless told otherwise.
fn image(shape: Simple, strip: Vec<u8>) -> Vec<u8> {
    TiffFile::new(shape.little)
        .tag(long(TAG_IMAGE_WIDTH, shape.width))
        .tag(long(TAG_IMAGE_LENGTH, shape.height))
        .tag(shorts(
            TAG_BITS_PER_SAMPLE,
            &vec![shape.depth; shape.samples as usize],
        ))
        .tag(short(TAG_COMPRESSION, shape.compression))
        .tag(short(TAG_PHOTOMETRIC, shape.photometric))
        .tag(short(TAG_SAMPLES_PER_PIXEL, shape.samples))
        .tag(long(TAG_ROWS_PER_STRIP, shape.height))
        .segments(vec![strip], false)
        .build()
}

/// A distinct colour per pixel, so a transposed or reversed raster is visible.
///
/// The same argument `cbz_support::distinct_pixels` makes one crate up: a
/// relabelling that is a bijection is invisible to a symmetric fixture, and
/// TIFF's strip and tile geometry is exactly where one happens.
fn distinct_rgb(width: u32, height: u32) -> Vec<u8> {
    let mut out = Vec::new();
    for y in 0..height {
        for x in 0..width {
            out.push((x * 7 + 1) as u8);
            out.push((y * 11 + 2) as u8);
            out.push(((x * 37 + y * 13) & 0xFF) as u8 ^ 0x5A);
        }
    }
    out
}

// ---- PackBits (TIFF 6.0 §9) --------------------------------------------

fn encode_packbits(input: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < input.len() {
        let b = input[i];
        let mut run = 1usize;
        while i + run < input.len() && input[i + run] == b && run < 128 {
            run += 1;
        }
        if run >= 3 {
            out.push((257 - run) as u8);
            out.push(b);
            i += run;
        } else {
            let start = i;
            let mut lit = 0usize;
            while i < input.len() && lit < 128 {
                if i + 2 < input.len() && input[i] == input[i + 1] && input[i] == input[i + 2] {
                    break;
                }
                i += 1;
                lit += 1;
            }
            out.push((lit - 1) as u8);
            out.extend_from_slice(&input[start..start + lit]);
        }
    }
    out
}

// ---- LZW (TIFF 6.0 §13, and the bit order §13 does not describe) --------

/// Emits a legal LZW code stream for `input` — Clear, every byte as its own
/// literal code, then EndOfInformation — in whichever bit order and under
/// whichever width rule is asked for.
///
/// It compresses nothing, and that is the point: the *dictionary* is not what
/// is under test here, the packing is. Every literal still enlarges the
/// decoder's table by one, so the code width still walks 9 → 10 → 11 → 12 and
/// the two width rules still diverge, which is the whole of the difference
/// between the two forms.
fn encode_lzw(input: &[u8], msb_first: bool, early_change: bool) -> Vec<u8> {
    // Each literal after the first adds an entry from 258 on, and the
    // fixture stays clear of a full table.
    assert!(input.len() < 3_743, "the fixture would fill the table");
    let mut codes = vec![256];
    codes.extend(input.iter().map(|&byte| u16::from(byte)));
    codes.push(257);
    pack_lzw(&codes, msb_first, early_change)
}

/// `codes` packed in whichever bit order and under whichever width rule is
/// asked for, each at the width a decoder reads it at: the decoder's table
/// gains an entry for each code after the first since a Clear, up to 4 096
/// codes, a Clear empties it, and its size sets the width (`width_for`).
///
/// [`encode_lzw`] packs its literals with it, and `lzw.rs`'s tests their
/// random code streams, whose codes name entries, the one code not yet
/// defined, Clear codes and a full table, so one encoder writes every LZW
/// stream the crate's tests decode.
pub(crate) fn pack_lzw(codes: &[u16], msb_first: bool, early_change: bool) -> Vec<u8> {
    let early = u32::from(early_change);
    let mut out: Vec<u8> = Vec::new();
    let mut acc = 0u32;
    let mut bits = 0u32;
    let mut next = 258u32;
    let mut seen = false;

    let push = |code: u16, width: u32, out: &mut Vec<u8>, acc: &mut u32, bits: &mut u32| {
        if msb_first {
            *acc = (*acc << width) | u32::from(code);
            *bits += width;
            while *bits >= 8 {
                *bits -= 8;
                out.push((*acc >> *bits) as u8);
            }
        } else {
            *acc |= u32::from(code) << *bits;
            *bits += width;
            while *bits >= 8 {
                out.push((*acc & 0xFF) as u8);
                *acc >>= 8;
                *bits -= 8;
            }
        }
    };

    for &code in codes {
        push(code, width_for(next, early), &mut out, &mut acc, &mut bits);
        match code {
            256 => {
                next = 258;
                seen = false;
            }
            257 => {}
            _ if seen => next = (next + 1).min(4096),
            _ => seen = true,
        }
    }
    if bits > 0 {
        if msb_first {
            out.push((acc << (8 - bits)) as u8);
        } else {
            out.push((acc & 0xFF) as u8);
        }
    }
    out
}

// ---- CCITT (T.4 and T.6) -----------------------------------------------

/// T.4 Table 1, terminating codes for white runs of 0 to 16.
///
/// Only sixteen, because every fixture here is sixteen pixels wide and no run
/// in one can be longer. A makeup code would be a seventeenth path this file
/// does not exercise, and writing the table out to 63 to leave most of it
/// unreached is the failure `png.rs`'s module note is about.
const WHITE: [&str; 17] = [
    "00110101", "000111", "0111", "1000", "1011", "1100", "1110", "1111", "10011", "10100",
    "00111", "01000", "001000", "000011", "110100", "110101", "101010",
];

/// T.4 Table 1, terminating codes for black runs of 0 to 16.
const BLACK: [&str; 17] = [
    "0000110111",
    "010",
    "11",
    "10",
    "011",
    "0011",
    "0010",
    "00011",
    "000101",
    "000100",
    "0000100",
    "0000101",
    "0000111",
    "00000100",
    "00000111",
    "000011000",
    "0000010111",
];

/// T.4 §4.2.1.3.2 / T.6 Table 4: the two-dimensional mode codes.
const PASS: &str = "0001";
const HORIZONTAL: &str = "001";
const VERTICAL: [(&str, isize); 7] = [
    ("0000010", -3),
    ("000010", -2),
    ("010", -1),
    ("1", 0),
    ("011", 1),
    ("000011", 2),
    ("0000011", 3),
];

/// T.4 §4.1.2: eleven zeros and a one.
const EOL: &str = "000000000001";

#[derive(Default)]
struct BitString(String);

impl BitString {
    fn push(&mut self, code: &str) {
        self.0.push_str(code);
    }

    fn align(&mut self) {
        while self.0.len() % 8 != 0 {
            self.0.push('0');
        }
    }

    /// Zeros, as many as have a code of `length` bits after them end on a byte
    /// boundary.
    fn fill_to_end_on_a_byte(&mut self, length: usize) {
        while (self.0.len() + length) % 8 != 0 {
            self.0.push('0');
        }
    }

    fn finish(self) -> Vec<u8> {
        let mut out = Vec::new();
        let mut byte = 0u8;
        let mut count = 0u32;
        for c in self.0.chars() {
            byte = (byte << 1) | u8::from(c == '1');
            count += 1;
            if count % 8 == 0 {
                out.push(byte);
                byte = 0;
            }
        }
        if count % 8 != 0 {
            out.push(byte << (8 - count % 8));
        }
        out
    }
}

fn run_code(black: bool, run: usize) -> &'static str {
    assert!(run <= 16, "the fixture tables stop at sixteen");
    if black {
        BLACK[run]
    } else {
        WHITE[run]
    }
}

/// Positions where a line's colour changes, with an imaginary white pixel
/// before it (T.4 §4.2.1.1's "changing element").
fn changing(line: &[bool]) -> Vec<usize> {
    let mut out = Vec::new();
    let mut previous = false;
    for (index, &pixel) in line.iter().enumerate() {
        if pixel != previous {
            out.push(index);
            previous = pixel;
        }
    }
    out
}

/// One line coded one-dimensionally: alternating runs from white.
fn encode_1d(line: &[bool], bits: &mut BitString) {
    let width = line.len();
    let mut at = 0usize;
    let mut black = false;
    while at < width {
        let mut run = 0usize;
        while at + run < width && line[at + run] == black {
            run += 1;
        }
        bits.push(run_code(black, run));
        at += run;
        black = !black;
    }
    // A line ending on a colour change owes a final zero-length run of the
    // other colour only if the runs did not already reach the width, which the
    // loop above guarantees they did.
}

/// One line coded two-dimensionally against `reference` — T.6 §2.2's
/// changing-element algorithm, pass, vertical and horizontal modes.
fn encode_2d(line: &[bool], reference: &[bool], bits: &mut BitString) {
    let width = line.len();
    let cur = changing(line);
    let refs = changing(reference);
    let mut a0: isize = -1;
    let mut black = false;

    while a0 < width as isize {
        let a1 = cur
            .iter()
            .copied()
            .find(|&p| p as isize > a0)
            .unwrap_or(width);
        let a2 = cur.iter().copied().find(|&p| p > a1).unwrap_or(width);
        // b1: the first changing element on the reference line right of a0
        // whose own colour is the opposite of a0's.
        let b1 = refs
            .iter()
            .copied()
            .find(|&p| p as isize > a0 && reference[p] != black)
            .unwrap_or(width);
        let b2 = refs.iter().copied().find(|&p| p > b1).unwrap_or(width);

        if b2 < a1 {
            bits.push(PASS);
            a0 = b2 as isize;
        } else if (a1 as isize - b1 as isize).abs() <= 3 {
            let delta = a1 as isize - b1 as isize;
            let code = VERTICAL
                .iter()
                .find(|(_, d)| *d == delta)
                .expect("|delta| <= 3");
            bits.push(code.0);
            a0 = a1 as isize;
            black = !black;
        } else {
            bits.push(HORIZONTAL);
            let start = a0.max(0) as usize;
            bits.push(run_code(black, a1 - start));
            bits.push(run_code(!black, a2 - a1));
            a0 = a2 as isize;
        }
        if a0 >= width as isize {
            break;
        }
    }
}

/// Which coding a fixture asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fax {
    /// Compression 2: one-dimensional, no EOLs, every row byte-aligned (§10).
    ModifiedHuffman,
    /// Compression 3, `T4Options` 0: one-dimensional with an EOL a row.
    G3OneDimensional,
    /// The same with each EOL starting on a byte boundary, the fill bits
    /// T.4 §4.1.3 allows before it: what a decoder told every row is
    /// byte-aligned meets once it skips to the next byte after a row.
    G3OneDimensionalAligned,
    /// One-dimensional with no EOL and no fill: one row's codes after the
    /// last.
    OneDimensionalBare,
    /// Compression 3, `T4Options` 4: each EOL *ending* on a byte boundary, the
    /// fill before it, which is how Section 11 has bit 2 read.
    G3OneDimensionalFilled,
    /// The same without the first row's EOL.
    G3OneDimensionalFilledAfter,
    /// Compression 3, `T4Options` 1: an EOL and a tag bit a row, the first row
    /// one-dimensional and the rest two-dimensional (T.4 §4.2.1.3.1).
    G3Mixed,
    /// The same with each EOL starting on a byte boundary.
    G3MixedAligned,
    /// Compression 3, `T4Options` 5: the same with each EOL ending on one.
    G3MixedFilled,
    /// Compression 4: two-dimensional throughout, no EOLs.
    G4,
}

fn encode_ccitt(rows: &[Vec<bool>], kind: Fax) -> Vec<u8> {
    let width = rows.first().map_or(0, Vec::len);
    let mut bits = BitString::default();
    let mut reference = vec![false; width];
    for (index, row) in rows.iter().enumerate() {
        match kind {
            Fax::ModifiedHuffman => {
                encode_1d(row, &mut bits);
                bits.align();
            }
            Fax::G3OneDimensional
            | Fax::G3OneDimensionalAligned
            | Fax::G3OneDimensionalFilled
            | Fax::G3OneDimensionalFilledAfter => {
                if index > 0 || kind != Fax::G3OneDimensionalFilledAfter {
                    match kind {
                        Fax::G3OneDimensionalAligned => bits.align(),
                        Fax::G3OneDimensional => {}
                        _ => bits.fill_to_end_on_a_byte(EOL.len()),
                    }
                    bits.push(EOL);
                }
                encode_1d(row, &mut bits);
            }
            Fax::OneDimensionalBare => encode_1d(row, &mut bits),
            Fax::G3Mixed | Fax::G3MixedAligned | Fax::G3MixedFilled => {
                match kind {
                    Fax::G3MixedAligned => bits.align(),
                    Fax::G3MixedFilled => bits.fill_to_end_on_a_byte(EOL.len()),
                    _ => {}
                }
                bits.push(EOL);
                if index == 0 {
                    bits.push("1");
                    encode_1d(row, &mut bits);
                } else {
                    bits.push("0");
                    encode_2d(row, &reference, &mut bits);
                }
            }
            Fax::G4 => encode_2d(row, &reference, &mut bits),
        }
        reference = row.clone();
    }
    bits.finish()
}

/// A bilevel pattern with runs of several lengths and rows that differ from
/// their neighbours, so vertical mode, horizontal mode and pass mode are all
/// reached.
fn fax_rows() -> Vec<Vec<bool>> {
    let patterns = [
        "0000000011111111",
        "0011110000111100",
        "0011000000001100",
        "1111111100000000",
        "0101010101010101",
        "0000000000000000",
    ];
    patterns
        .iter()
        .map(|p| p.chars().map(|c| c == '1').collect())
        .collect()
}

// ---- JPEG (T.81), in TIFF Technical Note 2's split form -----------------

struct JpegBits {
    out: Vec<u8>,
    byte: u8,
    used: u32,
}

impl JpegBits {
    fn new() -> JpegBits {
        JpegBits {
            out: Vec::new(),
            byte: 0,
            used: 0,
        }
    }

    fn push(&mut self, bits: &str) {
        for c in bits.chars() {
            self.byte = (self.byte << 1) | u8::from(c == '1');
            self.used += 1;
            if self.used == 8 {
                self.out.push(self.byte);
                // B.1.1.5: a 0xFF in entropy-coded data is followed by a zero.
                if self.byte == 0xFF {
                    self.out.push(0x00);
                }
                self.byte = 0;
                self.used = 0;
            }
        }
    }

    fn finish(mut self) -> Vec<u8> {
        if self.used > 0 {
            // F.1.2.3: the last byte is padded with ones.
            let pad = 8 - self.used;
            self.byte = (self.byte << pad) | ((1u8 << pad) - 1);
            self.out.push(self.byte);
            if self.byte == 0xFF {
                self.out.push(0x00);
            }
        }
        self.out
    }
}

fn marker(kind: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = vec![0xFF, kind];
    out.extend_from_slice(&((payload.len() + 2) as u16).to_be_bytes());
    out.extend_from_slice(payload);
    out
}

/// The abbreviated table-specification datastream `JPEGTables` holds: SOI, a
/// quantisation table, two Huffman tables, EOI.
///
/// The Huffman tables are deliberately **not** Annex K's: a DC table of twelve
/// four-bit codes and an AC table with nothing in it but EOB is legal under
/// B.2.4.2, is a tenth the size, and is what a fixture needs. A decoder that
/// only works with Annex K's tables is broken in a way Annex K would hide.
fn jpeg_tables() -> Vec<u8> {
    let mut out = vec![0xFF, 0xD8];
    // DQT: eight-bit precision, table 0, every step size one.
    let mut dqt = vec![0x00];
    dqt.extend_from_slice(&[1u8; 64]);
    out.extend_from_slice(&marker(0xDB, &dqt));

    // DHT, class 0 (DC) table 0: twelve codes, all of length four.
    let mut dc = vec![0x00];
    let mut counts = [0u8; 16];
    counts[3] = 12;
    dc.extend_from_slice(&counts);
    dc.extend_from_slice(&(0u8..12).collect::<Vec<u8>>());
    out.extend_from_slice(&marker(0xC4, &dc));

    // DHT, class 1 (AC) table 0: one code of length two, the EOB symbol.
    let mut ac = vec![0x10];
    let mut counts = [0u8; 16];
    counts[1] = 1;
    ac.extend_from_slice(&counts);
    ac.push(0x00);
    out.extend_from_slice(&marker(0xC4, &ac));

    out.extend_from_slice(&[0xFF, 0xD9]);
    out
}

/// The abbreviated *image* datastream a strip holds: SOI, SOF0, SOS, the
/// entropy-coded blocks, EOI — and no tables at all.
///
/// Every 8x8 block is flat, so its only non-zero coefficient is the DC one and
/// F(0,0) is exactly eight times the level-shifted sample (T.81 A.3.3). With a
/// step size of one there is nothing to round, which is what makes the
/// round-trip below an equality rather than a tolerance.
fn flat_jpeg(
    blocks_across: usize,
    blocks_down: usize,
    value: impl Fn(usize, usize) -> u8,
) -> Vec<u8> {
    let size = ((blocks_across * 8) as u16, (blocks_down * 8) as u16);
    flat_frame(size, 1, |bx, by, _| value(bx, by))
}

/// [`flat_jpeg`] of so many columns and rows, and components of one scan, the
/// `c`th of block (`bx`, `by`) being `value(bx, by, c)`.
fn flat_frame(
    (width, height): (u16, u16),
    components: u8,
    value: impl Fn(usize, usize, usize) -> u8,
) -> Vec<u8> {
    let mut out = vec![0xFF, 0xD8];

    let mut sof = vec![8u8];
    sof.extend_from_slice(&height.to_be_bytes());
    sof.extend_from_slice(&width.to_be_bytes());
    sof.push(components);
    sof.extend((1..=components).flat_map(|id| [id, 0x11, 0]));
    out.extend_from_slice(&marker(0xC0, &sof));

    let mut sos = vec![components];
    sos.extend((1..=components).flat_map(|id| [id, 0x00]));
    sos.extend_from_slice(&[0, 63, 0]);
    out.extend_from_slice(&marker(0xDA, &sos));

    let mut bits = JpegBits::new();
    let mut previous = vec![0i32; usize::from(components)];
    let (across, down) = (width.div_ceil(8), height.div_ceil(8));
    for (by, bx) in (0..down).flat_map(|by| (0..across).map(move |bx| (by, bx))) {
        for (c, previous) in previous.iter_mut().enumerate() {
            let sample = value(usize::from(bx), usize::from(by), c);
            let dc = 8 * (i32::from(sample) - 128);
            let diff = dc - *previous;
            *previous = dc;
            let category = if diff == 0 {
                0u32
            } else {
                32 - diff.unsigned_abs().leading_zeros()
            };
            // The DC table's code for category c is c in four bits.
            bits.push(&format!("{category:04b}"));
            if category > 0 {
                // F.1.2.1: a negative difference is coded as diff - 1.
                let v = if diff > 0 {
                    diff as u32
                } else {
                    (diff - 1) as u32 & ((1u32 << category) - 1)
                };
                for bit in (0..category).rev() {
                    bits.push(if v >> bit & 1 == 1 { "1" } else { "0" });
                }
            }
            bits.push("00"); // EOB
        }
    }
    out.extend_from_slice(&bits.finish());
    out.extend_from_slice(&[0xFF, 0xD9]);
    out
}

/// An abbreviated image datastream with [`jpeg_tables`] and `markers` in front
/// of its frame: one that needs nothing else.
fn whole_jpeg(markers: &[u8], image: &[u8]) -> Vec<u8> {
    let tables = jpeg_tables();
    [&tables[..tables.len() - 2], markers, &image[2..]].concat()
}

// ---- the header and the directory --------------------------------------

#[test]
fn both_byte_orders_read_the_same_image() {
    let pixels = distinct_rgb(4, 3);
    for little in [true, false] {
        let file = image(
            Simple {
                little,
                width: 4,
                height: 3,
                depth: 8,
                samples: 3,
                photometric: 2,
                compression: 1,
            },
            pixels.clone(),
        );
        let img = tiff_decode(&file, &CAP).expect("decodes");
        assert_eq!((img.width, img.height), (4, 3));
        assert_eq!(img.colour, TiffColour::Rgb);
        assert_eq!(img.bits_per_component, 8);
        assert_eq!(img.data, pixels, "little_endian = {little}");
        assert!(img.complete);
    }
}

#[test]
fn a_file_that_is_not_a_tiff_is_refused_by_name() {
    assert_eq!(tiff_scan(b"").unwrap_err(), TiffError::NotTiff);
    assert_eq!(
        tiff_scan(b"\x89PNG\r\n\x1a\n").unwrap_err(),
        TiffError::NotTiff
    );
    // The right order bytes and the wrong magic.
    assert_eq!(
        tiff_scan(b"II\x00\x00\x08\x00\x00\x00").unwrap_err(),
        TiffError::NotTiff
    );
}

/// BigTIFF is read (`tifffile`'s files in `tests/images/tiff/` carry that);
/// what is refused by name is a magic-43 header whose next four bytes are not
/// the "offsets are eight bytes, then zero" that is the only BigTIFF there is.
#[test]
fn a_bigtiff_header_that_is_not_one_is_refused_by_name() {
    let mut file = image(
        Simple {
            little: true,
            width: 1,
            height: 1,
            depth: 8,
            samples: 1,
            photometric: 1,
            compression: 1,
        },
        vec![9],
    );
    file[2] = 43;
    file[3] = 0;
    // Bytes 4-7 are the classic header's first offset, 8: `08 00 00 00`,
    // which reads as offset size 8 and a zero — so this *is* a BigTIFF
    // header, whose eight-byte first offset then lands nowhere.
    assert_eq!(
        tiff_scan(&file).unwrap_err(),
        TiffError::UnreadableDirectory
    );
    file[4] = 4;
    assert_eq!(tiff_scan(&file).unwrap_err(), TiffError::BigTiff);
}

/// A BigTIFF built here from the same directory: count and offsets eight
/// bytes wide, twenty-byte entries, values up to eight bytes inline.
#[test]
fn a_bigtiff_reads_the_picture_its_classic_twin_does() {
    let pixels = distinct_rgb(3, 2);
    let classic = image(
        Simple {
            little: true,
            width: 3,
            height: 2,
            depth: 8,
            samples: 3,
            photometric: 2,
            compression: 1,
        },
        pixels.clone(),
    );
    for little in [true, false] {
        let big = bigtiff(little, 3, 2, &pixels);
        let a = tiff_decode(&big, &CAP).expect("the BigTIFF decodes");
        let b = tiff_decode(&classic, &CAP).expect("the classic file decodes");
        assert_eq!(a.data, b.data, "little {little}");
        assert_eq!(a.data, pixels);
    }
}

/// A one-strip 8-bit RGB BigTIFF: the header of the BigTIFF proposal
/// (magic 43, offset size 8, zero, first-IFD offset), then an eight-byte entry
/// count, twenty-byte entries and an eight-byte next-IFD offset.
fn bigtiff(little: bool, width: u64, height: u64, strip: &[u8]) -> Vec<u8> {
    let u16b = |v: u16| {
        if little {
            v.to_le_bytes()
        } else {
            v.to_be_bytes()
        }
    };
    let u64b = |v: u64| {
        if little {
            v.to_le_bytes()
        } else {
            v.to_be_bytes()
        }
    };
    // (tag, type, count, value): SHORT 3, LONG8 16.
    let entries: Vec<(u16, u16, u64, u64)> = vec![
        (256, 16, 1, width),
        (257, 16, 1, height),
        (258, 3, 1, 8),
        (259, 3, 1, 1),
        (262, 3, 1, 2),
        (273, 16, 1, 0), // patched below
        (277, 3, 1, 3),
        (278, 16, 1, height),
        (279, 16, 1, strip.len() as u64),
    ];
    let ifd = 16u64;
    let strip_at = ifd + 8 + 20 * entries.len() as u64 + 8;
    let mut out = Vec::new();
    out.extend_from_slice(if little { b"II" } else { b"MM" });
    out.extend_from_slice(&u16b(43));
    out.extend_from_slice(&u16b(8));
    out.extend_from_slice(&u16b(0));
    out.extend_from_slice(&u64b(ifd));
    out.extend_from_slice(&u64b(entries.len() as u64));
    for (tag, kind, count, value) in entries {
        let value = if tag == 273 { strip_at } else { value };
        out.extend_from_slice(&u16b(tag));
        out.extend_from_slice(&u16b(kind));
        out.extend_from_slice(&u64b(count));
        // Left-justified in the eight-byte field, as p.15 has it for four.
        let mut field = if kind == 3 {
            u16b(value as u16).to_vec()
        } else {
            u64b(value).to_vec()
        };
        field.resize(8, 0);
        out.extend_from_slice(&field);
    }
    out.extend_from_slice(&u64b(0));
    assert_eq!(out.len() as u64, strip_at);
    out.extend_from_slice(strip);
    out
}

/// A directory whose `NextIFD` points at itself. Without the guard this walks
/// until something else stops it, and nothing else would.
#[test]
fn a_directory_chain_that_cycles_is_cut_and_reported() {
    let mut file = image(
        Simple {
            little: true,
            width: 2,
            height: 1,
            depth: 8,
            samples: 1,
            photometric: 1,
            compression: 1,
        },
        vec![1, 2],
    );
    // The next-IFD pointer sits after the entry array; point it at the
    // directory itself, which is at offset 8.
    let entries = u16::from_le_bytes([file[8], file[9]]) as usize;
    let next_at = 8 + 2 + 12 * entries;
    file[next_at..next_at + 4].copy_from_slice(&8u32.to_le_bytes());

    let scan = tiff_scan(&file).expect("the first directory is still readable");
    assert_eq!(scan.pages, 1);
    assert!(scan.warnings.contains(&Warning::TiffDirectoryCycle));
    assert_eq!(scan.decode(&CAP).expect("decodes").data, vec![1, 2]);
}

/// A file of so many directories, each of the same dot of one byte, whose last
/// goes on at the directory `then`, or nowhere.
fn directories(count: usize, then: Option<usize>) -> Vec<u8> {
    const FIELDS: [(u16, u32); 7] = [
        (TAG_IMAGE_WIDTH, 1),
        (TAG_IMAGE_LENGTH, 1),
        (TAG_COMPRESSION, 1),
        (TAG_PHOTOMETRIC, 1),
        (TAG_STRIP_OFFSETS, 8),
        (TAG_ROWS_PER_STRIP, 1),
        (TAG_STRIP_BYTE_COUNTS, 1),
    ];
    let place = |directory: usize| (12 + directory * (2 + 12 * FIELDS.len() + 4)) as u32;
    let mut file = [&b"II*\0"[..], &place(0).to_le_bytes(), &[0xFF, 0, 0, 0]].concat();
    for directory in 0..count {
        file.extend((FIELDS.len() as u16).to_le_bytes());
        for (tag, value) in FIELDS {
            file.extend(tag.to_le_bytes());
            // One LONG.
            file.extend([4, 0, 1, 0, 0, 0]);
            file.extend(value.to_le_bytes());
        }
        let next = match directory + 1 == count {
            true => then.map_or(0, place),
            false => place(directory + 1),
        };
        file.extend(next.to_le_bytes());
    }
    file
}

/// What a file has past the directories that are read of it is counted, and no
/// more is said of a file that is read to its end: neither that it has more, nor
/// that its chain leads back.
#[test]
fn the_directories_past_the_bound_are_counted() {
    let read = |file: &[u8]| {
        let last = tiff_scan_directory(file, MAX_TIFF_IFDS - 1).expect("the last that is read");
        let past = tiff_scan_directory(file, MAX_TIFF_IFDS);
        assert_eq!(past.err(), Some(TiffError::UnreadableDirectory));
        assert_eq!(last.pages as usize, MAX_TIFF_IFDS);
        let cycles = last.warnings.contains(&Warning::TiffDirectoryCycle);
        (tiff_directories_left(file), cycles)
    };
    let most = MAX_TIFF_IFDS;
    assert_eq!(read(&directories(most, None)), (0, false));
    assert_eq!(read(&directories(most + 1, None)), (1, false));
    assert_eq!(read(&directories(most + 136, None)), (136, false));
    // A chain that leads back has no more than the directories that are in it.
    assert_eq!(read(&directories(most, Some(0))), (0, true));
    assert_eq!(read(&directories(most + 6, Some(3))), (6, false));
    assert_eq!(read(&directories(most + 6, Some(most + 2))), (6, false));
    // No more of them are counted than is said, however many there are.
    let many = directories(most + MOST_COUNTED + 9, None);
    assert_eq!(read(&many), (MOST_COUNTED, false));

    assert_eq!(tiff_directories_left(&directories(3, None)), 0);
    assert_eq!(tiff_directories_left(b"no TIFF"), 0);
}

#[test]
fn a_field_whose_type_is_unknown_is_skipped_rather_than_fatal() {
    let mut file = TiffFile::new(true)
        .tag(long(TAG_IMAGE_WIDTH, 2))
        .tag(long(TAG_IMAGE_LENGTH, 1))
        .tag(short(TAG_BITS_PER_SAMPLE, 8))
        .tag(short(TAG_COMPRESSION, 1))
        .tag(short(TAG_PHOTOMETRIC, 1))
        .tag(short(TAG_SAMPLES_PER_PIXEL, 1))
        .tag(long(TAG_ROWS_PER_STRIP, 1))
        // p.16: an unknown *type* is skipped, unlike an unknown tag.
        .tag(Tag {
            tag: 700,
            kind: 999,
            values: Values::Longs(vec![7]),
        })
        .segments(vec![vec![3, 4]], false)
        .build();
    assert_eq!(tiff_decode(&file, &CAP).expect("decodes").data, vec![3, 4]);
    // And the same file with the field's *tag* unknown but its type legal.
    file = TiffFile::new(true)
        .tag(long(TAG_IMAGE_WIDTH, 2))
        .tag(long(TAG_IMAGE_LENGTH, 1))
        .tag(short(TAG_BITS_PER_SAMPLE, 8))
        .tag(short(TAG_COMPRESSION, 1))
        .tag(short(TAG_PHOTOMETRIC, 1))
        .tag(short(TAG_SAMPLES_PER_PIXEL, 1))
        .tag(long(TAG_ROWS_PER_STRIP, 1))
        .tag(long(60_000, 7))
        .segments(vec![vec![3, 4]], false)
        .build();
    assert_eq!(tiff_decode(&file, &CAP).expect("decodes").data, vec![3, 4]);
}

#[test]
fn the_resolution_tags_are_read_as_the_rationals_they_are() {
    let file = TiffFile::new(false)
        .tag(long(TAG_IMAGE_WIDTH, 1))
        .tag(long(TAG_IMAGE_LENGTH, 1))
        .tag(short(TAG_BITS_PER_SAMPLE, 8))
        .tag(short(TAG_COMPRESSION, 1))
        .tag(short(TAG_PHOTOMETRIC, 1))
        .tag(short(TAG_SAMPLES_PER_PIXEL, 1))
        .tag(long(TAG_ROWS_PER_STRIP, 1))
        .tag(rational(TAG_X_RESOLUTION, 300, 1))
        .tag(rational(TAG_Y_RESOLUTION, 600, 2))
        .tag(short(TAG_RESOLUTION_UNIT, 3))
        .segments(vec![vec![0x40]], false)
        .build();
    let scan = tiff_scan(&file).expect("scans");
    let resolution = scan.resolution.expect("both rationals are present");
    assert_eq!(resolution.x, (300, 1));
    assert_eq!(resolution.y, (600, 2));
    assert_eq!(resolution.unit, 3);
}

// ---- photometric interpretations ---------------------------------------

#[test]
fn white_is_zero_is_inverted_and_black_is_zero_is_not() {
    let samples = vec![0u8, 64, 192, 255];
    let dark = image(
        Simple {
            little: true,
            width: 4,
            height: 1,
            depth: 8,
            samples: 1,
            photometric: 0,
            compression: 1,
        },
        samples.clone(),
    );
    let light = image(
        Simple {
            little: true,
            width: 4,
            height: 1,
            depth: 8,
            samples: 1,
            photometric: 1,
            compression: 1,
        },
        samples.clone(),
    );
    assert_eq!(
        tiff_decode(&dark, &CAP).expect("decodes").data,
        vec![255, 191, 63, 0],
        "PhotometricInterpretation 0: sample 0 is white"
    );
    assert_eq!(
        tiff_decode(&light, &CAP).expect("decodes").data,
        samples,
        "PhotometricInterpretation 1: sample 0 is black"
    );
}

#[test]
fn a_palette_is_applied_from_three_arrays_rather_than_from_triples() {
    // p.23: all the reds, then all the greens, then all the blues — which is
    // not PLTE's layout and not `/Indexed`'s, and the one thing about a TIFF
    // palette a reader written from either of those gets wrong.
    let map: Vec<u16> = vec![
        0, 65535, 0, 65535, // red
        0, 0, 65535, 65535, // green
        0, 0, 0, 65535, // blue
    ];
    let file = TiffFile::new(true)
        .tag(long(TAG_IMAGE_WIDTH, 4))
        .tag(long(TAG_IMAGE_LENGTH, 1))
        .tag(short(TAG_BITS_PER_SAMPLE, 2))
        .tag(short(TAG_COMPRESSION, 1))
        .tag(short(TAG_PHOTOMETRIC, 3))
        .tag(short(TAG_SAMPLES_PER_PIXEL, 1))
        .tag(long(TAG_ROWS_PER_STRIP, 1))
        .tag(shorts(TAG_COLOR_MAP, &map))
        // Indices 0, 1, 2, 3 at two bits each, high-order bit first.
        .segments(vec![vec![0b00_01_10_11]], false)
        .build();
    let img = tiff_decode(&file, &CAP).expect("decodes");
    assert_eq!(img.colour, TiffColour::Rgb);
    assert_eq!(img.data, vec![0, 0, 0, 255, 0, 0, 0, 255, 0, 255, 255, 255]);
}

#[test]
fn a_color_map_written_at_eight_bits_is_read_as_one() {
    // The defect the module note names: every value at or below 255, which no
    // 16-bit map of a real image ever is.
    let map: Vec<u16> = vec![0, 255, 0, 128, 0, 64];
    let file = TiffFile::new(true)
        .tag(long(TAG_IMAGE_WIDTH, 2))
        .tag(long(TAG_IMAGE_LENGTH, 1))
        .tag(short(TAG_BITS_PER_SAMPLE, 1))
        .tag(short(TAG_COMPRESSION, 1))
        .tag(short(TAG_PHOTOMETRIC, 3))
        .tag(short(TAG_SAMPLES_PER_PIXEL, 1))
        .tag(long(TAG_ROWS_PER_STRIP, 1))
        .tag(shorts(TAG_COLOR_MAP, &map))
        .segments(vec![vec![0b01_000000]], false)
        .build();
    let img = tiff_decode(&file, &CAP).expect("decodes");
    assert!(img.warnings.contains(&Warning::TiffColorMapIsEightBit));
    assert_eq!(img.data, vec![0, 0, 0, 255, 128, 64]);
}

#[test]
fn a_palette_image_with_no_color_map_is_refused() {
    let file = image(
        Simple {
            little: true,
            width: 2,
            height: 1,
            depth: 8,
            samples: 1,
            photometric: 3,
            compression: 1,
        },
        vec![0, 1],
    );
    assert_eq!(
        tiff_decode(&file, &CAP).unwrap_err(),
        TiffError::MissingColorMap
    );
}

/// **8, CIE L\*a\*b\* (§23)**: `L*` unsigned, `a*` and `b*` two's complement,
/// handed back with `a*` and `b*`'s top bit flipped — `-128`, `-1`, `0`, `1`
/// and `127` become `0`, `127`, `128`, `129` and `255`, and `L*` is untouched —
/// at 8 bits and at 16, where the flip is of the sixteenth bit.
#[test]
fn a_cielab_image_is_handed_back_in_offset_binary() {
    let shape = |depth: u16| Simple {
        little: true,
        width: 5,
        height: 1,
        depth,
        samples: 3,
        photometric: 8,
        compression: 1,
    };
    let signed: [i8; 5] = [-128, -1, 0, 1, 127];
    let strip: Vec<u8> = signed
        .iter()
        .enumerate()
        .flat_map(|(at, &v)| [at as u8 * 50, v as u8, v.wrapping_neg() as u8])
        .collect();
    let img = tiff_decode(&image(shape(8), strip), &CAP).expect("decodes");
    assert_eq!(img.colour, TiffColour::Lab);
    assert_eq!(img.bits_per_component, 8);
    let want: Vec<u8> = signed
        .iter()
        .enumerate()
        .flat_map(|(at, &v)| {
            [
                at as u8 * 50,
                (i16::from(v) + 128) as u8,
                (i16::from(v.wrapping_neg()) + 128) as u8,
            ]
        })
        .collect();
    assert_eq!(img.data, want);

    // Sixteen bits, little-endian in the file and big-endian out.
    let wide: [i16; 3] = [-32768, -256, 300];
    let strip: Vec<u8> = wide
        .iter()
        .flat_map(|&v| {
            let mut px = Vec::new();
            px.extend_from_slice(&1000u16.to_le_bytes());
            px.extend_from_slice(&v.to_le_bytes());
            px.extend_from_slice(&0i16.to_le_bytes());
            px
        })
        .collect();
    let mut shape16 = shape(16);
    shape16.width = 3;
    let img = tiff_decode(&image(shape16, strip), &CAP).expect("decodes");
    assert_eq!(img.colour, TiffColour::Lab);
    assert_eq!(img.bits_per_component, 16);
    let words: Vec<u16> = img
        .data
        .chunks_exact(2)
        .map(|p| u16::from_be_bytes([p[0], p[1]]))
        .collect();
    let want: Vec<u16> = wide
        .iter()
        .flat_map(|&v| [1000, (i32::from(v) + 32768) as u16, 32768])
        .collect();
    assert_eq!(words, want);
}

/// A file of three samples a pixel, `bits` bits each, under `fields` as well.
fn three(bits: u16, size: (u32, u32), photometric: u16, fields: Vec<Tag>) -> TiffFile {
    let file = TiffFile::new(false)
        .tag(long(TAG_IMAGE_WIDTH, size.0))
        .tag(long(TAG_IMAGE_LENGTH, size.1))
        .tag(shorts(TAG_BITS_PER_SAMPLE, &[bits; 3]))
        .tag(short(TAG_PHOTOMETRIC, photometric))
        .tag(short(TAG_SAMPLES_PER_PIXEL, 3));
    fields.into_iter().fold(file, TiffFile::tag)
}

/// `values` of `bits` bits each, most significant first, padded to a byte.
fn in_bits(bits: u32, values: &[u64]) -> Vec<u8> {
    let ones = values
        .iter()
        .flat_map(|v| (0..bits).rev().map(move |bit| v >> bit & 1));
    let ones: Vec<u64> = ones.collect();
    let byte = |eight: &[u64]| {
        let held = eight.iter().fold(0, |held, bit| held << 1 | bit);
        (held << (8 - eight.len())) as u8
    };
    ones.chunks(8).map(byte).collect()
}

/// The samples of an image, whichever of a byte or two each is.
fn samples_of(img: &TiffImage) -> Vec<u32> {
    let bytes = usize::from(img.bits_per_component / 8);
    let each = img.data.chunks_exact(bytes);
    each.map(|s| s.iter().fold(0, |held, &b| held << 8 | u32::from(b)))
        .collect()
}

/// **`L*a*b*` at another depth is the same two lines in other steps** (§23):
/// `L*` 0 to 100 over all of its codes, and `a*` and `b*` 256 units from end to
/// end, whose code of nought is in the middle, 128 of the 256 there are at eight
/// bits.
#[test]
fn a_cielab_image_is_read_at_every_depth() {
    // Depth; codes of L*, a* and b*; and the samples they are, at 8 or 16 bits.
    for (bits, codes, expect) in [
        (1u16, [1u64, 0, 1], [255u32, 128, 0]),
        // 10 of 15 is 170 of 255; 7 is 112 units; -8 is -128.
        (4, [10, 7, 8], [170, 128 + 112, 0]),
        (2, [1, 1, 2], [85, 128 + 64, 0]),
        (8, [200, 0xFB, 20], [200, 128 - 5, 128 + 20]),
        (16, [1000, 0xFF00, 300], [1000, 32_768 - 256, 32_768 + 300]),
        // The most L* there is; -1 of 2^31 is nought in 2^15; and a half of one
        // sixteen-bit step more than 300 of them rounds up.
        (
            32,
            [0xFFFF_FFFF, 0xFFFF_FFFF, (300 << 16) + 0x8000],
            [65_535, 32_768, 32_768 + 301],
        ),
    ] {
        let fields = vec![short(TAG_COMPRESSION, 1), long(TAG_ROWS_PER_STRIP, 1)];
        let file = three(bits, (1, 1), 8, fields);
        let file = file.segments(vec![in_bits(u32::from(bits), &codes)], false);
        let img = tiff_decode(&file.build(), &CAP).expect("decodes");
        assert_eq!(img.colour, TiffColour::Lab, "{bits} bits");
        assert_eq!(img.bits_per_component, if bits > 8 { 16 } else { 8 });
        assert_eq!(samples_of(&img), expect, "{bits} bits");
    }
}

/// **`SampleFormat` says nothing of `L*a*b*` that §23 does not**: unsigned for
/// all, signed for all, the one for `L*` and the other for the rest, and no
/// field at all are one image. In floating point a sample is `L*`, `a*` or `b*`
/// itself, held to the lines' ends.
#[test]
fn a_cielab_image_is_read_under_every_sample_format() {
    let own = |formats: Option<[u16; 3]>| {
        let mut fields = vec![short(TAG_COMPRESSION, 1), long(TAG_ROWS_PER_STRIP, 1)];
        fields.extend(formats.map(|formats| shorts(TAG_SAMPLE_FORMAT, &formats)));
        let file = three(8, (2, 1), 8, fields);
        file.segments(vec![vec![200, 0xFB, 20, 255, 127, 0x80]], false)
            .build()
    };
    for formats in [
        None,
        Some([1; 3]),
        Some([4; 3]),
        Some([2; 3]),
        Some([1, 2, 2]),
    ] {
        let img = tiff_decode(&own(formats), &CAP).expect("decodes");
        assert_eq!(img.data, [200, 123, 148, 255, 255, 0], "{formats:?}");
    }

    let float = |bits: u16, strip: Vec<u8>| {
        let fields = vec![
            short(TAG_COMPRESSION, 1),
            long(TAG_ROWS_PER_STRIP, 1),
            shorts(TAG_SAMPLE_FORMAT, &[3; 3]),
        ];
        three(bits, (2, 1), 8, fields)
            .segments(vec![strip], false)
            .build()
    };
    let numbers = [50.0f32, -10.5, 64.0, 120.0, -300.0, 128.0];
    let expect = [
        // Half of 65 535 rounds up; 117.5 and 192 units above the bottom of 256.
        32_768u32,
        (128 * 256 - 10 * 256 - 128),
        192 * 256,
        // Past the ends.
        65_535,
        0,
        65_535,
    ];
    let singles: Vec<u8> = numbers.iter().flat_map(|v| v.to_be_bytes()).collect();
    let doubles = numbers.iter().flat_map(|&v| f64::from(v).to_be_bytes());
    // binary16: 1.5625 x 2^5, -1.3125 x 2^3, 2^6, 1.875 x 2^6, -1.171875 x 2^8
    // and 2^7.
    let halves = [0x5240u16, 0xC940, 0x5400, 0x5780, 0xDCB0, 0x5800];
    let halves = halves.iter().flat_map(|v| v.to_be_bytes());
    for (bits, strip) in [
        (32, singles),
        (64, doubles.collect()),
        (16, halves.collect()),
    ] {
        let img = tiff_decode(&float(bits, strip), &CAP).expect("decodes");
        assert_eq!(samples_of(&img), expect, "{bits} bits");
    }

    // Two number lines that no reading of §23 has.
    assert_eq!(
        tiff_decode(&own(Some([1, 3, 3])), &CAP).unwrap_err(),
        TiffError::UnsupportedSampleFormat(3)
    );
}

/// "1 implies L* only, for monochrome data" (§23): the lightness, and no chroma;
/// with an extra sample beside it, an opacity.
#[test]
fn a_cielab_image_of_one_sample_is_its_lightness() {
    let file = |samples: u16, strip: Vec<u8>| {
        TiffFile::new(true)
            .tag(long(TAG_IMAGE_WIDTH, 2))
            .tag(long(TAG_IMAGE_LENGTH, 1))
            .tag(shorts(TAG_BITS_PER_SAMPLE, &vec![8; usize::from(samples)]))
            .tag(short(TAG_COMPRESSION, 1))
            .tag(short(TAG_PHOTOMETRIC, 8))
            .tag(short(TAG_SAMPLES_PER_PIXEL, samples))
            .segments(vec![strip], false)
            .build()
    };
    let img = tiff_decode(&file(1, vec![10, 240]), &CAP).expect("decodes");
    assert_eq!(img.colour, TiffColour::Lab);
    assert_eq!(img.data, [10, 128, 128, 240, 128, 128]);
    assert!(img.warnings.is_empty());
    let img = tiff_decode(&file(2, vec![10, 7, 240, 9]), &CAP).expect("decodes");
    assert_eq!(img.colour, TiffColour::LabAlpha);
    assert_eq!(img.data, [10, 128, 128, 7, 240, 128, 128, 9]);
}

/// "JPEG compression applies" (§23), to "the same data that would be stored in
/// the TIFF file if no compression were used" (Technical Note 2): the codes of
/// two's complement, converted from no luminance coding whatever a marker says.
/// JPEG 2000 is the same.
#[test]
fn a_cielab_image_is_read_out_of_a_coded_picture() {
    let codes = [90u8, 0xFB, 20];
    let frame = flat_frame((8, 8), 3, |_, _, c| codes[c]);
    let adobe = marker(0xEE, b"Adobe\x00\x64\x00\x00\x00\x00\x01");
    let jpeg = whole_jpeg(&adobe, &frame);
    let samples = codes.repeat(64);
    let source = crate::JpxSource {
        width: 8,
        height: 8,
        components: 3,
        precision: 8,
        signed: false,
        colour: crate::JpxColour::Srgb,
        stride: 24,
        data: &samples,
    };
    let codestream = crate::jpx_encode(&source, &crate::JpxOptions::default());
    for (compression, strip) in [(7u16, jpeg), (34712, codestream.expect("it encodes"))] {
        let fields = vec![
            short(TAG_COMPRESSION, compression),
            long(TAG_ROWS_PER_STRIP, 8),
        ];
        let file = three(8, (8, 8), 8, fields).segments(vec![strip], false);
        let img = tiff_decode(&file.build(), &CAP).expect("decodes");
        assert_eq!(img.colour, TiffColour::Lab);
        for pixel in img.data.chunks_exact(3) {
            let near = |c: usize, own: u8| pixel[c].abs_diff(own) <= 1;
            assert!(
                near(0, 90) && near(1, 128 - 5) && near(2, 128 + 20),
                "{compression}: {pixel:?}"
            );
        }
    }
    // A fax has bits, and no colours.
    for (photometric, compression) in [(8, 3), (6, 4), (6, 2)] {
        let fields = vec![short(TAG_COMPRESSION, compression)];
        let file = three(8, (8, 1), photometric, fields).segments(vec![vec![0; 24]], false);
        assert_eq!(
            tiff_decode(&file.build(), &CAP).unwrap_err(),
            TiffError::UnsupportedCompression(compression)
        );
    }
}

// ---- YCbCr -------------------------------------------------------------

/// The colour of one Y, Cb and Cr by §20's `FullRangeValue` and §21's formulas,
/// at `bits` bits a sample in and 8 or 16 out.
fn section_21(codes: [u32; 3], bits: u32, luma: [f64; 3], reference: [f64; 6]) -> [u32; 3] {
    let coding = [
        (1u32 << bits) - 1,
        (1 << (bits - 1)) - 1,
        (1 << (bits - 1)) - 1,
    ];
    let full = |c: usize| {
        let (black, white) = (reference[2 * c], reference[2 * c + 1]);
        (f64::from(codes[c]) - black) * f64::from(coding[c]) / (white - black)
    };
    let (y, cb, cr) = (full(0), full(1), full(2));
    let [luma_red, luma_green, luma_blue] = luma;
    let red = cr * (2.0 - 2.0 * luma_red) + y;
    let blue = cb * (2.0 - 2.0 * luma_blue) + y;
    let green = (y - luma_blue * blue - luma_red * red) / luma_green;
    let most = if bits > 8 { 65_535.0 } else { 255.0 };
    [red, green, blue].map(|v| {
        let level = (v / f64::from(coding[0])).clamp(0.0, 1.0);
        (level * most).round() as u32
    })
}

const CCIR_601: [f64; 3] = [0.299, 0.587, 0.114];
const NO_HEADROOM: [f64; 6] = [0.0, 255.0, 128.0, 255.0, 128.0, 255.0];

/// Tag 532 of six codes, each over one.
fn reference(codes: [u32; 6]) -> Tag {
    Tag {
        tag: 532,
        kind: 5,
        values: Values::Rationals(codes.map(|code| (code, 1)).to_vec()),
    }
}

/// Tag 529 of three parts of `of`.
fn coefficients(parts: [u32; 3], of: u32) -> Tag {
    Tag {
        tag: 529,
        kind: 5,
        values: Values::Rationals(parts.map(|part| (part, of)).to_vec()),
    }
}

/// **A YCbCr image is the colour that §21's formulas have it be**, with the
/// luminance of CCIR 601-1 or of 709, with codes kept above white and below
/// black or none, at eight bits and at sixteen, in either byte order.
#[test]
fn a_ycbcr_image_is_the_colour_section_21_has() {
    let pixels = [
        [100u32, 128, 128],
        [235, 128, 128],
        [15, 128, 128],
        [76, 85, 255],
        [150, 44, 21],
        [29, 255, 107],
        [200, 90, 160],
        [255, 0, 0],
    ];
    // What a grey, a white and a red are, from the text and not the formula.
    let known = section_21(pixels[0], 8, CCIR_601, NO_HEADROOM);
    assert_eq!(known, [100; 3], "no chrominance is a grey");
    let video = [15, 235, 128, 240, 128, 240];
    let video_f = video.map(f64::from);
    assert_eq!(section_21(pixels[1], 8, CCIR_601, video_f), [255; 3]);
    assert_eq!(section_21(pixels[2], 8, CCIR_601, video_f), [0; 3]);
    assert_eq!(section_21(pixels[3], 8, CCIR_601, NO_HEADROOM), [254, 0, 0]);

    let bt709 = [0.2125, 0.7154, 0.0721];
    let headless = NO_HEADROOM.map(|code| code as u32);
    for (what, fields, luma, codes) in [
        (
            "as most are",
            vec![reference(headless)],
            CCIR_601,
            NO_HEADROOM,
        ),
        ("no field", vec![], CCIR_601, NO_HEADROOM),
        // §20's default, which "is inappropriate for Class Y".
        (
            "an RGB image's",
            vec![reference([0, 255, 0, 255, 0, 255])],
            CCIR_601,
            NO_HEADROOM,
        ),
        ("video's codes", vec![reference(video)], CCIR_601, video_f),
        (
            "709 in video's codes",
            vec![coefficients([2125, 7154, 721], 10_000), reference(video)],
            bt709,
            video_f,
        ),
    ] {
        for little in [true, false] {
            let mut file = three(8, (8, 1), 6, fields.clone())
                .tag(short(TAG_COMPRESSION, 1))
                .tag(shorts(530, &[1, 1]));
            file.little = little;
            let strip = pixels.iter().flatten().map(|&code| code as u8).collect();
            let img = tiff_decode(&file.segments(vec![strip], false).build(), &CAP);
            let img = img.expect("decodes");
            assert_eq!((img.colour, img.bits_per_component), (TiffColour::Rgb, 8));
            let expect = pixels.map(|codes_of| section_21(codes_of, 8, luma, codes));
            assert_eq!(samples_of(&img), expect.concat(), "{what}");
        }
    }

    // Sixteen bits: 257 times as many codes, and as many of the coding range.
    let wide = [0.0, 65_535.0, 32_768.0, 65_535.0, 32_768.0, 65_535.0];
    for little in [true, false] {
        let mut file = three(16, (8, 1), 6, vec![shorts(530, &[1, 1])]);
        file.little = little;
        let strip = pixels.iter().flatten().flat_map(|&code| match little {
            true => (code as u16 * 257).to_le_bytes(),
            false => (code as u16 * 257).to_be_bytes(),
        });
        let img = tiff_decode(&file.segments(vec![strip.collect()], false).build(), &CAP);
        let img = img.expect("decodes");
        assert_eq!(img.bits_per_component, 16);
        let expect = pixels.map(|codes| section_21(codes.map(|c| c * 257), 16, CCIR_601, wide));
        assert_eq!(samples_of(&img), expect.concat());
    }
}

/// **A subsampled image is in data units, or in planes of fewer samples** (§21,
/// and Technical Note 2's changes to it): a group of luminance row by row, the
/// Cb and the Cr of all of it, padded to whole groups at the right and the
/// bottom; "Y00, Y01, Y02, Y03, Y10, Y11, Y12, Y13, Cb00, Cr00, Y04, Y05" of one
/// of 4 by 2. In strips and in tiles, with each coding of bytes.
#[test]
fn a_subsampled_image_puts_each_group_of_luminance_with_its_chrominance() {
    let (width, height) = (18usize, 11usize);
    let luminance = |x: usize, y: usize| (30 + (x * 11 + y * 17) % 200) as u8;
    let chrominance = |c: usize, x: usize, y: usize| (60 + (c * 31 + x * 23 + y * 41) % 140) as u8;
    for (across, down) in [
        (2usize, 2usize),
        (2, 1),
        (4, 1),
        (4, 2),
        (4, 4),
        (1, 1),
        (1, 2),
    ] {
        // The rows and columns of a segment of so many from (x, y) on, in units.
        let units = |x: usize, y: usize, w: usize, h: usize| -> Vec<u8> {
            let mut out = Vec::new();
            for uy in 0..h.div_ceil(down) {
                for ux in 0..w.div_ceil(across) {
                    for row in 0..down {
                        for col in 0..across {
                            let at = (x + ux * across + col, y + uy * down + row);
                            out.push(luminance(at.0, at.1));
                        }
                    }
                    let (cx, cy) = (x / across + ux, y / down + uy);
                    out.extend([chrominance(0, cx, cy), chrominance(1, cx, cy)]);
                }
            }
            out
        };
        let plane = |c: usize, x: usize, y: usize, w: usize, h: usize| -> Vec<u8> {
            let (sx, sy) = if c == 0 { (1, 1) } else { (across, down) };
            let rows = (0..h.div_ceil(sy))
                .flat_map(|row| (0..w.div_ceil(sx)).map(move |col| (x / sx + col, y / sy + row)));
            rows.map(|(x, y)| match c {
                0 => luminance(x, y),
                _ => chrominance(c - 1, x, y),
            })
            .collect()
        };
        let expect: Vec<u32> = (0..height)
            .flat_map(|y| (0..width).map(move |x| (x, y)))
            .flat_map(|(x, y)| {
                let (cx, cy) = (x / across, y / down);
                let codes = [
                    luminance(x, y),
                    chrominance(0, cx, cy),
                    chrominance(1, cx, cy),
                ];
                section_21(codes.map(u32::from), 8, CCIR_601, NO_HEADROOM)
            })
            .collect();

        // Strips of four rows, the last of three; and tiles of 16 by 16.
        let strips: Vec<(usize, usize)> = vec![(0, 4), (4, 4), (8, 3)];
        let tiles: Vec<(usize, usize)> = vec![(0, 0), (16, 0)];
        for (tiled, planar) in [(false, false), (true, false), (false, true), (true, true)] {
            let segments: Vec<Vec<u8>> = match (tiled, planar) {
                (false, false) => strips.iter().map(|&(y, h)| units(0, y, width, h)).collect(),
                (true, false) => tiles.iter().map(|&(x, y)| units(x, y, 16, 16)).collect(),
                (false, true) => (0..3)
                    .flat_map(|c| strips.iter().map(move |&(y, h)| plane(c, 0, y, width, h)))
                    .collect(),
                (true, true) => (0..3)
                    .flat_map(|c| tiles.iter().map(move |&(x, y)| plane(c, x, y, 16, 16)))
                    .collect(),
            };
            for compression in [1u16, 5, 8, 32773] {
                let coded = segments.iter().map(|segment| match compression {
                    5 => encode_lzw(segment, true, true),
                    8 => crate::zlib_compress(segment),
                    32773 => encode_packbits(segment),
                    _ => segment.clone(),
                });
                let mut file = three(8, (18, 11), 6, vec![short(TAG_COMPRESSION, compression)])
                    .tag(shorts(530, &[across as u16, down as u16]))
                    .tag(short(TAG_PLANAR_CONFIGURATION, 1 + u16::from(planar)));
                file = match tiled {
                    false => file.tag(long(TAG_ROWS_PER_STRIP, 4)),
                    true => file
                        .tag(long(TAG_TILE_WIDTH, 16))
                        .tag(long(TAG_TILE_LENGTH, 16)),
                };
                let file = file.segments(coded.collect(), tiled).build();
                let img = tiff_decode(&file, &CAP).expect("decodes");
                let what = format!("{across} by {down}, {compression}, {tiled}, {planar}");
                assert!(img.complete, "{what}");
                assert_eq!(samples_of(&img), expect, "{what}");
            }
        }
    }
}

/// The field's default is 2 and 2, and a strip that is not there is black, not
/// the green that code zero would be.
#[test]
fn a_ycbcr_image_defaults_to_groups_of_two_by_two_and_lacks_to_black() {
    let file = three(8, (2, 4), 6, vec![long(TAG_ROWS_PER_STRIP, 2)]);
    let unit = vec![90, 100, 110, 120, 128, 128];
    let file = file.segments(vec![unit, Vec::new()], false).build();
    let img = tiff_decode(&file, &CAP).expect("decodes");
    let grey = [90, 100, 110, 120].map(|v| [v; 3]).concat();
    assert_eq!(img.data, [grey, vec![0; 12]].concat());
    assert!(!img.complete);
}

/// **A JPEG's YCbCr is converted by the file's numbers** where they are not
/// JFIF's, which its decoder has; and a plane of chrominance that is a JPEG of
/// its own has as many samples as its header says (Technical Note 2, "Special
/// considerations for PlanarConfiguration 2").
#[test]
fn a_jpeg_strip_of_ycbcr_is_converted_by_the_files_numbers() {
    let codes = [120u8, 90, 180];
    let whole = whole_jpeg(&[], &flat_frame((16, 16), 3, |_, _, c| codes[c]));
    let video = [15u32, 235, 128, 240, 128, 240];
    let expect = section_21(codes.map(u32::from), 8, CCIR_601, video.map(f64::from));
    let near = |img: &TiffImage, expect: [u32; 3]| {
        let each = img.data.chunks_exact(3);
        each.into_iter().all(|pixel| {
            let apart = |c: usize| u32::from(pixel[c]).abs_diff(expect[c]);
            // A level of the transform's rounding, and what the formulas make
            // of it.
            (0..3).all(|c| apart(c) <= 4)
        })
    };
    let strip = |fields: Vec<Tag>, segments: Vec<Vec<u8>>| {
        let file = three(8, (16, 16), 6, fields).tag(short(TAG_COMPRESSION, 7));
        let file = file
            .tag(long(TAG_ROWS_PER_STRIP, 16))
            .segments(segments, false);
        tiff_decode(&file.build(), &CAP).expect("decodes")
    };
    let img = strip(vec![reference(video)], vec![whole.clone()]);
    assert!(near(&img, expect), "{:?} for {expect:?}", &img.data[..3]);
    let plain = section_21(codes.map(u32::from), 8, CCIR_601, NO_HEADROOM);
    assert!(!near(&img, plain), "the two are apart");
    let img = strip(vec![], vec![whole]);
    assert!(near(&img, plain));

    // Three planes: the chrominance at half the columns and rows, which the
    // field says; and at all of them, which it does not say.
    let grey = |size: u16, value: u8| {
        whole_jpeg(
            &[],
            &flat_frame((size, size), 1, |bx, _, _| value + bx as u8 * 10),
        )
    };
    let planar = short(TAG_PLANAR_CONFIGURATION, 2);
    for (size, fields) in [
        (8, vec![planar.clone(), shorts(530, &[2, 2])]),
        (16, vec![planar.clone(), shorts(530, &[1, 1])]),
        (16, vec![planar]),
    ] {
        let planes = vec![grey(16, 120), grey(size, 90), grey(size, 180)];
        let img = strip(fields, planes);
        assert!(img.complete, "{size}");
        for (at, pixel) in img.data.chunks_exact(3).enumerate() {
            let block = |size: u16| (at % 16) as u32 / if size == 16 { 8 } else { 16 } * 10;
            let codes = [120 + block(16), 90 + block(size), 180 + block(size)];
            let own = section_21(codes, 8, CCIR_601, NO_HEADROOM);
            let apart = (0..3).map(|c| u32::from(pixel[c]).abs_diff(own[c]));
            assert!(
                apart.max() <= Some(4),
                "{size}: {pixel:?} for {own:?} at {at}"
            );
        }
    }
}

/// What a YCbCr image cannot be, by name.
#[test]
fn a_ycbcr_image_that_cannot_be_read_is_refused_by_name() {
    let refused = |bits: u16, fields: Vec<Tag>| {
        let file = three(bits, (4, 4), 6, fields).segments(vec![vec![0; 256]], false);
        tiff_decode(&file.build(), &CAP).unwrap_err()
    };
    let subsampling = |horizontal, vertical| TiffError::UnsupportedSubsampling {
        horizontal,
        vertical,
    };
    let units = shorts(530, &[2, 2]);
    assert_eq!(refused(8, vec![shorts(530, &[3, 1])]), subsampling(3, 1));
    assert_eq!(refused(8, vec![shorts(530, &[2, 0])]), subsampling(2, 0));
    assert_eq!(refused(32, vec![]), TiffError::UnsupportedBitDepth(32));
    assert_eq!(
        refused(8, vec![shorts(TAG_SAMPLE_FORMAT, &[2; 3])]),
        TiffError::UnsupportedSampleFormat(2)
    );
    // Which sample of a data unit is differenced from which, nothing says.
    assert_eq!(
        refused(8, vec![units.clone(), short(TAG_PREDICTOR, 2)]),
        TiffError::UnsupportedPredictor(2)
    );
    // Nor where an extra sample goes in one; in planes it has its own.
    let extra = |planar: u16, segments: Vec<Vec<u8>>| {
        let file = TiffFile::new(true)
            .tag(long(TAG_IMAGE_WIDTH, 2))
            .tag(long(TAG_IMAGE_LENGTH, 2))
            .tag(shorts(TAG_BITS_PER_SAMPLE, &[8; 4]))
            .tag(short(TAG_PHOTOMETRIC, 6))
            .tag(short(TAG_SAMPLES_PER_PIXEL, 4))
            .tag(short(TAG_EXTRA_SAMPLES, 2))
            .tag(short(TAG_PLANAR_CONFIGURATION, planar))
            .tag(units.clone());
        tiff_decode(&file.segments(segments, false).build(), &CAP)
    };
    let one = extra(1, vec![vec![0; 16]]);
    assert_eq!(one.unwrap_err(), subsampling(2, 2));
    let planes = vec![vec![10, 20, 30, 40], vec![128], vec![128], vec![1, 2, 3, 4]];
    let img = extra(2, planes).expect("decodes");
    assert_eq!(img.colour, TiffColour::Rgba);
    let expect = [
        [10, 10, 10, 1],
        [20, 20, 20, 2],
        [30, 30, 30, 3],
        [40, 40, 40, 4],
    ];
    assert_eq!(img.data, expect.concat());
}

/// `Predictor` 2 differences the samples of a plane, whatever plane it is, and
/// those of a pixel where each has a chrominance of its own.
#[test]
fn a_ycbcr_image_is_unpredicted_where_its_samples_are_a_pixel_each() {
    let differenced = |rows: &[u8], columns: usize, samples: usize| -> Vec<u8> {
        let row = columns * samples;
        let each = rows.chunks_exact(row).flat_map(|row| {
            let left = |at: usize| at.checked_sub(samples).map_or(0, |at| row[at]);
            let own = row.iter().enumerate();
            own.map(|(at, v)| v.wrapping_sub(left(at)))
                .collect::<Vec<u8>>()
        });
        crate::zlib_compress(&each.collect::<Vec<u8>>())
    };
    let y: Vec<u8> = (0..16).map(|at| 40 + at * 9).collect();
    let (cb, cr) = ([100u8, 140, 120, 90], [130u8, 110, 150, 170]);
    let fields = |planar: u16, factor: u16| {
        vec![
            short(TAG_COMPRESSION, 8),
            short(TAG_PREDICTOR, 2),
            short(TAG_PLANAR_CONFIGURATION, planar),
            shorts(530, &[factor, factor]),
        ]
    };
    let expect: Vec<u32> = (0..16usize)
        .flat_map(|at| {
            let group = at / 4 / 2 * 2 + at % 4 / 2;
            let codes = [y[at], cb[group], cr[group]].map(u32::from);
            section_21(codes, 8, CCIR_601, NO_HEADROOM)
        })
        .collect();
    let planes = vec![
        differenced(&y, 4, 1),
        differenced(&cb, 2, 1),
        differenced(&cr, 2, 1),
    ];
    let file = three(8, (4, 4), 6, fields(2, 2)).segments(planes, false);
    let img = tiff_decode(&file.build(), &CAP).expect("decodes");
    assert_eq!(samples_of(&img), expect);

    let pixels: Vec<u8> = (0..16usize)
        .flat_map(|at| {
            let group = at / 4 / 2 * 2 + at % 4 / 2;
            [y[at], cb[group], cr[group]]
        })
        .collect();
    let strip = vec![differenced(&pixels, 4, 3)];
    let file = three(8, (4, 4), 6, fields(1, 1)).segments(strip, false);
    let img = tiff_decode(&file.build(), &CAP).expect("decodes");
    assert_eq!(samples_of(&img), expect);
}

/// 4 is a transparency mask for another image and 32803 a colour filter array,
/// both permanent refusals.
#[test]
fn the_photometrics_this_build_does_not_read_are_named() {
    for code in [4u16, 9, 32803] {
        let file = image(
            Simple {
                little: true,
                width: 1,
                height: 1,
                depth: 8,
                samples: 1,
                photometric: code,
                compression: 1,
            },
            vec![0],
        );
        assert_eq!(
            tiff_decode(&file, &CAP).unwrap_err(),
            TiffError::UnsupportedPhotometric(code),
            "photometric {code}"
        );
    }
}

// ---- bit depths --------------------------------------------------------

#[test]
fn the_small_depths_are_expanded_by_the_multiplication_the_division_reduces_to() {
    // 255/1, 255/3 and 255/15 are exactly 255, 85 and 17.
    let one = image(
        Simple {
            little: true,
            width: 8,
            height: 1,
            depth: 1,
            samples: 1,
            photometric: 1,
            compression: 1,
        },
        vec![0b1010_1010],
    );
    assert_eq!(
        tiff_decode(&one, &CAP).expect("decodes").data,
        vec![255, 0, 255, 0, 255, 0, 255, 0]
    );
    let two = image(
        Simple {
            little: true,
            width: 4,
            height: 1,
            depth: 2,
            samples: 1,
            photometric: 1,
            compression: 1,
        },
        vec![0b00_01_10_11],
    );
    assert_eq!(
        tiff_decode(&two, &CAP).expect("decodes").data,
        vec![0, 85, 170, 255]
    );
    let four = image(
        Simple {
            little: true,
            width: 2,
            height: 1,
            depth: 4,
            samples: 1,
            photometric: 1,
            compression: 1,
        },
        vec![0x0F],
    );
    assert_eq!(
        tiff_decode(&four, &CAP).expect("decodes").data,
        vec![0, 255]
    );
}

#[test]
fn sixteen_bit_samples_leave_big_endian_whatever_order_they_arrived_in() {
    let values: [u16; 3] = [0x0102, 0xFFFE, 0x8000];
    for little in [true, false] {
        let mut strip = Vec::new();
        for v in values {
            strip.extend_from_slice(&if little {
                v.to_le_bytes()
            } else {
                v.to_be_bytes()
            });
        }
        let file = image(
            Simple {
                little,
                width: 3,
                height: 1,
                depth: 16,
                samples: 1,
                photometric: 1,
                compression: 1,
            },
            strip,
        );
        let img = tiff_decode(&file, &CAP).expect("decodes");
        assert_eq!(img.bits_per_component, 16);
        assert_eq!(
            img.data,
            values
                .iter()
                .flat_map(|v| v.to_be_bytes())
                .collect::<Vec<u8>>(),
            "little_endian = {little}"
        );
    }
}

#[test]
fn two_depths_in_one_image_are_refused_rather_than_half_read() {
    let file = TiffFile::new(true)
        .tag(long(TAG_IMAGE_WIDTH, 1))
        .tag(long(TAG_IMAGE_LENGTH, 1))
        .tag(shorts(TAG_BITS_PER_SAMPLE, &[8, 4, 8]))
        .tag(short(TAG_COMPRESSION, 1))
        .tag(short(TAG_PHOTOMETRIC, 2))
        .tag(short(TAG_SAMPLES_PER_PIXEL, 3))
        .tag(long(TAG_ROWS_PER_STRIP, 1))
        .segments(vec![vec![0, 0, 0]], false)
        .build();
    assert_eq!(
        tiff_decode(&file, &CAP).unwrap_err(),
        TiffError::UnequalBitDepths
    );
}

/// A signed or floating-point sample where a number line means nothing — an
/// index, a fax coding — and a format §19 does not define, are refused.
#[test]
fn a_sample_format_that_cannot_mean_an_intensity_is_refused() {
    let with = |format: u16, photometric: u16, compression: u16| {
        TiffFile::new(true)
            .tag(long(TAG_IMAGE_WIDTH, 1))
            .tag(long(TAG_IMAGE_LENGTH, 1))
            .tag(short(TAG_BITS_PER_SAMPLE, 8))
            .tag(short(TAG_COMPRESSION, compression))
            .tag(short(TAG_PHOTOMETRIC, photometric))
            .tag(short(TAG_SAMPLES_PER_PIXEL, 1))
            .tag(long(TAG_ROWS_PER_STRIP, 1))
            .tag(short(TAG_SAMPLE_FORMAT, format))
            .tag(shorts(TAG_COLOR_MAP, &[0; 768]))
            .segments(vec![vec![0]], false)
            .build()
    };
    assert_eq!(
        tiff_decode(&with(2, 3, 1), &CAP).unwrap_err(),
        TiffError::UnsupportedSampleFormat(2)
    );
    assert_eq!(
        tiff_decode(&with(2, 1, 7), &CAP).unwrap_err(),
        TiffError::UnsupportedSampleFormat(2)
    );
    assert_eq!(
        tiff_decode(&with(5, 1, 1), &CAP).unwrap_err(),
        TiffError::UnsupportedSampleFormat(5)
    );
    // Float at eight bits is not an IEEE format.
    assert_eq!(
        tiff_decode(&with(3, 1, 1), &CAP).unwrap_err(),
        TiffError::UnsupportedBitDepth(8)
    );
}

/// §19's default range for an integer is the full range of its type, so a
/// signed sample is its unsigned twin moved by half the range: -128 is black,
/// 127 white, 0 is 128.
#[test]
fn a_signed_sample_is_offset_by_half_its_range() {
    let file = TiffFile::new(true)
        .tag(long(TAG_IMAGE_WIDTH, 4))
        .tag(long(TAG_IMAGE_LENGTH, 1))
        .tag(short(TAG_BITS_PER_SAMPLE, 8))
        .tag(short(TAG_COMPRESSION, 1))
        .tag(short(TAG_PHOTOMETRIC, 1))
        .tag(short(TAG_SAMPLES_PER_PIXEL, 1))
        .tag(long(TAG_ROWS_PER_STRIP, 1))
        .tag(short(TAG_SAMPLE_FORMAT, 2))
        .segments(vec![vec![0x80, 0xFF, 0x00, 0x7F]], false)
        .build();
    let img = tiff_decode(&file, &CAP).expect("decodes");
    assert_eq!(img.bits_per_component, 8);
    assert_eq!(img.data, [0, 127, 128, 255]);

    // And an explicit `SMinSampleValue`/`SMaxSampleValue` replaces the
    // default: [-10, 10] puts 0 at the middle and clamps what is outside.
    let file = TiffFile::new(true)
        .tag(long(TAG_IMAGE_WIDTH, 4))
        .tag(long(TAG_IMAGE_LENGTH, 1))
        .tag(short(TAG_BITS_PER_SAMPLE, 8))
        .tag(short(TAG_COMPRESSION, 1))
        .tag(short(TAG_PHOTOMETRIC, 1))
        .tag(short(TAG_SAMPLES_PER_PIXEL, 1))
        .tag(long(TAG_ROWS_PER_STRIP, 1))
        .tag(short(TAG_SAMPLE_FORMAT, 2))
        .tag(Tag {
            tag: TAG_S_MIN_SAMPLE_VALUE,
            kind: 6,
            values: Values::Bytes(vec![(-10i8) as u8]),
        })
        .tag(Tag {
            tag: TAG_S_MAX_SAMPLE_VALUE,
            kind: 6,
            values: Values::Bytes(vec![10]),
        })
        .segments(vec![vec![(-10i8) as u8, 0, 10, 100]], false)
        .build();
    let img = tiff_decode(&file, &CAP).expect("decodes");
    // 0 is halfway: 127.5, rounded half up.
    assert_eq!(img.data, [0, 128, 255, 255]);
}

/// A 32-bit float is read as the intensity itself on [0, 1] and clamped, and
/// comes out at sixteen bits: 0.5 is 32 768 (32 767.5 rounded half up).
#[test]
fn a_float_sample_is_its_own_intensity_clamped_to_zero_and_one() {
    let values = [0.0f32, 0.5, 1.0, -3.0, 7.0, f32::NAN];
    let strip: Vec<u8> = values
        .iter()
        .flat_map(|v| v.to_bits().to_be_bytes())
        .collect();
    let file = TiffFile::new(false)
        .tag(long(TAG_IMAGE_WIDTH, 6))
        .tag(long(TAG_IMAGE_LENGTH, 1))
        .tag(short(TAG_BITS_PER_SAMPLE, 32))
        .tag(short(TAG_COMPRESSION, 1))
        .tag(short(TAG_PHOTOMETRIC, 1))
        .tag(short(TAG_SAMPLES_PER_PIXEL, 1))
        .tag(long(TAG_ROWS_PER_STRIP, 1))
        .tag(short(TAG_SAMPLE_FORMAT, 3))
        .segments(vec![strip], false)
        .build();
    let img = tiff_decode(&file, &CAP).expect("decodes");
    assert_eq!(img.bits_per_component, 16);
    let got: Vec<u16> = img
        .data
        .chunks_exact(2)
        .map(|p| u16::from_be_bytes([p[0], p[1]]))
        .collect();
    assert_eq!(got, [0, 32768, 65535, 0, 65535, 0]);
}

#[test]
fn a_half_float_is_decoded_exactly() {
    // 0x3800 is 0.5, 0x3C00 is 1.0, 0x0001 the smallest subnormal.
    assert_eq!(half_to_f64(0x3800), 0.5);
    assert_eq!(half_to_f64(0x3C00), 1.0);
    assert_eq!(half_to_f64(0xC000), -2.0);
    assert_eq!(half_to_f64(0x0001), 1.0 / 16_777_216.0);
    assert_eq!(half_to_f64(0x7C00), f64::INFINITY);
    assert!(half_to_f64(0x7E00).is_nan());
}

/// Technical Note 3's predictor, undone on a row built the way its encoder
/// builds one: byte planes most significant first, then differenced.
#[test]
fn the_floating_point_predictor_is_undone_into_big_endian_samples() {
    let values = [0.25f32, 0.5, 0.75];
    let bytes: Vec<u8> = values
        .iter()
        .flat_map(|v| v.to_bits().to_be_bytes())
        .collect();
    // Shuffle: plane k holds byte k of every sample.
    let mut planes = Vec::new();
    for k in 0..4 {
        for s in 0..3 {
            planes.push(bytes[s * 4 + k]);
        }
    }
    // Difference with a stride of one sample (one sample per pixel).
    let mut coded = planes.clone();
    for i in (1..coded.len()).rev() {
        coded[i] = coded[i].wrapping_sub(coded[i - 1]);
    }
    for little in [true, false] {
        let file = TiffFile::new(little)
            .tag(long(TAG_IMAGE_WIDTH, 3))
            .tag(long(TAG_IMAGE_LENGTH, 1))
            .tag(short(TAG_BITS_PER_SAMPLE, 32))
            .tag(short(TAG_COMPRESSION, 1))
            .tag(short(TAG_PHOTOMETRIC, 1))
            .tag(short(TAG_SAMPLES_PER_PIXEL, 1))
            .tag(long(TAG_ROWS_PER_STRIP, 1))
            .tag(short(TAG_SAMPLE_FORMAT, 3))
            .tag(short(TAG_PREDICTOR, 3))
            .segments(vec![coded.clone()], false)
            .build();
        let img = tiff_decode(&file, &CAP).expect("decodes");
        let got: Vec<u16> = img
            .data
            .chunks_exact(2)
            .map(|p| u16::from_be_bytes([p[0], p[1]]))
            .collect();
        // 0.25 x 65 535 + 0.5 = 16 384.25, and so on.
        assert_eq!(got, [16384, 32768, 49151], "little {little}");
    }
}

/// `PhotometricInterpretation` 5 is four ink amounts handed back as they are,
/// and an `InkSet` that is neither of §16's is refused by name.
#[test]
fn a_separated_image_is_cmyk_unless_it_says_otherwise() {
    let cmyk = |ink_set: Option<u16>| {
        let mut file = TiffFile::new(true)
            .tag(long(TAG_IMAGE_WIDTH, 2))
            .tag(long(TAG_IMAGE_LENGTH, 1))
            .tag(shorts(TAG_BITS_PER_SAMPLE, &[8, 8, 8, 8]))
            .tag(short(TAG_COMPRESSION, 1))
            .tag(short(TAG_PHOTOMETRIC, 5))
            .tag(short(TAG_SAMPLES_PER_PIXEL, 4))
            .tag(long(TAG_ROWS_PER_STRIP, 1));
        if let Some(set) = ink_set {
            file = file.tag(short(TAG_INK_SET, set));
        }
        file.segments(vec![vec![1, 2, 3, 4, 250, 0, 9, 255]], false)
            .build()
    };
    for set in [None, Some(1)] {
        let img = tiff_decode(&cmyk(set), &CAP).expect("decodes");
        assert_eq!(img.colour, TiffColour::Cmyk);
        assert_eq!(img.data, [1, 2, 3, 4, 250, 0, 9, 255]);
    }
    for set in [0, 3] {
        assert_eq!(
            tiff_decode(&cmyk(Some(set)), &CAP).unwrap_err(),
            TiffError::UnsupportedInkSet(set)
        );
    }
}

/// A separated image of `samples` a pixel, `bits` bits each, in one row.
fn separated(bits: u16, samples: u16, strip: Vec<u8>, fields: Vec<Tag>) -> Vec<u8> {
    let width = strip.len() * 8 / usize::from(bits * samples);
    let file = TiffFile::new(false)
        .tag(long(TAG_IMAGE_WIDTH, width as u32))
        .tag(long(TAG_IMAGE_LENGTH, 1))
        .tag(shorts(
            TAG_BITS_PER_SAMPLE,
            &vec![bits; usize::from(samples)],
        ))
        .tag(short(TAG_COMPRESSION, 1))
        .tag(short(TAG_PHOTOMETRIC, 5))
        .tag(short(TAG_SAMPLES_PER_PIXEL, samples));
    let file = fields.into_iter().fold(file, TiffFile::tag);
    file.segments(vec![strip], false).build()
}

/// **`InkSet` 2 is as many inks as there are** (§16): "the names ... written as
/// a list of concatenated, NUL-terminated ASCII strings", in the samples' order,
/// `NumberOfInks` of them "unless there are extra samples"; and each sample as
/// the file has it.
#[test]
fn an_image_of_other_inks_is_handed_back_with_their_names() {
    let names = |list: &[u8]| Tag {
        tag: 333,
        kind: 2,
        values: Values::Bytes(list.to_vec()),
    };
    let set = short(TAG_INK_SET, 2);
    let strip: Vec<u8> = (0..30).map(|at| at * 8).collect();
    let list = b"Cyan\0Magenta\0Yellow\0Black\0Orange\0";
    let own = ["Cyan", "Magenta", "Yellow", "Black", "Orange"];
    for (what, fields, inks, alpha) in [
        (
            "five of six",
            vec![set.clone(), names(list), short(334, 5), short(338, 2)],
            own.to_vec(),
            true,
        ),
        (
            "no number",
            vec![set.clone(), names(list), short(338, 2)],
            own.to_vec(),
            true,
        ),
        (
            "a name too few",
            vec![set.clone(), names(b"Red\0Green"), short(334, 6)],
            vec!["Red", "Green", "", "", "", ""],
            false,
        ),
        ("no names", vec![set.clone()], vec![""; 6], false),
        (
            "no names, and an extra sample",
            vec![set.clone(), short(338, 0)],
            vec![""; 5],
            true,
        ),
        (
            "more than there are",
            vec![set.clone(), short(334, 900)],
            vec![""; 6],
            false,
        ),
    ] {
        let file = separated(8, 6, strip.clone(), fields);
        let scan = tiff_scan(&file).expect("scans");
        let read = scan.inks.as_deref().expect("inks of its own");
        assert_eq!(read, inks, "{what}");
        assert_eq!(scan.colour_channels(), inks.len(), "{what}");
        let img = scan.decode(&CAP).expect("decodes");
        let count = inks.len() as u16;
        let colour = match alpha {
            true => TiffColour::InksAlpha(count),
            false => TiffColour::Inks(count),
        };
        assert_eq!(img.colour, colour, "{what}");
        assert_eq!(img.colour.components(), 6, "{what}");
        assert_eq!(img.colour.has_alpha(), alpha, "{what}");
        assert_eq!(img.data, strip, "{what}");
    }
    // Three inks in a JPEG are not a luminance and two chrominances.
    let codes = [90u8, 200, 30];
    let strip = whole_jpeg(&[], &flat_frame((8, 8), 3, |_, _, c| codes[c]));
    let file = three(8, (8, 8), 5, vec![short(TAG_COMPRESSION, 7), set]);
    let file = file.segments(vec![strip], false).build();
    let img = tiff_decode(&file, &CAP).expect("decodes");
    assert_eq!(img.colour, TiffColour::Inks(3));
    let near = |(got, own): (&u8, &u8)| got.abs_diff(*own) <= 1;
    assert!(img.data.iter().zip(codes.iter().cycle()).all(near));
}

/// **`DotRange` is the codes "that correspond to a 0% dot and 100% dot"** (§16),
/// one pair for every ink or a pair for each: a dot of none is zero and a whole
/// one the largest sample there is, and past either the nearer of them.
#[test]
fn an_ink_on_a_scale_of_its_own_is_put_on_the_whole_one() {
    let range = |codes: &[u16]| shorts(336, codes);
    let bytes = |codes: &[u8]| undefined(336, codes);
    let strip = vec![0u8, 20, 120, 220, 255, 16, 235, 100];
    let level = |code: u8, none: f64, full: f64| {
        let dot = (f64::from(code) - none) / (full - none);
        (dot.clamp(0.0, 1.0) * 255.0).round() as u32
    };
    let of = |ranges: [(f64, f64); 4]| -> Vec<u32> {
        let each = strip.iter().zip(ranges.iter().cycle());
        each.map(|(&code, &(none, full))| level(code, none, full))
            .collect()
    };
    let whole = (0.0, 255.0);
    let mut of_a_byte = bytes(&[20, 220]);
    of_a_byte.kind = 1;
    for (what, fields, ranges) in [
        ("no field", vec![], [whole; 4]),
        ("all of the codes", vec![range(&[0, 255])], [whole; 4]),
        ("one pair", vec![range(&[20, 220])], [(20.0, 220.0); 4]),
        ("one pair of bytes", vec![of_a_byte], [(20.0, 220.0); 4]),
        (
            "a pair for each",
            vec![range(&[0, 255, 20, 220, 10, 210, 16, 235])],
            [whole, (20.0, 220.0), (10.0, 210.0), (16.0, 235.0)],
        ),
        // "It is strongly recommended" not to, and a file that does says so.
        ("turned about", vec![range(&[255, 0])], [(255.0, 0.0); 4]),
        ("of no codes", vec![range(&[90, 90])], [whole; 4]),
        ("past the depth's", vec![range(&[0, 256])], [whole; 4]),
    ] {
        let file = separated(8, 4, strip.clone(), fields);
        let scan = tiff_scan(&file).expect("scans");
        assert_eq!(scan.has_whole_range(), ranges == [whole; 4], "{what}");
        let img = scan.decode(&CAP).expect("decodes");
        assert_eq!(img.colour, TiffColour::Cmyk, "{what}");
        assert_eq!(samples_of(&img), of(ranges), "{what}");
    }

    // An opacity beside the inks is no ink: it has all the codes of its depth,
    // whatever §19's two fields say there is in the image.
    let fields = vec![
        short(TAG_EXTRA_SAMPLES, 2),
        range(&[20, 220]),
        short(TAG_S_MIN_SAMPLE_VALUE, 50),
        short(TAG_S_MAX_SAMPLE_VALUE, 200),
    ];
    let file = separated(8, 5, vec![20, 220, 120, 0, 100], fields);
    let img = tiff_decode(&file, &CAP).expect("decodes");
    assert_eq!(
        (img.colour, &img.data[..]),
        (TiffColour::CmykAlpha, &[0, 255, 128, 0, 100][..])
    );

    // Sixteen bits: codes of their own, and codes of a byte, which no writer
    // means by themselves: the whole dot would be 220 of 65 535.
    let strip: Vec<u8> = [0u16, 5140, 30_840, 56_540]
        .iter()
        .flat_map(|v| v.to_be_bytes())
        .collect();
    for codes in [[5140, 56_540], [20, 220]] {
        let file = separated(16, 4, strip.clone(), vec![range(&codes)]);
        let img = tiff_decode(&file, &CAP).expect("decodes");
        assert_eq!(samples_of(&img), [0, 0, 32_768, 65_535], "{codes:?}");
    }

    // The codes are of the directory's depth, whatever depth a coder has its samples
    // out at: four bits here, of a decoder that hands out eight.
    let codes = [0u8, 5, 10, 13, 15, 7];
    let fields = vec![
        short(TAG_INK_SET, 2),
        short(TAG_COMPRESSION, 34712),
        range(&[5, 13]),
    ];
    let strip = jpeg_2000((2, 1), 4, &codes);
    let file = three(4, (2, 1), 5, fields).segments(vec![strip], false);
    let img = tiff_decode(&file.build(), &CAP).expect("decodes");
    assert_eq!(img.colour, TiffColour::Inks(3));
    let expect = codes.map(|code| level(code, 5.0, 13.0));
    assert_eq!(samples_of(&img), expect);
}

// ---- the codes of black and of white (§20) -----------------------------

/// A JPEG 2000 codestream of three samples a pixel, a byte each and `precision` bits
/// of it, which are its own again when it is decoded.
fn jpeg_2000(size: (u32, u32), precision: u8, samples: &[u8]) -> Vec<u8> {
    let source = crate::JpxSource {
        width: size.0,
        height: size.1,
        components: 3,
        precision,
        signed: false,
        colour: crate::JpxColour::Srgb,
        stride: size.0 as usize * 3,
        data: samples,
    };
    crate::jpx_encode(&source, &crate::JpxOptions::default()).expect("it encodes")
}

/// `code` by §20: "FullRangeValue = (code - ReferenceBlack) * CodingRange /
/// (ReferenceWhite - ReferenceBlack)", the coding range being `most`, and no less than
/// black nor more than white.
fn section_20(code: u32, [black, white]: [u32; 2], most: u32) -> u32 {
    let [code, black, white, most] = [code, black, white, most].map(f64::from);
    let full = (code - black) * most / (white - black);
    full.clamp(0.0, most).round() as u32
}

/// §20's codes for "CCIR Recommendation 601.1 headroom/footroom" in RGB.
const VIDEO: [u32; 2] = [16, 235];

/// The field with one black and one white for all three colours.
fn between([black, white]: [u32; 2]) -> Tag {
    reference([black, white, black, white, black, white])
}

/// **An RGB image that keeps codes under its black and over its white is handed back
/// from the one to the other** (§20), whatever its samples are coded in and however it
/// is cut up; and without the field its samples are the codes they are.
#[test]
fn an_rgb_image_is_put_between_its_own_black_and_white() {
    let level = |code: u8| section_20(code.into(), VIDEO, 255) as u8;
    assert_eq!(
        [0, 16, 17, 125, 234, 235, 255].map(level),
        [0, 0, 1, 127, 254, 255, 255]
    );
    // Every code there is, three times over.
    let codes: Vec<u8> = (0..16 * 16 * 3u32).map(|at| (at * 7) as u8).collect();
    let differenced = codes.chunks_exact(48).flat_map(|row| {
        let left = |at: usize| at.checked_sub(3).map_or(0, |at| row[at]);
        let own = row.iter().enumerate();
        own.map(move |(at, code)| code.wrapping_sub(left(at)))
            .collect::<Vec<u8>>()
    });
    let differenced: Vec<u8> = differenced.collect();
    let plane = |c: usize| codes.iter().skip(c).step_by(3).copied().collect();
    let coding = |number| vec![short(TAG_COMPRESSION, number), long(TAG_ROWS_PER_STRIP, 16)];
    let adobe = marker(0xEE, b"Adobe\x00\x64\x00\x00\x00\x00\x00");
    let block = |bx: usize, by: usize, c: usize| [4u8, 16, 100, 235, 250][(bx + 2 * by + c) % 5];
    let frame = flat_frame((16, 16), 3, block);
    let jpeg = whole_jpeg(&adobe, &frame);
    // What it is, the fields that say so, the segments, and whether they are tiles.
    type Way = (&'static str, Vec<Tag>, Vec<Vec<u8>>, bool);
    let ways: [Way; 11] = [
        ("as they are", coding(1), vec![codes.clone()], false),
        (
            "PackBits",
            coding(32773),
            vec![encode_packbits(&codes)],
            false,
        ),
        (
            "LZW",
            coding(5),
            vec![encode_lzw(&codes, true, true)],
            false,
        ),
        (
            "LZW with its bits the other way about",
            coding(5),
            vec![encode_lzw(&codes, false, false)],
            false,
        ),
        (
            "Deflate",
            coding(8),
            vec![crate::zlib_compress(&codes)],
            false,
        ),
        (
            "Deflate over differences",
            [coding(8), vec![short(TAG_PREDICTOR, 2)]].concat(),
            vec![crate::zlib_compress(&differenced)],
            false,
        ),
        (
            "JPEG 2000",
            coding(34712),
            vec![jpeg_2000((16, 16), 8, &codes)],
            false,
        ),
        ("JPEG", coding(7), vec![jpeg], false),
        (
            "strips",
            vec![long(TAG_ROWS_PER_STRIP, 5)],
            codes.chunks(5 * 48).map(<[u8]>::to_vec).collect(),
            false,
        ),
        (
            "planes",
            [coding(1), vec![short(TAG_PLANAR_CONFIGURATION, 2)]].concat(),
            vec![plane(0), plane(1), plane(2)],
            false,
        ),
        (
            "a tile",
            vec![long(TAG_TILE_WIDTH, 16), long(TAG_TILE_LENGTH, 16)],
            vec![codes.clone()],
            true,
        ),
    ];
    for (what, fields, segments, tiled) in ways {
        let read = |field: Option<Tag>| {
            let fields = fields.iter().cloned().chain(field).collect();
            let file = three(8, (16, 16), 2, fields).segments(segments.clone(), tiled);
            tiff_decode(&file.build(), &CAP).expect("decodes")
        };
        let plain = read(None);
        match what {
            // The inverse transform's own rounding, and no more.
            "JPEG" => assert!(plain.data.iter().enumerate().all(|(at, code)| {
                let own = block(at / 3 % 16 / 8, at / 48 / 8, at % 3);
                code.abs_diff(own) <= 1
            })),
            _ => assert_eq!(plain.data, codes, "{what}"),
        }
        let image = read(Some(between(VIDEO)));
        let expect: Vec<u8> = plain.data.iter().map(|&code| level(code)).collect();
        assert_eq!(image.data, expect, "{what}");
        assert!(image.complete, "{what}");
        assert_eq!(
            (image.colour, image.bits_per_component, image.warnings),
            (plain.colour, 8, plain.warnings),
            "{what}"
        );
    }

    // The whole stream that `Compression` 6 has.
    let stream = whole_jpeg(&adobe, &frame);
    let shape = Simple {
        little: true,
        width: 16,
        height: 16,
        depth: 8,
        samples: 3,
        photometric: 2,
        compression: 6,
    };
    let read = |field: Option<Tag>| {
        let own = |at| [long(513, at)].into_iter().chain(field.clone()).collect();
        tiff_decode(&old_style(shape, &stream, own), &CAP).expect("decodes")
    };
    let expect = read(None).data.into_iter().map(level);
    assert_eq!(read(Some(between(VIDEO))).data, expect.collect::<Vec<u8>>());

    // A pair for each colour, which is a number and a part of one.
    let mut field = reference([0, 255, 16, 235, 10, 210]);
    let Values::Rationals(codes) = &mut field.values else {
        panic!("six rationals");
    };
    codes[4] = (21, 2);
    let file = three(8, (1, 2), 2, vec![field]).segments(vec![vec![90; 6]], false);
    let image = tiff_decode(&file.build(), &CAP).expect("decodes");
    // (90 - 10.5) * 255 / (210 - 10.5), which is 101.6.
    let pixel = [90, section_20(90, VIDEO, 255) as u8, 102];
    assert_eq!(image.data, [pixel; 2].concat());
}

/// **The codes are of the depth's** ("CodingRange = 2 ** BitsPerSample - 1", §20),
/// whatever order its bytes are in and at whatever depth a coder has the samples; and
/// where all six fit a byte that the samples do not, they are of eight bits, which a
/// writer that has one field for every depth gives them in.
#[test]
fn the_codes_of_black_and_of_white_are_of_the_depth() {
    let read = |little: bool, bits: u16, size: (u32, u32), fields: Vec<Tag>, strip: Vec<u8>| {
        let file = TiffFile::new(little)
            .tag(long(TAG_IMAGE_WIDTH, size.0))
            .tag(long(TAG_IMAGE_LENGTH, size.1))
            .tag(shorts(TAG_BITS_PER_SAMPLE, &[bits; 3]))
            .tag(short(TAG_PHOTOMETRIC, 2))
            .tag(short(TAG_SAMPLES_PER_PIXEL, 3));
        let file = fields.into_iter().fold(file, TiffFile::tag);
        let file = file.segments(vec![strip], false).build();
        let image = tiff_decode(&file, &CAP).expect("decodes");
        assert!(image.complete, "{bits} bits");
        (image.bits_per_component, samples_of(&image))
    };
    let expect = |codes: &[u32], pair: [u32; 2], most: u32| -> Vec<u32> {
        let each = codes.iter().map(|&code| section_20(code, pair, most));
        each.collect()
    };

    let four = [0u32, 1, 2, 7, 14, 15];
    let packed = in_bits(4, &four.map(u64::from));
    let coded = jpeg_2000((2, 1), 4, &four.map(|code| code as u8));
    for (compression, strip) in [(1, packed), (34712, coded)] {
        let fields = vec![short(TAG_COMPRESSION, compression), between([1, 14])];
        let read = read(false, 4, (2, 1), fields, strip);
        assert_eq!(read, (8, expect(&four, [1, 14], 255)), "{compression}");
    }

    let wide = [0u32, 4112, 4113, 32_768, 60_395, 65_535];
    for (pair, little) in [
        ([4112, 60_395], false),
        ([4112, 60_395], true),
        (VIDEO, false),
        (VIDEO, true),
    ] {
        let bytes = |&code: &u32| match little {
            true => (code as u16).to_le_bytes(),
            false => (code as u16).to_be_bytes(),
        };
        let strip = wide.iter().flat_map(bytes).collect();
        let read = read(little, 16, (2, 1), vec![between(pair)], strip);
        let expect = expect(&wide, [4112, 60_395], 65_535);
        assert_eq!(read, (16, expect), "{pair:?}, {little}");
    }

    let widest = [0u32, 0x1000_0000, 0x2000_0000, 0x8000_0000, 0xEB00_0000, !0];
    let strip = widest.iter().flat_map(|code| code.to_be_bytes()).collect();
    let pair = [0x1000_0000, 0xEB00_0000];
    let read_widest = read(false, 32, (2, 1), vec![between(pair)], strip);
    assert_eq!(read_widest, (16, expect(&widest, pair, 65_535)));

    // A frame of twelve bits, under its own depth and under one of sixteen.
    let frame: &[u8] = include_bytes!("../../../../fuzz/corpus/jpeg/lossless-scans-apart.jpg");
    let direct = crate::jpeg_decode_wide(frame, 1 << 20, crate::JpegTransform::None);
    let direct = direct.expect("the strip is a JPEG");
    assert_eq!(direct.precision, 12);
    let own: Vec<u32> = direct.samples.iter().map(|&code| code.into()).collect();
    let deeper: Vec<u32> = own.iter().map(|c| (c * 65_535 + 2_047) / 4_095).collect();
    for (bits, codes, pair) in [(12, own, [256, 3760]), (16, deeper, [4112, 60_395])] {
        let fields = vec![short(TAG_COMPRESSION, 7), between(pair)];
        let read = read(false, bits, (9, 6), fields, frame.to_vec());
        assert_eq!(read, (16, expect(&codes, pair, 65_535)), "{bits} bits");
    }
}

/// **A field that has nothing to undo changes nothing**, down to what the scan says of
/// the file: one of every code there is, "the default special case of no headroom or
/// footroom", and one that is not of an RGB image's codes, a YCbCr image's among them.
/// Nor is it "used with other PhotometricInterpretation values", or of samples that
/// are no codes.
#[test]
fn a_field_of_every_code_there_is_changes_nothing() {
    let strip: Vec<u8> = (0..4 * 4 * 8).map(|at| (at * 37) as u8).collect();
    let same = |what: &str, field: Tag, file: &dyn Fn(Vec<Tag>) -> Vec<u8>| {
        let (with, without) = (file(vec![field]), file(vec![]));
        let scan = tiff_scan(&with).expect("scans");
        let plain = tiff_scan(&without).expect("scans");
        assert!(scan.has_whole_range(), "{what}");
        assert_eq!(scan, plain, "{what}");
        assert_eq!(scan.decode(&CAP), plain.decode(&CAP), "{what}");
    };
    let rgb = |bits: u16| {
        let strip = strip[..4 * 4 * 3 * usize::from(bits) / 8].to_vec();
        move |more| {
            let file = three(bits, (4, 4), 2, more);
            file.segments(vec![strip.clone()], false).build()
        }
    };
    for (what, bits, codes) in [
        ("every code", 8, [0, 255, 0, 255, 0, 255]),
        ("of sixteen bits", 16, [0, 65_535, 0, 65_535, 0, 65_535]),
        ("of eight, at sixteen", 16, [0, 255, 0, 255, 0, 255]),
        ("black over white", 8, [235, 16, 235, 16, 235, 16]),
        ("one pair of no codes", 8, [16, 235, 16, 235, 90, 90]),
        ("past the depth's", 8, [0, 256, 0, 256, 0, 256]),
        ("YCbCr's", 8, [0, 255, 128, 255, 128, 255]),
        ("YCbCr's in video", 8, [15, 235, 128, 240, 128, 240]),
        (
            "YCbCr's of eight, at sixteen",
            16,
            [0, 255, 128, 255, 128, 255],
        ),
    ] {
        same(what, reference(codes), &rgb(bits));
    }
    let mut five = between(VIDEO);
    five.values = Values::Rationals(vec![(16, 1), (235, 1), (16, 1), (235, 1), (16, 1)]);
    same("five numbers", five, &rgb(8));

    // Grey, a palette and ink; and red, green and blue that are not codes.
    let map: Vec<u16> = (0..768u32).map(|at| (at * 85) as u16).collect();
    let map = shorts(TAG_COLOR_MAP, &map);
    let signed = shorts(TAG_SAMPLE_FORMAT, &[2; 3]);
    for (what, photometric, samples, own) in [
        ("grey", 1, 1, None),
        ("a palette", 3, 1, Some(map)),
        ("ink", 5, 4, None),
        ("signed samples", 2, 3, Some(signed)),
    ] {
        same(what, between(VIDEO), &|more| {
            let count = usize::from(samples);
            let file = TiffFile::new(false)
                .tag(long(TAG_IMAGE_WIDTH, 4))
                .tag(long(TAG_IMAGE_LENGTH, 4))
                .tag(shorts(TAG_BITS_PER_SAMPLE, &vec![8; count]))
                .tag(short(TAG_PHOTOMETRIC, photometric))
                .tag(short(TAG_SAMPLES_PER_PIXEL, samples));
            let fields = own.clone().into_iter().chain(more);
            let file = fields.fold(file, TiffFile::tag);
            file.segments(vec![strip[..16 * count].to_vec()], false)
                .build()
        });
    }
}

/// **The codes are the colours' and no opacity's**, and an opacity that was multiplied
/// into the colours is divided out of what they are, not out of their codes.
#[test]
fn an_opacity_beside_codes_of_black_and_white_has_all_of_its_own() {
    let read = |associated: u16, pixel: [u8; 4]| {
        let file = TiffFile::new(false)
            .tag(long(TAG_IMAGE_WIDTH, 1))
            .tag(long(TAG_IMAGE_LENGTH, 1))
            .tag(shorts(TAG_BITS_PER_SAMPLE, &[8; 4]))
            .tag(short(TAG_PHOTOMETRIC, 2))
            .tag(short(TAG_SAMPLES_PER_PIXEL, 4))
            .tag(short(TAG_EXTRA_SAMPLES, associated))
            .tag(between(VIDEO));
        let file = file.segments(vec![pixel.to_vec()], false).build();
        let image = tiff_decode(&file, &CAP).expect("decodes");
        assert_eq!(image.colour, TiffColour::Rgba);
        image.data
    };
    assert_eq!(read(2, [16, 235, 125, 235]), [0, 255, 127, 235]);
    // Half of 200, of 100 and of none, which are 100 and 50 of 255 in the codes; and
    // back, by the division an associated opacity has anywhere.
    let half = |level: u32| ((level * 255 + 64) / 128) as u8;
    assert_eq!(read(1, [102, 59, 16, 128]), [half(100), half(50), 0, 128]);
}

// ---- directories after the first ---------------------------------------

/// `tiff_scan_directory` reaches every directory of the chain, carries each
/// one's `NewSubfileType`, and refuses an index past the end.
#[test]
fn every_directory_of_the_chain_can_be_scanned() {
    // Two one-pixel grey directories, the second a reduced-resolution copy.
    let first = image(
        Simple {
            little: true,
            width: 1,
            height: 1,
            depth: 8,
            samples: 1,
            photometric: 1,
            compression: 1,
        },
        vec![7],
    );
    let file = chain_second_directory(first, 9, 1);
    let a = tiff_scan_directory(&file, 0).expect("the first");
    let b = tiff_scan_directory(&file, 1).expect("the second");
    assert_eq!((a.pages, b.pages), (2, 2));
    assert_eq!((a.subfile, b.subfile), (0, 1));
    assert_eq!(a.decode(&CAP).expect("decodes").data, [7]);
    assert_eq!(b.decode(&CAP).expect("decodes").data, [9]);
    assert!(!a.warnings.contains(&Warning::TiffExtraPagesIgnored));
    assert_eq!(
        tiff_scan_directory(&file, 2).unwrap_err(),
        TiffError::UnreadableDirectory
    );
    // The first-directory door still says there were more.
    assert!(tiff_scan(&file)
        .expect("scans")
        .warnings
        .contains(&Warning::TiffExtraPagesIgnored));
}

/// Appends a second one-pixel grey directory, whose one sample is `value` and
/// whose `NewSubfileType` is `subfile`, and links the first directory to it.
fn chain_second_directory(mut file: Vec<u8>, value: u8, subfile: u32) -> Vec<u8> {
    // The classic little-endian layout `TiffFile` writes: the first IFD at 8,
    // its count, its entries, then the next-IFD offset.
    let count = u16::from_le_bytes([file[8], file[9]]) as usize;
    let next_at = 8 + 2 + 12 * count;
    let ifd = file.len() as u32 + (file.len() as u32 % 2);
    if file.len() % 2 == 1 {
        file.push(0);
    }
    file[next_at..next_at + 4].copy_from_slice(&ifd.to_le_bytes());
    let entries: [(u16, u16, u32); 9] = [
        (254, 4, subfile),
        (256, 4, 1),
        (257, 4, 1),
        (258, 3, 8),
        (259, 3, 1),
        (262, 3, 1),
        (273, 4, ifd + 2 + 12 * 9 + 4),
        (277, 3, 1),
        (279, 4, 1),
    ];
    file.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    for (tag, kind, value) in entries {
        file.extend_from_slice(&tag.to_le_bytes());
        file.extend_from_slice(&kind.to_le_bytes());
        file.extend_from_slice(&1u32.to_le_bytes());
        let mut four = if kind == 3 {
            (value as u16).to_le_bytes().to_vec()
        } else {
            value.to_le_bytes().to_vec()
        };
        four.resize(4, 0);
        file.extend_from_slice(&four);
    }
    file.extend_from_slice(&0u32.to_le_bytes());
    file.push(value);
    file
}

// ---- compressions ------------------------------------------------------

/// Every compression this build decodes, over one image, against one expected
/// raster. Six codings, one picture — which is the only way "compression 5 and
/// compression 8 produce the same image" is a claim rather than two.
#[test]
fn every_compression_produces_the_same_picture() {
    let pixels = distinct_rgb(8, 4);
    let strips: [(u16, Vec<u8>); 6] = [
        (1, pixels.clone()),
        (5, encode_lzw(&pixels, true, true)),
        (8, crate::zlib_compress(&pixels)),
        (32946, crate::zlib_compress(&pixels)),
        (32773, encode_packbits(&pixels)),
        // The pre-1993 form, which is the same code stream in the other bit
        // order under the other width rule.
        (5, encode_lzw(&pixels, false, false)),
    ];
    for (compression, strip) in strips {
        let file = image(
            Simple {
                little: true,
                width: 8,
                height: 4,
                depth: 8,
                samples: 3,
                photometric: 2,
                compression,
            },
            strip,
        );
        let img = tiff_decode(&file, &CAP).expect("decodes");
        assert_eq!(img.data, pixels, "compression {compression}");
        assert!(img.complete, "compression {compression}");
    }
}

#[test]
fn an_old_style_lzw_strip_is_detected_and_reported() {
    let pixels = distinct_rgb(8, 4);
    let old = image(
        Simple {
            little: true,
            width: 8,
            height: 4,
            depth: 8,
            samples: 3,
            photometric: 2,
            compression: 5,
        },
        encode_lzw(&pixels, false, false),
    );
    let new = image(
        Simple {
            little: true,
            width: 8,
            height: 4,
            depth: 8,
            samples: 3,
            photometric: 2,
            compression: 5,
        },
        encode_lzw(&pixels, true, true),
    );
    let old = tiff_decode(&old, &CAP).expect("decodes");
    let new = tiff_decode(&new, &CAP).expect("decodes");
    assert_eq!(old.data, new.data);
    assert!(old.warnings.contains(&Warning::TiffOldStyleLzw));
    assert!(!new.warnings.contains(&Warning::TiffOldStyleLzw));
}

#[test]
fn the_compressions_this_build_does_not_decode_are_named() {
    // 6 is TIFF 6.0's own JPEG, here of a file that points at no whole one, and
    // 32771 is a CCITT variant nothing writes.
    for code in [6u16, 32771, 9, 10] {
        let file = image(
            Simple {
                little: true,
                width: 1,
                height: 1,
                depth: 8,
                samples: 1,
                photometric: 1,
                compression: code,
            },
            vec![0],
        );
        assert_eq!(
            tiff_decode(&file, &CAP).unwrap_err(),
            TiffError::UnsupportedCompression(code),
            "compression {code}"
        );
    }
}

/// The four CCITT codings, over one bilevel picture.
#[test]
fn every_ccitt_coding_produces_the_same_bilevel_picture() {
    let rows = fax_rows();
    let width = rows[0].len() as u32;
    let height = rows.len() as u32;
    // PhotometricInterpretation 0 pairs with the fax codings (§10): the
    // decompressed 1 is black, and photometric 0 says sample 0 is white — so
    // an inverted decoder produces a photographic negative and nothing else.
    let expected: Vec<u8> = rows
        .iter()
        .flat_map(|row| row.iter().map(|&black| if black { 0u8 } else { 255 }))
        .collect();

    let cases: [(u16, Fax, u32); 9] = [
        (2, Fax::ModifiedHuffman, 0),
        (3, Fax::G3OneDimensional, 0),
        (3, Fax::G3OneDimensionalFilled, 4),
        (3, Fax::G3OneDimensionalFilledAfter, 4),
        (3, Fax::G3OneDimensionalAligned, 4),
        (3, Fax::G3Mixed, 1),
        (3, Fax::G3MixedFilled, 5),
        (3, Fax::G3MixedAligned, 5),
        (4, Fax::G4, 0),
    ];
    for (compression, kind, t4options) in cases {
        let mut file = TiffFile::new(true)
            .tag(long(TAG_IMAGE_WIDTH, width))
            .tag(long(TAG_IMAGE_LENGTH, height))
            .tag(short(TAG_BITS_PER_SAMPLE, 1))
            .tag(short(TAG_COMPRESSION, compression))
            .tag(short(TAG_PHOTOMETRIC, 0))
            .tag(short(TAG_SAMPLES_PER_PIXEL, 1))
            .tag(long(TAG_ROWS_PER_STRIP, height));
        if compression == 3 {
            file = file.tag(long(TAG_T4_OPTIONS, t4options));
        }
        let whole = file
            .clone()
            .segments(vec![encode_ccitt(&rows, kind)], false)
            .build();
        let img = tiff_decode(&whole, &CAP).expect("decodes");
        let case = format!("compression {compression}, T4Options {t4options}");
        assert_eq!(img.data, expected, "{case}");
        assert!(img.complete, "{case}");

        // Without its last two rows the picture is as high, those two white,
        // and says that it is not whole.
        let short = file
            .segments(vec![encode_ccitt(&rows[..4], kind)], false)
            .build();
        let img = tiff_decode(&short, &CAP).expect("decodes");
        let held = 4 * width as usize;
        assert_eq!(img.data[..held], expected[..held], "{case}");
        assert!(img.data[held..].iter().all(|v| *v == 255), "{case}");
        assert_eq!(img.data.len(), expected.len(), "{case}");
        assert!(!img.complete, "{case}");
        assert!(img.warnings.contains(&Warning::TruncatedInput), "{case}");
    }
}

/// The directory of a file [`tiff_fax`] wrote, walked by p.13 to p.15 rather
/// than through [`tiff_scan`]: the header, then each entry's tag, type and
/// value — the offset, for a `RATIONAL` — in the order written, and nothing
/// after the one directory.
fn fax_directory(file: &[u8]) -> Vec<(u16, u16, u32)> {
    assert_eq!(&file[..4], b"II*\0", "p.13: little-endian and 42");
    let le16 = |at: usize| u16::from_le_bytes([file[at], file[at + 1]]);
    let le32 = |at: usize| u32::from_le_bytes([file[at], file[at + 1], file[at + 2], file[at + 3]]);
    let directory = le32(4) as usize;
    assert_eq!(
        directory % 2,
        0,
        "p.13: the directory starts on a word boundary"
    );
    let count = usize::from(le16(directory));
    let entries: Vec<(u16, u16, u32)> = (0..count)
        .map(|index| {
            let at = directory + 2 + 12 * index;
            assert_eq!(le32(at + 4), 1, "one value an entry");
            let kind = le16(at + 2);
            let value = if kind == 3 {
                u32::from(le16(at + 8))
            } else {
                le32(at + 8)
            };
            (le16(at), kind, value)
        })
        .collect();
    assert_eq!(
        le32(directory + 2 + 12 * count),
        0,
        "no directory after the first"
    );
    assert!(
        entries.windows(2).all(|pair| pair[0].0 < pair[1].0),
        "p.15: the entries in ascending tag order: {entries:?}"
    );
    entries
}

/// **A fax wrapped in a TIFF decodes as the fax** (FT-29.3): for `K` below,
/// at and above zero — two-dimensional, modified Huffman, one-dimensional
/// with EOLs and with none, mixed — byte-aligned and not, an EOL starting on
/// the byte boundary or ending on it, and both
/// polarities, the file [`tiff_fax`] writes decodes through [`tiff_decode`] to
/// what [`ccitt::decode`] makes of the data under its own parameters, a bit
/// expanded to 0 or 255 as the reader expands one, and the data is the
/// picture coded. Its one strip holds the data byte for byte, and its
/// directory is the map the module header gives: the compression and the
/// `T4Options` or `T6Options` for the coding, whose bit 2 is set for EOLs that
/// end on a byte boundary alone, the photometric for the
/// polarity, the geometry, `FillOrder` 1, one sample of one bit, the
/// resolution as a `RATIONAL` over 1000 and inches — read back as the reader
/// reads a fax's, and walked here by p.15.
#[test]
fn a_fax_wrapped_in_a_tiff_decodes_as_the_fax() {
    let rows = fax_rows();
    let width = rows[0].len() as u32;
    let height = rows.len() as u32;
    // The coding, its parameters, and the compression and options the
    // directory says for them.
    let cases: [(Fax, i32, bool, bool, TiffCompression, Option<u32>); 9] = [
        (Fax::G4, -1, false, false, TiffCompression::CcittG4, Some(0)),
        (
            Fax::ModifiedHuffman,
            0,
            true,
            false,
            TiffCompression::ModifiedHuffman,
            None,
        ),
        (
            Fax::G3OneDimensionalAligned,
            0,
            true,
            true,
            TiffCompression::CcittG3,
            Some(0),
        ),
        (
            Fax::G3OneDimensionalFilled,
            0,
            true,
            true,
            TiffCompression::CcittG3,
            Some(4),
        ),
        (
            Fax::G3OneDimensional,
            0,
            false,
            true,
            TiffCompression::CcittG3,
            Some(0),
        ),
        (
            Fax::OneDimensionalBare,
            0,
            false,
            false,
            TiffCompression::CcittG3,
            Some(0),
        ),
        (
            Fax::G3Mixed,
            6,
            false,
            true,
            TiffCompression::CcittG3,
            Some(1),
        ),
        (
            Fax::G3MixedAligned,
            6,
            true,
            true,
            TiffCompression::CcittG3,
            Some(1),
        ),
        (
            Fax::G3MixedFilled,
            6,
            true,
            true,
            TiffCompression::CcittG3,
            Some(5),
        ),
    ];
    for (coding, k, byte_align, end_of_line, compression, options) in cases {
        for black_is_1 in [false, true] {
            let label = format!("{coding:?}, black is 1: {black_is_1}");
            let data = encode_ccitt(&rows, coding);
            let params = CcittParams {
                k,
                columns: width,
                rows: height,
                black_is_1,
                byte_align,
                end_of_line,
                end_of_block: true,
            };
            let (bits, warnings) = ccitt::decode(&data, &params, 1 << 16);
            assert!(warnings.is_empty(), "{label}: {warnings:?}");
            let picture: Vec<u8> = rows
                .iter()
                .flat_map(|row| {
                    row.chunks(8).map(|eight| {
                        eight.iter().fold(0u8, |byte, &black| {
                            (byte << 1) | u8::from(black == black_is_1)
                        })
                    })
                })
                .collect();
            assert_eq!(bits, picture, "{label}: the data is the picture coded");

            let file = tiff_fax(&TiffFax {
                data: &data,
                params,
                width,
                height,
                resolution: Some([300.0, 150.5]),
            })
            .unwrap_or_else(|e| panic!("{label}: {e}"));
            let image = tiff_decode(&file, &CAP).unwrap_or_else(|e| panic!("{label}: {e}"));
            assert_eq!(
                (image.width, image.height, image.colour),
                (width, height, TiffColour::Grey),
                "{label}"
            );
            assert!(image.complete, "{label}");
            assert!(image.warnings.is_empty(), "{label}: {:?}", image.warnings);
            let expanded: Vec<u8> = bits
                .iter()
                .flat_map(|&byte| (0..8).map(move |bit| ((byte >> (7 - bit)) & 1) * 255))
                .collect();
            assert_eq!(image.data, expanded, "{label}: the fax's picture");

            let scan = tiff_scan(&file).unwrap_or_else(|e| panic!("{label}: {e}"));
            assert_eq!(scan.segments, vec![data.as_slice()], "{label}: the strip");
            assert_eq!(scan.compression, compression, "{label}");
            let t4 = options.unwrap_or(0);
            let is_aligned = t4 & 4 != 0 || compression == TiffCompression::ModifiedHuffman;
            let expected_k = match compression {
                TiffCompression::CcittG4 => -1,
                _ => i32::from(t4 & 1 != 0) * 4,
            };
            assert_eq!(
                scan.ccitt,
                Some(TiffCcitt {
                    k: expected_k,
                    byte_align: is_aligned,
                    uncompressed: false,
                }),
                "{label}"
            );
            assert_eq!(
                scan.photometric,
                if black_is_1 {
                    TiffPhotometric::BlackIsZero
                } else {
                    TiffPhotometric::WhiteIsZero
                },
                "{label}"
            );
            assert_eq!(
                (
                    scan.bits_per_sample,
                    scan.samples_per_pixel,
                    scan.fill_order
                ),
                (1, 1, 1),
                "{label}"
            );
            assert_eq!(
                scan.layout,
                TiffLayout::Strips {
                    rows_per_strip: height
                },
                "{label}"
            );
            assert_eq!(
                scan.resolution,
                Some(TiffResolution {
                    x: (300_000, 1000),
                    y: (150_500, 1000),
                    unit: 2,
                }),
                "{label}"
            );
            assert!(scan.little_endian && scan.warnings.is_empty(), "{label}");

            let entries = fax_directory(&file);
            let field = |tag: u16| {
                entries
                    .iter()
                    .find(|entry| entry.0 == tag)
                    .map(|entry| (entry.1, entry.2))
            };
            assert_eq!(field(TAG_COMPRESSION), Some((3, scan_code(compression))));
            assert_eq!(field(TAG_PHOTOMETRIC), Some((3, u32::from(black_is_1))));
            assert_eq!(field(TAG_FILL_ORDER), Some((3, 1)));
            assert_eq!(field(TAG_BITS_PER_SAMPLE), Some((3, 1)));
            assert_eq!(field(TAG_RESOLUTION_UNIT), Some((3, 2)));
            assert_eq!(field(TAG_IMAGE_WIDTH), Some((4, width)));
            assert_eq!(field(TAG_IMAGE_LENGTH), Some((4, height)));
            assert_eq!(field(TAG_ROWS_PER_STRIP), Some((4, height)));
            assert_eq!(field(TAG_STRIP_BYTE_COUNTS), Some((4, data.len() as u32)));
            let (_, strip_at) = field(TAG_STRIP_OFFSETS).expect("StripOffsets");
            assert_eq!(&file[strip_at as usize..], data.as_slice(), "{label}");
            let t6 = 293;
            match compression {
                TiffCompression::CcittG4 => {
                    assert_eq!(field(t6), Some((4, 0)));
                    assert_eq!(field(TAG_T4_OPTIONS), None);
                }
                TiffCompression::CcittG3 => {
                    assert_eq!(field(TAG_T4_OPTIONS), Some((4, t4)), "{label}");
                    assert_eq!(field(t6), None);
                }
                _ => {
                    assert_eq!(field(TAG_T4_OPTIONS), None);
                    assert_eq!(field(t6), None);
                }
            }
            assert_eq!(entries.len(), if options.is_some() { 13 } else { 12 });
        }
    }

    // A resolution no RATIONAL over 1000 states is written as 72, as none
    // is.
    let data = encode_ccitt(&rows, Fax::G4);
    let fax = |resolution| TiffFax {
        data: &data,
        params: CcittParams {
            k: -1,
            columns: width,
            rows: 0,
            black_is_1: false,
            byte_align: false,
            end_of_line: false,
            end_of_block: true,
        },
        width,
        height,
        resolution,
    };
    for (resolution, x, y) in [
        (None, (72_000, 1000), (72_000, 1000)),
        (Some([f64::NAN, 0.0004]), (72_000, 1000), (72_000, 1000)),
        (Some([5e6, 0.0005]), (72_000, 1000), (1, 1000)),
        (
            Some([4_294_967.295, 96.0]),
            (u32::MAX, 1000),
            (96_000, 1000),
        ),
    ] {
        let file = tiff_fax(&fax(resolution)).expect("a G4 fax");
        let scan = tiff_scan(&file).expect("it scans");
        assert_eq!(
            scan.resolution,
            Some(TiffResolution { x, y, unit: 2 }),
            "{resolution:?}"
        );
        assert_eq!(scan.height, height, "rows 0 takes the image's height");
    }
}

/// The compression code [`TiffCompression`] names, for the directory walk.
fn scan_code(compression: TiffCompression) -> u32 {
    match compression {
        TiffCompression::ModifiedHuffman => 2,
        TiffCompression::CcittG3 => 3,
        TiffCompression::CcittG4 => 4,
        other => panic!("{other:?} is no fax coding"),
    }
}

/// **A fax a TIFF cannot state is refused by name** (FT-29.3): two-dimensional
/// coding with byte-aligned rows or an EOL before each, which `T6Options`
/// cannot say; columns that are not the image's width; and no columns or no
/// rows. Each refusal says what it is; the same coding framed as T.6 frames
/// it is written.
#[test]
fn a_fax_a_tiff_cannot_state_is_refused() {
    let rows = fax_rows();
    let data = encode_ccitt(&rows, Fax::G4);
    let params = CcittParams {
        k: -1,
        columns: 16,
        rows: 6,
        black_is_1: false,
        byte_align: false,
        end_of_line: false,
        end_of_block: true,
    };
    let fax = |params, width, height| TiffFax {
        data: &data,
        params,
        width,
        height,
        resolution: None,
    };
    assert!(tiff_fax(&fax(params, 16, 6)).is_ok());
    for (byte_align, end_of_line) in [(true, false), (false, true), (true, true)] {
        assert_eq!(
            tiff_fax(&fax(
                CcittParams {
                    byte_align,
                    end_of_line,
                    ..params
                },
                16,
                6
            )),
            Err(TiffFaxError::G4Framing {
                byte_align,
                end_of_line
            })
        );
    }
    assert_eq!(
        tiff_fax(&fax(params, 17, 6)),
        Err(TiffFaxError::ColumnsNotWidth {
            columns: 16,
            width: 17
        })
    );
    assert_eq!(
        tiff_fax(&fax(CcittParams { rows: 0, ..params }, 16, 0)),
        Err(TiffFaxError::BadDimensions { width: 16, rows: 0 })
    );
    assert_eq!(
        tiff_fax(&fax(
            CcittParams {
                columns: 0,
                ..params
            },
            0,
            6
        )),
        Err(TiffFaxError::BadDimensions { width: 0, rows: 6 })
    );
    for refusal in [
        TiffFaxError::G4Framing {
            byte_align: true,
            end_of_line: false,
        },
        TiffFaxError::ColumnsNotWidth {
            columns: 16,
            width: 17,
        },
        TiffFaxError::BadDimensions { width: 0, rows: 6 },
        TiffFaxError::TooLong { bytes: usize::MAX },
    ] {
        assert!(!refusal.to_string().is_empty());
    }
}

/// `Compression` 7 in the form TIFF Technical Note 2 defines: the tables in
/// tag 347 and an abbreviated image datastream in the strip.
///
/// Asserted two ways, and the split between them is deliberate. What this
/// module adds to `jpeg.rs` is the **splice** and the **placement**, so the
/// exact claim is against `jpeg_decode`'s own output over the same spliced
/// stream: byte for byte, no tolerance. The literal values `flat_jpeg` encoded
/// are asserted separately and to within one, because they belong to the
/// integer IDCT rather than to TIFF — a DC-only block of 8x(v-128) comes back
/// as v or v-1 depending on where `jpeg.rs` rounds, and pinning that number
/// here would make a TIFF test fail for a JPEG reason. That every pixel of a
/// block is the *same* value is asserted with no tolerance at all, since a
/// mis-spliced table set is what makes a flat block stop being flat.
#[test]
fn a_jpeg_strip_is_spliced_with_the_tables_tag_and_decoded() {
    let value = |bx: usize, by: usize| (40 + bx * 30 + by * 15) as u8;
    let strip = flat_jpeg(2, 2, value);
    let tables = jpeg_tables();
    let file = TiffFile::new(false)
        .tag(long(TAG_IMAGE_WIDTH, 16))
        .tag(long(TAG_IMAGE_LENGTH, 16))
        .tag(short(TAG_BITS_PER_SAMPLE, 8))
        .tag(short(TAG_COMPRESSION, 7))
        .tag(short(TAG_PHOTOMETRIC, 1))
        .tag(short(TAG_SAMPLES_PER_PIXEL, 1))
        .tag(long(TAG_ROWS_PER_STRIP, 16))
        .tag(undefined(TAG_JPEG_TABLES, &tables))
        .segments(vec![strip.clone()], false)
        .build();

    let img = tiff_decode(&file, &CAP).expect("decodes");
    assert_eq!(img.colour, TiffColour::Grey);
    for by in 0..2usize {
        for bx in 0..2usize {
            let at = (by * 8) * 16 + bx * 8;
            let got = img.data[at];
            assert!(
                got.abs_diff(value(bx, by)) <= 1,
                "block ({bx}, {by}) came back {got}, not {}",
                value(bx, by)
            );
            for row in 0..8usize {
                for col in 0..8usize {
                    assert_eq!(
                        img.data[(by * 8 + row) * 16 + bx * 8 + col],
                        got,
                        "a flat block came back unflat, so the splice is wrong"
                    );
                }
            }
        }
    }

    let spliced = [&tables[..tables.len() - 2], &strip[2..]].concat();
    let direct = crate::jpeg_decode(&spliced, 1 << 20).expect("the spliced stream is a JPEG");
    assert_eq!(img.data, direct.data, "the splice is the whole difference");
}

/// A `Compression` 7 strip that is already a complete JPEG, with no tables tag
/// at all — the other half of Technical Note 2, and the shape a writer that
/// emits one strip per file uses.
#[test]
fn a_jpeg_strip_that_carries_its_own_tables_needs_no_splice() {
    let value = |_: usize, _: usize| 200u8;
    let mut whole = jpeg_tables();
    whole.truncate(whole.len() - 2);
    let strip = flat_jpeg(1, 1, value);
    whole.extend_from_slice(&strip[2..]);

    let file = image(
        Simple {
            little: true,
            width: 8,
            height: 8,
            depth: 8,
            samples: 1,
            photometric: 1,
            compression: 7,
        },
        whole,
    );
    let img = tiff_decode(&file, &CAP).expect("decodes");
    assert!(
        img.data[0].abs_diff(200) <= 1,
        "the IDCT's own rounding, no more"
    );
    assert!(img.data.iter().all(|&b| b == img.data[0]), "one flat block");
}

/// A file of `Compression` 6 (§22): `stream` behind its directory, which has
/// the tags that `fields` gives for the offset the stream is at.
fn old_style(shape: Simple, stream: &[u8], fields: impl Fn(u32) -> Vec<Tag>) -> Vec<u8> {
    let directory = |at: u32| {
        let file = TiffFile::new(shape.little)
            .tag(long(TAG_IMAGE_WIDTH, shape.width))
            .tag(long(TAG_IMAGE_LENGTH, shape.height))
            .tag(short(TAG_COMPRESSION, 6))
            .tag(short(TAG_PHOTOMETRIC, shape.photometric))
            .tag(short(TAG_SAMPLES_PER_PIXEL, shape.samples));
        fields(at).into_iter().fold(file, TiffFile::tag).build()
    };
    let at = directory(0).len() as u32;
    [directory(at), stream.to_vec()].concat()
}

/// Three samples by three as the lossless process of `JPEGProc` 14 codes them,
/// and what they are: the frame that `jpeg`'s own tests work out by hand from
/// T.81 Annex H, code by code.
const LOSSLESS: (&[u8], [u8; 9]) = (
    b"\xFF\xD8\
      \xFF\xC3\x00\x0B\x08\x00\x03\x00\x03\x01\x01\x11\x00\
      \xFF\xC4\x00\x17\x00\x01\x01\x01\x01\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x01\x02\x03\x04\
      \xFF\xDA\x00\x08\x01\x01\x00\x04\x00\x00\
      \xA6\x0D\x34\x83\xA7\
      \xFF\xD9",
    [130, 131, 128, 129, 134, 135, 126, 130, 140],
);

/// **`Compression` 6 whose `JPEGInterchangeFormat` points at a whole JPEG is
/// that JPEG** (§22): the field, the length that is "useful for extracting the
/// JPEG interchange format bitstream", and the strips, which point into it past
/// its headers, or are left out as many writers do. The samples are the
/// stream's, whatever is right or wrong about the fields that repeat it.
#[test]
fn an_old_style_jpeg_is_the_interchange_stream_it_points_at() {
    let (stream, samples) = LOSSLESS;
    let shape = Simple {
        little: true,
        width: 3,
        height: 3,
        depth: 8,
        samples: 1,
        photometric: 1,
        compression: 6,
    };
    let length = stream.len() as u32;
    // The scan's data, past every header: what a strip points at.
    let data = length - 7;
    let whole = move |at| vec![short(512, 14), long(513, at), long(514, length)];
    type Fields = Box<dyn Fn(u32) -> Vec<Tag>>;
    let cases: Vec<(&str, Fields)> = vec![
        ("the stream and its length", Box::new(whole)),
        ("the stream alone", Box::new(|at| vec![long(513, at)])),
        (
            "no length to speak of",
            Box::new(|at| vec![long(513, at), long(514, 0)]),
        ),
        (
            "a length past the file",
            Box::new(move |at| vec![long(513, at), long(514, length + 900)]),
        ),
        (
            "a length short of the end",
            Box::new(move |at| vec![long(513, at), long(514, length - 3)]),
        ),
        (
            "everything §22 asks for",
            Box::new(move |at| {
                let mut fields = whole(at);
                fields.push(short(TAG_BITS_PER_SAMPLE, 8));
                fields.push(short(TAG_PLANAR_CONFIGURATION, 1));
                fields.push(short(515, 0));
                fields.push(short(517, 4));
                fields.push(short(518, 0));
                fields.push(long(520, at + 20));
                fields.push(long(TAG_STRIP_OFFSETS, at + data));
                fields.push(long(TAG_STRIP_BYTE_COUNTS, 5));
                fields.push(long(TAG_ROWS_PER_STRIP, 3));
                fields
            }),
        ),
    ];
    for (what, fields) in &cases {
        for little in [true, false] {
            // Something of the file's own behind the stream.
            let file = [
                &old_style(Simple { little, ..shape }, stream, fields)[..],
                b"\xFF\xD8",
            ];
            let file = file.concat();
            let scan = tiff_scan(&file).expect(what);
            assert_eq!(scan.compression, TiffCompression::Jpeg, "{what}");
            assert_eq!(scan.segments, [stream], "{what}: from its SOI to its EOI");
            assert_eq!(
                (scan.bits_per_sample, scan.segments_needed()),
                (8, 1),
                "{what}"
            );
            let img = tiff_decode(&file, &CAP).expect(what);
            assert_eq!(img.data, samples, "{what}");
            assert!(img.complete && img.warnings.is_empty(), "{what}");
        }
    }

    // Two components of colour and the light, as the baseline process codes
    // them, under each photometric that three components have.
    let coded = [90u8, 200, 30];
    let baseline = whole_jpeg(&[], &flat_frame((16, 8), 3, |_, _, c| coded[c]));
    for (photometric, transform) in [
        (6, crate::JpegTransform::Luminance),
        (2, crate::JpegTransform::None),
    ] {
        let shape = Simple {
            width: 16,
            height: 8,
            samples: 3,
            photometric,
            ..shape
        };
        let file = old_style(shape, &baseline, |at| vec![short(512, 1), long(513, at)]);
        let img = tiff_decode(&file, &CAP).expect("decodes");
        let direct = crate::jpeg_decode_as(&baseline, 1 << 20, transform);
        assert_eq!(img.colour, TiffColour::Rgb);
        assert_eq!(img.data, direct.expect("it decodes").data);
        assert!(img.complete);
    }

    // One that stops before its end is as much of the picture as it has.
    let cut = &baseline[..baseline.len() - 5];
    let shape = Simple {
        width: 16,
        height: 8,
        samples: 3,
        photometric: 6,
        ..shape
    };
    let file = old_style(shape, cut, |at| vec![long(513, at)]);
    let img = tiff_decode(&file, &CAP).expect("decodes");
    assert!(!img.complete);
}

/// **`Compression` 6 without a whole JPEG is refused by its number**: a file
/// whose tables are in `JPEGQTables`, `JPEGDCTables` and `JPEGACTables` and its
/// data in strips that are no JPEG; one whose field is zero, which §22 has be
/// none; and one whose field points at no JPEG, at the headers of one, or out
/// of the file.
#[test]
fn an_old_style_jpeg_in_its_fields_is_refused_by_name() {
    let (stream, _) = LOSSLESS;
    let shape = Simple {
        little: false,
        width: 3,
        height: 3,
        depth: 8,
        samples: 1,
        photometric: 1,
        compression: 6,
    };
    let headers = stream.len() as u32 - 7;
    let strips = move |at| {
        vec![
            short(512, 14),
            short(517, 4),
            long(520, at + 20),
            long(TAG_STRIP_OFFSETS, at + headers),
            long(TAG_STRIP_BYTE_COUNTS, 5),
            long(TAG_ROWS_PER_STRIP, 3),
        ]
    };
    for (what, interchange) in [
        ("no field", None),
        ("a zero", Some((0i64, 0u32))),
        ("no SOI", Some((1, 40))),
        ("the headers", Some((0, headers))),
        ("past the file", Some((90_000, 40))),
    ] {
        let file = old_style(shape, stream, |at| {
            let mut fields = strips(at);
            if let Some((past, length)) = interchange {
                let points = if length == 0 { 0 } else { at + past as u32 };
                fields.extend([long(513, points), long(514, length)]);
            }
            fields
        });
        let refused = TiffError::UnsupportedCompression(6);
        assert_eq!(tiff_decode(&file, &CAP).unwrap_err(), refused, "{what}");
    }
    // Headers with no scan behind them at all, whatever length is given.
    let file = old_style(shape, &stream[..headers as usize], |at| vec![long(513, at)]);
    let refused = TiffError::UnsupportedCompression(6);
    assert_eq!(tiff_decode(&file, &CAP).unwrap_err(), refused);
}

/// **A JPEG strip is read at the depth the directory says of it**, which
/// Technical Note 2 has be its frame's own precision, 2 to 16 bits in a lossless
/// one: of more than eight bits each sample comes out in sixteen, scaled to
/// nearest, and of eight as it is. The strips are the lossless seeds of the
/// `jpeg` fuzz target, held to Annex H where they are written.
#[test]
fn a_lossless_jpeg_strip_keeps_the_depth_its_frame_has() {
    let grey: &[u8] = include_bytes!("../../../../fuzz/corpus/jpeg/lossless-grey16.jpg");
    let apart: &[u8] = include_bytes!("../../../../fuzz/corpus/jpeg/lossless-scans-apart.jpg");
    for (strip, size, depth, samples, photometric) in
        [(grey, (9, 7), 16u16, 1u16, 1u16), (apart, (9, 6), 12, 3, 6)]
    {
        let direct = crate::jpeg_decode_wide(strip, 1 << 20, crate::JpegTransform::Unstated);
        let direct = direct.expect("the strip is a JPEG");
        assert_eq!(u16::from(direct.precision), depth);
        let top = (1u32 << depth) - 1;
        let expect: Vec<u8> = direct
            .samples
            .iter()
            .flat_map(|&s| (((u32::from(s) * 65_535 + top / 2) / top) as u16).to_be_bytes())
            .collect();
        for little in [false, true] {
            let shape = Simple {
                little,
                width: size.0,
                height: size.1,
                depth,
                samples,
                photometric,
                compression: 7,
            };
            let img = tiff_decode(&image(shape, strip.to_vec()), &CAP).expect("decodes");
            assert_eq!(img.bits_per_component, 16, "{depth} bits");
            assert_eq!(img.data, expect, "{depth} bits");
            assert!(img.complete && img.warnings.is_empty(), "{depth} bits");
        }
    }

    let rgb: &[u8] = include_bytes!("../../../../fuzz/corpus/jpeg/lossless-rgb-restarts.jpg");
    let shape = Simple {
        little: true,
        width: 10,
        height: 9,
        depth: 8,
        samples: 3,
        photometric: 2,
        compression: 7,
    };
    let img = tiff_decode(&image(shape, rgb.to_vec()), &CAP).expect("decodes");
    let direct = crate::jpeg_decode(rgb, 1 << 20).expect("the strip is a JPEG");
    assert_eq!((img.bits_per_component, &img.data), (8, &direct.data));

    for depth in [1, 17, 32] {
        let file = image(Simple { depth, ..shape }, rgb.to_vec());
        let refused = TiffError::UnsupportedBitDepth(depth);
        assert_eq!(tiff_decode(&file, &CAP).unwrap_err(), refused);
    }
}

/// **What a strip's own codec does is in the count**: a TIFF of one JPEG strip,
/// of eight bits and of sixteen, and of one JPEG 2000 codestream, takes the
/// steps that the strip takes by itself, one for the strip, and those of the
/// raster, and a strip that stops half way takes fewer.
#[test]
fn a_strip_with_a_codec_of_its_own_counts_what_that_takes() {
    use crate::{jpeg_decode_counted, jpx_decode_counted, tiff_decode_counted};
    let eight = whole_jpeg(&[], &flat_jpeg(4, 4, |bx, by| (40 * bx + 9 * by) as u8));
    let sixteen: &[u8] = include_bytes!("../../../../fuzz/corpus/jpeg/lossless-grey16.jpg");
    let samples: Vec<u8> = (0..32 * 32u32).map(|n| (n * n % 251) as u8).collect();
    let source = crate::JpxSource {
        width: 32,
        height: 32,
        components: 1,
        precision: 8,
        signed: false,
        colour: crate::JpxColour::Greyscale,
        stride: 32,
        data: &samples,
    };
    let codestream = crate::jpx_encode(&source, &crate::JpxOptions::default());
    let codestream = codestream.expect("it encodes");
    let own = |strip: &[u8], compression: u16, depth: u16| match (compression, depth) {
        (7, 8) => jpeg_decode_counted(strip, 1 << 20).1,
        (7, _) => jpeg::decode_wide_counted(strip, 1 << 20, crate::JpegTransform::Unstated).1,
        _ => jpx_decode_counted(strip, &CAP, &mut Vec::new()).1,
    };
    for (strip, size, depth, compression) in [
        (&eight[..], (32, 32), 8, 7),
        (sixteen, (9, 7), 16, 7),
        (&codestream, (32, 32), 8, 34712),
    ] {
        let shape = Simple {
            little: true,
            width: size.0,
            height: size.1,
            depth,
            samples: 1,
            photometric: 1,
            compression,
        };
        let count = |strip: &[u8]| tiff_decode_counted(&image(shape, strip.to_vec()), &CAP);
        let (decoded, steps) = count(strip);
        let raster = decoded.expect("it decodes").data.len() as u64;
        let what = format!("{compression} at {depth} bits");
        let own = own(strip, compression, depth);
        assert!(own > raster, "{what}: {own}");
        assert_eq!(steps, own + 1 + raster, "{what}");
        let (_, short) = count(&strip[..strip.len() / 2]);
        assert!(short < steps, "{what}: {short} of {steps}");
    }
}

/// **What the components of a JPEG strip are is what `PhotometricInterpretation`
/// says of them** (TIFF Technical Note 2, "What data is being compressed?"),
/// unless the stream has a marker that says so, Adobe's by its flag or JFIF's.
/// RGB that has neither is the next test's.
#[test]
fn a_jpeg_strip_is_of_the_colour_that_the_directory_says() {
    let coded = [90u8, 200, 30];
    let frame = flat_frame((8, 8), 3, |_, _, c| coded[c]);
    let adobe = |flag| {
        marker(
            0xEE,
            &[&b"Adobe\x00\x64\x00\x00\x00\x00"[..], &[flag]].concat(),
        )
    };
    let jfif = marker(0xE0, b"JFIF\x00\x01\x02\x00\x00\x01\x00\x01\x00\x00");
    for (name, markers, photometric, luminance) in [
        ("no marker", Vec::new(), 6u16, true),
        ("Adobe's 0", adobe(0), 2, false),
        ("Adobe's 0", adobe(0), 6, false),
        ("Adobe's 1", adobe(1), 2, true),
        ("Adobe's 1", adobe(1), 6, true),
        ("JFIF's", jfif.clone(), 2, true),
        ("JFIF's", jfif, 6, true),
    ] {
        let shape = Simple {
            little: true,
            width: 8,
            height: 8,
            depth: 8,
            samples: 3,
            photometric,
            compression: 7,
        };
        let file = image(shape, whole_jpeg(&markers, &frame));
        let img = tiff_decode(&file, &CAP).expect("decodes");
        let what = format!("{name} under {photometric}");
        assert!(img.complete, "{what}");
        assert_eq!(img.colour, TiffColour::Rgb, "{what}");
        let transform = match luminance {
            true => crate::JpegTransform::Luminance,
            false => crate::JpegTransform::None,
        };
        let direct = crate::jpeg_decode_as(&whole_jpeg(&[], &frame), 1 << 20, transform);
        assert_eq!(
            img.data,
            direct.expect("the strip is a JPEG").data,
            "{what}"
        );
        let near = |(got, own): (&u8, &u8)| got.abs_diff(*own) <= 1;
        assert_eq!(img.data.iter().zip(&coded).all(near), !luminance, "{what}");
    }
}

/// **RGB that no marker speaks for is read as a JPEG by itself is**, for YCbCr,
/// in a lossy frame of eight bits: in a strip, in one whose tables are the file's
/// and in a tile. That is not what Technical Note 2 asks for, which is RGB as it
/// stands; [`TiffScan::jpeg_transform`] says why. What the reading is not of is
/// read as the Note has it: a lossless frame, and one of twelve bits. (So is the
/// stream of `Compression` 6, in
/// `an_old_style_jpeg_is_the_interchange_stream_it_points_at`.)
#[test]
fn rgb_that_no_marker_speaks_for_is_read_as_a_jpeg_by_itself() {
    let coded = [90u8, 200, 30];
    let frame = flat_frame((16, 16), 3, |_, _, c| coded[c]);
    let bare = whole_jpeg(&[], &frame);
    let by_itself = crate::jpeg_decode(&bare, 1 << 20).expect("a JPEG").data;
    assert!(by_itself.chunks_exact(3).all(|pixel| pixel != coded));
    let fields = |more: Vec<Tag>| {
        let own = vec![short(TAG_COMPRESSION, 7)];
        three(8, (16, 16), 2, [own, more].concat())
    };
    let tables = undefined(TAG_JPEG_TABLES, &jpeg_tables());
    let tiles = vec![long(TAG_TILE_WIDTH, 16), long(TAG_TILE_LENGTH, 16)];
    let rows = long(TAG_ROWS_PER_STRIP, 16);
    for (what, more, segment, tiled) in [
        ("a strip", vec![rows.clone()], &bare, false),
        ("the file's tables", vec![rows, tables], &frame, false),
        ("a tile", tiles, &bare, true),
    ] {
        let file = fields(more).segments(vec![segment.clone()], tiled).build();
        let img = tiff_decode(&file, &CAP).expect("decodes");
        assert!(img.complete && img.warnings.is_empty(), "{what}");
        assert_eq!(
            (img.colour, img.data),
            (TiffColour::Rgb, by_itself.clone()),
            "{what}"
        );
    }

    // The same frame at twelve bits, which T.81's extended process has, and a
    // lossless one without the marker it is written behind.
    let mut twelve = bare;
    let frame = twelve
        .windows(2)
        .position(|w| w == [0xFF, 0xC0])
        .expect("a frame");
    (twelve[frame + 1], twelve[frame + 4]) = (0xC1, 12);
    let marked: &[u8] = include_bytes!("../../../../fuzz/corpus/jpeg/lossless-rgb-restarts.jpg");
    assert_eq!(marked[2..4], [0xFF, 0xEE], "Adobe's");
    let lossless = [&marked[..2], &marked[18..]].concat();
    for (what, strip, size, depth) in [
        ("twelve bits", twelve, (16, 16), 12u16),
        ("lossless", lossless, (10, 9), 8),
    ] {
        let as_it_stands = crate::JpegTransform::None;
        let wide = crate::jpeg_decode_wide(&strip, 1 << 20, as_it_stands).expect("a JPEG");
        let expect: Vec<u8> = match depth {
            8 => wide.samples.iter().map(|&s| s as u8).collect(),
            _ => {
                let scaled = |&s: &u16| ((u32::from(s) * 65_535 + 2_047) / 4_095) as u16;
                wide.samples
                    .iter()
                    .map(scaled)
                    .flat_map(u16::to_be_bytes)
                    .collect()
            }
        };
        let shape = Simple {
            little: true,
            width: size.0,
            height: size.1,
            depth,
            samples: 3,
            photometric: 2,
            compression: 7,
        };
        let img = tiff_decode(&image(shape, strip), &CAP).expect("decodes");
        assert_eq!(img.data, expect, "{what}");
    }
}

/// **A JPEG strip's rows are its frame's.** Technical Note 2 has a frame be of
/// its strip's size and no larger; one of whole blocks, or a last strip coded to
/// `RowsPerStrip`, still puts each sample where it is, and one that lacks some
/// says so.
#[test]
fn a_jpeg_strip_is_read_by_the_rows_and_columns_of_its_frame() {
    let value = |strip: usize, bx: usize| (40 + 60 * bx + 20 * strip) as u8;
    let file = |across: u16, last: u16| {
        let strips = (0..3).map(|strip| {
            let rows = if strip == 2 { last } else { 8 };
            let frame = flat_frame((across, rows), 1, |bx, _, _| value(strip, bx));
            whole_jpeg(&[], &frame)
        });
        TiffFile::new(false)
            .tag(long(TAG_IMAGE_WIDTH, 10))
            .tag(long(TAG_IMAGE_LENGTH, 17))
            .tag(short(TAG_BITS_PER_SAMPLE, 8))
            .tag(short(TAG_COMPRESSION, 7))
            .tag(short(TAG_PHOTOMETRIC, 1))
            .tag(short(TAG_SAMPLES_PER_PIXEL, 1))
            .tag(long(TAG_ROWS_PER_STRIP, 8))
            .segments(strips.collect(), false)
            .build()
    };
    for (across, last) in [(10u16, 1u16), (16, 8), (8, 8)] {
        let img = tiff_decode(&file(across, last), &CAP).expect("decodes");
        for (at, got) in img.data.iter().enumerate() {
            let (x, y) = (at % 10, at / 10);
            let own = match x < usize::from(across) {
                true => value(y / 8, x / 8),
                false => 0,
            };
            assert!(got.abs_diff(own) <= 1, "{across}: {got} for {own}");
        }
        assert_eq!(img.complete, across >= 10, "{across} columns");
    }
}

/// A strip whose JPEG, or whose JPEG 2000 codestream, stops before its end is
/// not a complete one, whatever its decoder made of the rest.
#[test]
fn a_coded_picture_cut_short_is_not_complete() {
    let frame = flat_frame((64, 64), 1, |bx, by, _| (bx * 31 + by * 7) as u8);
    let jpeg = whole_jpeg(&[], &frame);
    let pixels: Vec<u8> = (0..64 * 64u32).map(|at| (at * 7) as u8).collect();
    let source = crate::JpxSource {
        width: 64,
        height: 64,
        components: 1,
        precision: 8,
        signed: false,
        colour: crate::JpxColour::Greyscale,
        stride: 64,
        data: &pixels,
    };
    let options = crate::JpxOptions {
        grid: crate::JpxGrid {
            tile_size: Some((32, 32)),
            ..crate::JpxGrid::default()
        },
        ..crate::JpxOptions::default()
    };
    let codestream = crate::jpx_encode(&source, &options).expect("it encodes");
    // The first two of four tile-parts, each as long as its header says (T.800
    // A.4.2), and the end of the codestream.
    let first = codestream.windows(2).position(|two| two == [0xFF, 0x90]);
    let tiles = (0..2).fold(first.expect("a tile-part"), |at, _| {
        let length = codestream[at + 6..at + 10].try_into().expect("four bytes");
        at + u32::from_be_bytes(length) as usize
    });
    let halved = [&codestream[..tiles], &[0xFF, 0xD9]].concat();
    let cut = jpeg[..jpeg.len() - 40].to_vec();
    for (compression, strip, cut) in [(7u16, jpeg, cut), (34712, codestream, halved)] {
        let shape = Simple {
            little: true,
            width: 64,
            height: 64,
            depth: 8,
            samples: 1,
            photometric: 1,
            compression,
        };
        let whole = tiff_decode(&image(shape, strip), &CAP).expect("decodes");
        assert!(whole.complete, "compression {compression}");
        let img = tiff_decode(&image(shape, cut), &CAP).expect("decodes");
        assert!(!img.complete, "compression {compression}");
        assert_eq!(img.data[..64], whole.data[..64], "the rows it has");
    }
}

// ---- strips, tiles and planes ------------------------------------------

#[test]
fn a_multi_strip_image_reassembles_in_order() {
    let pixels = distinct_rgb(4, 7);
    let row = 4 * 3;
    // Three rows a strip over seven rows: two full strips and a short one,
    // which is p.39's "the last strip may have fewer rows".
    let strips: Vec<Vec<u8>> = pixels.chunks(row * 3).map(<[u8]>::to_vec).collect();
    assert_eq!(strips.len(), 3);
    let file = TiffFile::new(true)
        .tag(long(TAG_IMAGE_WIDTH, 4))
        .tag(long(TAG_IMAGE_LENGTH, 7))
        .tag(shorts(TAG_BITS_PER_SAMPLE, &[8, 8, 8]))
        .tag(short(TAG_COMPRESSION, 1))
        .tag(short(TAG_PHOTOMETRIC, 2))
        .tag(short(TAG_SAMPLES_PER_PIXEL, 3))
        .tag(long(TAG_ROWS_PER_STRIP, 3))
        .segments(strips, false)
        .build();
    assert_eq!(tiff_decode(&file, &CAP).expect("decodes").data, pixels);
}

#[test]
fn the_default_rows_per_strip_is_the_whole_image() {
    // p.39: the default is 2^32-1, "effectively infinity". A file with no
    // RowsPerStrip at all is one strip, and a reader that defaulted it to one
    // would read the first row and nothing else.
    let pixels = distinct_rgb(3, 5);
    let file = TiffFile::new(true)
        .tag(long(TAG_IMAGE_WIDTH, 3))
        .tag(long(TAG_IMAGE_LENGTH, 5))
        .tag(shorts(TAG_BITS_PER_SAMPLE, &[8, 8, 8]))
        .tag(short(TAG_COMPRESSION, 1))
        .tag(short(TAG_PHOTOMETRIC, 2))
        .tag(short(TAG_SAMPLES_PER_PIXEL, 3))
        .segments(vec![pixels.clone()], false)
        .build();
    assert_eq!(tiff_decode(&file, &CAP).expect("decodes").data, pixels);
}

/// Tiles, including edge tiles that are stored full size and padded (p.67).
///
/// The image is 20 x 20 with 16 x 16 tiles, so of the four tiles exactly one
/// is whole and three are mostly padding — which is where a decoder that reads
/// an edge tile at the image's stride instead of the tile's produces a
/// diagonal smear rather than a picture.
#[test]
fn a_tiled_image_reassembles_and_the_edge_padding_is_dropped() {
    let (w, h) = (20u32, 20u32);
    let pixels = distinct_rgb(w, h);
    let (tw, th) = (16usize, 16usize);
    let across = (w as usize).div_ceil(tw);
    let down = (h as usize).div_ceil(th);

    let mut tiles = Vec::new();
    for ty in 0..down {
        for tx in 0..across {
            let mut tile = vec![0u8; tw * th * 3];
            for row in 0..th {
                for col in 0..tw {
                    let (x, y) = (tx * tw + col, ty * th + row);
                    if x >= w as usize || y >= h as usize {
                        continue;
                    }
                    let src = (y * w as usize + x) * 3;
                    let dst = (row * tw + col) * 3;
                    tile[dst..dst + 3].copy_from_slice(&pixels[src..src + 3]);
                }
            }
            tiles.push(tile);
        }
    }

    let file = TiffFile::new(true)
        .tag(long(TAG_IMAGE_WIDTH, w))
        .tag(long(TAG_IMAGE_LENGTH, h))
        .tag(shorts(TAG_BITS_PER_SAMPLE, &[8, 8, 8]))
        .tag(short(TAG_COMPRESSION, 1))
        .tag(short(TAG_PHOTOMETRIC, 2))
        .tag(short(TAG_SAMPLES_PER_PIXEL, 3))
        .tag(long(TAG_TILE_WIDTH, tw as u32))
        .tag(long(TAG_TILE_LENGTH, th as u32))
        .segments(tiles, true)
        .build();
    assert_eq!(tiff_decode(&file, &CAP).expect("decodes").data, pixels);
}

#[test]
fn a_tile_geometry_the_specification_forbids_is_refused() {
    let file = TiffFile::new(true)
        .tag(long(TAG_IMAGE_WIDTH, 20))
        .tag(long(TAG_IMAGE_LENGTH, 20))
        .tag(short(TAG_BITS_PER_SAMPLE, 8))
        .tag(short(TAG_COMPRESSION, 1))
        .tag(short(TAG_PHOTOMETRIC, 1))
        .tag(short(TAG_SAMPLES_PER_PIXEL, 1))
        // p.67: both must be a multiple of 16.
        .tag(long(TAG_TILE_WIDTH, 20))
        .tag(long(TAG_TILE_LENGTH, 16))
        .segments(vec![vec![0; 320]], true)
        .build();
    assert_eq!(
        tiff_decode(&file, &CAP).unwrap_err(),
        TiffError::BadTileGeometry {
            width: 20,
            height: 16
        }
    );
}

/// `PlanarConfiguration` 2: every red, then every green, then every blue, each
/// in its own strips (p.38).
#[test]
fn a_planar_image_interleaves_its_three_sets_of_strips() {
    let (w, h) = (4u32, 4u32);
    let pixels = distinct_rgb(w, h);
    let mut planes: Vec<Vec<u8>> = vec![Vec::new(); 3];
    for pixel in pixels.chunks_exact(3) {
        for (index, plane) in planes.iter_mut().enumerate() {
            plane.push(pixel[index]);
        }
    }
    let file = TiffFile::new(true)
        .tag(long(TAG_IMAGE_WIDTH, w))
        .tag(long(TAG_IMAGE_LENGTH, h))
        .tag(shorts(TAG_BITS_PER_SAMPLE, &[8, 8, 8]))
        .tag(short(TAG_COMPRESSION, 1))
        .tag(short(TAG_PHOTOMETRIC, 2))
        .tag(short(TAG_SAMPLES_PER_PIXEL, 3))
        .tag(short(TAG_PLANAR_CONFIGURATION, 2))
        .tag(long(TAG_ROWS_PER_STRIP, h))
        .segments(planes, false)
        .build();
    assert_eq!(tiff_decode(&file, &CAP).expect("decodes").data, pixels);
}

#[test]
fn fewer_segments_than_the_geometry_needs_is_refused() {
    let file = TiffFile::new(true)
        .tag(long(TAG_IMAGE_WIDTH, 4))
        .tag(long(TAG_IMAGE_LENGTH, 8))
        .tag(short(TAG_BITS_PER_SAMPLE, 8))
        .tag(short(TAG_COMPRESSION, 1))
        .tag(short(TAG_PHOTOMETRIC, 1))
        .tag(short(TAG_SAMPLES_PER_PIXEL, 1))
        .tag(long(TAG_ROWS_PER_STRIP, 2))
        // Four strips are needed; two are given.
        .segments(vec![vec![0; 8], vec![0; 8]], false)
        .build();
    assert_eq!(
        tiff_decode(&file, &CAP).unwrap_err(),
        TiffError::InconsistentSegments
    );
}

// ---- the predictor -----------------------------------------------------

#[test]
fn horizontal_differencing_is_undone_at_every_depth_and_both_orders() {
    for little in [true, false] {
        // Eight-bit RGB, three components, so the left neighbour is three
        // samples back rather than one.
        let pixels = distinct_rgb(6, 3);
        let mut coded = pixels.clone();
        for row in coded.chunks_exact_mut(6 * 3) {
            for i in (3..row.len()).rev() {
                row[i] = row[i].wrapping_sub(row[i - 3]);
            }
        }
        let file = TiffFile::new(little)
            .tag(long(TAG_IMAGE_WIDTH, 6))
            .tag(long(TAG_IMAGE_LENGTH, 3))
            .tag(shorts(TAG_BITS_PER_SAMPLE, &[8, 8, 8]))
            .tag(short(TAG_COMPRESSION, 5))
            .tag(short(TAG_PHOTOMETRIC, 2))
            .tag(short(TAG_SAMPLES_PER_PIXEL, 3))
            .tag(short(TAG_PREDICTOR, 2))
            .tag(long(TAG_ROWS_PER_STRIP, 3))
            .segments(vec![encode_lzw(&coded, true, true)], false)
            .build();
        assert_eq!(
            tiff_decode(&file, &CAP).expect("decodes").data,
            pixels,
            "little_endian = {little}"
        );
    }
}

/// The 16-bit predictor differences whole samples in the **file's** byte
/// order, which is the one place a little-endian TIFF and PDF's own
/// `/Predictor 2` disagree.
#[test]
fn the_sixteen_bit_predictor_follows_the_files_byte_order() {
    let values: [u16; 6] = [0x1000, 0x1234, 0x0001, 0xFFFF, 0x8000, 0x0100];
    for little in [true, false] {
        let mut coded: Vec<u16> = values.to_vec();
        for i in (1..coded.len()).rev() {
            coded[i] = coded[i].wrapping_sub(coded[i - 1]);
        }
        let strip: Vec<u8> = coded
            .iter()
            .flat_map(|v| {
                if little {
                    v.to_le_bytes()
                } else {
                    v.to_be_bytes()
                }
            })
            .collect();
        let file = TiffFile::new(little)
            .tag(long(TAG_IMAGE_WIDTH, 6))
            .tag(long(TAG_IMAGE_LENGTH, 1))
            .tag(short(TAG_BITS_PER_SAMPLE, 16))
            .tag(short(TAG_COMPRESSION, 1))
            .tag(short(TAG_PHOTOMETRIC, 1))
            .tag(short(TAG_SAMPLES_PER_PIXEL, 1))
            .tag(short(TAG_PREDICTOR, 2))
            .tag(long(TAG_ROWS_PER_STRIP, 1))
            .segments(vec![strip], false)
            .build();
        assert_eq!(
            tiff_decode(&file, &CAP).expect("decodes").data,
            values
                .iter()
                .flat_map(|v| v.to_be_bytes())
                .collect::<Vec<u8>>(),
            "little_endian = {little}"
        );
    }
}

#[test]
fn a_predictor_this_build_does_not_implement_is_named() {
    let file = TiffFile::new(true)
        .tag(long(TAG_IMAGE_WIDTH, 1))
        .tag(long(TAG_IMAGE_LENGTH, 1))
        .tag(short(TAG_BITS_PER_SAMPLE, 8))
        .tag(short(TAG_COMPRESSION, 1))
        .tag(short(TAG_PHOTOMETRIC, 1))
        .tag(short(TAG_SAMPLES_PER_PIXEL, 1))
        // 3 is the floating-point predictor of Technical Note 3, and these
        // samples are not floating point.
        .tag(short(TAG_PREDICTOR, 3))
        .tag(long(TAG_ROWS_PER_STRIP, 1))
        .segments(vec![vec![0]], false)
        .build();
    assert_eq!(
        tiff_decode(&file, &CAP).unwrap_err(),
        TiffError::UnsupportedPredictor(3)
    );
}

// ---- extra samples -----------------------------------------------------

#[test]
fn an_unassociated_alpha_channel_arrives_as_the_fourth_component() {
    let samples = vec![10u8, 20, 30, 128, 200, 210, 220, 255];
    let file = TiffFile::new(true)
        .tag(long(TAG_IMAGE_WIDTH, 2))
        .tag(long(TAG_IMAGE_LENGTH, 1))
        .tag(shorts(TAG_BITS_PER_SAMPLE, &[8, 8, 8, 8]))
        .tag(short(TAG_COMPRESSION, 1))
        .tag(short(TAG_PHOTOMETRIC, 2))
        .tag(short(TAG_SAMPLES_PER_PIXEL, 4))
        // p.31: 2 is unassociated alpha, which is not premultiplied.
        .tag(short(TAG_EXTRA_SAMPLES, 2))
        .tag(long(TAG_ROWS_PER_STRIP, 1))
        .segments(vec![samples.clone()], false)
        .build();
    let img = tiff_decode(&file, &CAP).expect("decodes");
    assert_eq!(img.colour, TiffColour::Rgba);
    assert!(img.colour.has_alpha());
    assert_eq!(img.data, samples);
}

#[test]
fn associated_alpha_is_divided_back_out_of_the_colour() {
    // p.31: associated alpha is premultiplied. Half-opaque mid grey is stored
    // as (64, 64, 64, 128) and means (128, 128, 128) at half opacity.
    let file = TiffFile::new(true)
        .tag(long(TAG_IMAGE_WIDTH, 1))
        .tag(long(TAG_IMAGE_LENGTH, 1))
        .tag(shorts(TAG_BITS_PER_SAMPLE, &[8, 8, 8, 8]))
        .tag(short(TAG_COMPRESSION, 1))
        .tag(short(TAG_PHOTOMETRIC, 2))
        .tag(short(TAG_SAMPLES_PER_PIXEL, 4))
        .tag(short(TAG_EXTRA_SAMPLES, 1))
        .tag(long(TAG_ROWS_PER_STRIP, 1))
        .segments(vec![vec![64, 64, 64, 128]], false)
        .build();
    let img = tiff_decode(&file, &CAP).expect("decodes");
    assert_eq!(img.data, vec![128, 128, 128, 128]);
}

/// The alpha is divided out once, however the image is cut up: in strips, in
/// tiles, and in planes, of which the alpha's is the last.
#[test]
fn associated_alpha_is_divided_out_once_however_many_segments_there_are() {
    let pixel = |at: usize| {
        let own = [(at * 7 % 200) as u8, 90, 200, [255, 128, 51][at % 3]];
        let stored = own.map(|v| (u16::from(v) * u16::from(own[3]) / 255) as u8);
        [stored[0], stored[1], stored[2], own[3]]
    };
    let file = |width: u32, height: u32| {
        TiffFile::new(true)
            .tag(long(TAG_IMAGE_WIDTH, width))
            .tag(long(TAG_IMAGE_LENGTH, height))
            .tag(shorts(TAG_BITS_PER_SAMPLE, &[8, 8, 8, 8]))
            .tag(short(TAG_COMPRESSION, 1))
            .tag(short(TAG_PHOTOMETRIC, 2))
            .tag(short(TAG_SAMPLES_PER_PIXEL, 4))
            .tag(short(TAG_EXTRA_SAMPLES, 1))
    };
    // One strip of it all, which the others are held to.
    let whole = |width: u32, height: u32| {
        let samples = (0..(width * height) as usize).flat_map(pixel).collect();
        let file = file(width, height).tag(long(TAG_ROWS_PER_STRIP, height));
        let img = tiff_decode(&file.segments(vec![samples], false).build(), &CAP);
        img.expect("decodes").data
    };

    let strips = (0..6).map(|y| (0..4).flat_map(|x| pixel(y * 4 + x)).collect());
    let strips = file(4, 6)
        .tag(long(TAG_ROWS_PER_STRIP, 1))
        .segments(strips.collect(), false)
        .build();
    let planes = (0..4).map(|c| (0..24).map(|at| pixel(at)[c]).collect());
    let planes = file(4, 6)
        .tag(long(TAG_ROWS_PER_STRIP, 6))
        .tag(short(TAG_PLANAR_CONFIGURATION, 2))
        .segments(planes.collect(), false)
        .build();
    let tiles = (0..4).map(|tile| {
        let at = |y: usize, x: usize| (tile / 2 * 16 + y) * 32 + tile % 2 * 16 + x;
        let rows = (0..16).flat_map(|y| (0..16).map(move |x| (y, x)));
        rows.flat_map(|(y, x)| pixel(at(y, x))).collect()
    });
    let tiles = file(32, 32)
        .tag(long(TAG_TILE_WIDTH, 16))
        .tag(long(TAG_TILE_LENGTH, 16))
        .segments(tiles.collect(), true)
        .build();
    for (what, file, expect) in [
        ("strips", strips, whole(4, 6)),
        ("planes", planes, whole(4, 6)),
        ("tiles", tiles, whole(32, 32)),
    ] {
        let img = tiff_decode(&file, &CAP).expect("decodes");
        assert_eq!(img.data, expect, "{what}");
    }
}

// ---- bounds ------------------------------------------------------------

/// Twenty-six bytes of tag data can ask for 2^62 samples, which is what makes
/// the cap something other than decoration.
#[test]
fn an_image_past_the_sample_cap_is_refused_before_it_allocates() {
    let file = image(
        Simple {
            little: true,
            width: u32::MAX,
            height: u32::MAX,
            depth: 8,
            samples: 3,
            photometric: 2,
            compression: 1,
        },
        vec![0; 4],
    );
    match tiff_decode(&file, &Limits::new(usize::MAX)) {
        Err(TiffError::TooManySamples { samples, max }) => {
            assert_eq!(max, MAX_TIFF_SAMPLES);
            assert!(samples > MAX_TIFF_SAMPLES);
        }
        other => panic!("expected a sample-cap refusal, got {other:?}"),
    }
}

/// **The cap is charged on what the decode reads, not only on what it
/// writes** — which is what the `tiff` fuzz target timed out proving.
///
/// An image 63 239 by 4 whose `SamplesPerPixel` is 65 530 produces a
/// one-megabyte RGBA raster, inside every cap in this module, by reading
/// **16.6 billion** samples to get it: `segment_samples` reads every declared
/// sample of every pixel and keeps only the three the photometric names.
/// `SamplesPerPixel` is a `SHORT`, so the file buys that multiplier in two
/// bytes. `an_image_past_the_sample_cap_is_refused_before_it_allocates`
/// cannot see it — its `samples` is 3, and its refusal comes from the
/// dimensions.
#[test]
fn an_image_whose_declared_samples_dwarf_its_output_is_refused_before_it_reads_them() {
    let file = image(
        Simple {
            little: true,
            width: 63_239,
            height: 4,
            depth: 1,
            samples: 65_530,
            photometric: 2,
            compression: 1,
        },
        vec![0; 4],
    );
    match tiff_decode(&file, &Limits::new(1 << 22)) {
        Err(TiffError::TooManySamples { samples, max }) => {
            assert_eq!(max, MAX_TIFF_SAMPLES);
            assert!(samples > MAX_TIFF_SAMPLES, "{samples} against {max}");
        }
        other => panic!("expected a sample-cap refusal, got {other:?}"),
    }
}

/// The seed itself, at the bounds the target was running.
///
/// `fuzz/corpus/tiff/samples-per-pixel-past-any-ink-set` is the input
/// libFuzzer built, control byte and all. Before the cap was charged on the
/// read, this decode took **45 seconds** in a debug build and returned a
/// picture; the assertion is that it now answers at all, and the wall clock
/// is not asserted on because a test that fails on a slow machine is a
/// different kind of defect.
#[test]
fn the_seed_that_found_the_unread_sample_multiplier_is_refused() {
    let data: &[u8] = include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../fuzz/corpus/tiff/samples-per-pixel-past-any-ink-set"
    ));
    let (control, body) = data.split_at(data.len().min(1));
    let knobs = control.first().copied().unwrap_or(0);
    assert_eq!(
        knobs & 3,
        3,
        "the seed's own control byte picks this ceiling"
    );
    let limits = Limits::new(1 << 22);

    let scan = tiff_scan(body).expect_err("the scan refuses it");
    match scan {
        TiffError::TooManySamples { samples, max } => {
            assert_eq!(max, MAX_TIFF_SAMPLES);
            assert!(samples > MAX_TIFF_SAMPLES, "{samples} against {max}");
        }
        other => panic!("expected a sample-cap refusal, got {other:?}"),
    }
    assert!(
        tiff_decode(body, &limits).is_err(),
        "and the decode refuses it too"
    );
}

#[test]
fn a_raster_past_the_callers_own_ceiling_is_refused_under_the_callers_number() {
    let file = image(
        Simple {
            little: true,
            width: 64,
            height: 64,
            depth: 8,
            samples: 3,
            photometric: 2,
            compression: 1,
        },
        vec![0; 64 * 64 * 3],
    );
    match tiff_decode(&file, &Limits::new(1)) {
        Err(TiffError::ExceedsOutputLimit { bytes, limit }) => {
            assert_eq!(limit, 1);
            assert_eq!(bytes, 64 * 64 * 3);
        }
        other => panic!("expected the caller's ceiling, got {other:?}"),
    }
}

#[test]
fn a_strip_that_is_not_inside_the_file_leaves_its_rows_blank() {
    let mut file = image(
        Simple {
            little: true,
            width: 4,
            height: 2,
            depth: 8,
            samples: 1,
            photometric: 1,
            compression: 1,
        },
        vec![1, 2, 3, 4, 5, 6, 7, 8],
    );
    // Point the (single, inline) strip offset past the end of the file.
    let entries = u16::from_le_bytes([file[8], file[9]]) as usize;
    for index in 0..entries {
        let at = 10 + index * 12;
        if u16::from_le_bytes([file[at], file[at + 1]]) == TAG_STRIP_OFFSETS {
            file[at + 8..at + 12].copy_from_slice(&0xFFFF_0000u32.to_le_bytes());
        }
    }
    let img = tiff_decode(&file, &CAP).expect("the directory is still readable");
    assert_eq!(img.data, vec![0; 8]);
    assert!(!img.complete, "a strip that is not there is not complete");
    assert!(img.warnings.contains(&Warning::TiffSegmentUndecodable));
}

// ---- every warning this module can emit, reached ------------------------
//
// Seven variants were added to the closed `Warning` set for TIFF, and a
// variant nothing can reach is a claim rather than a check -- `jpx`'s refusal
// suite is this repository's form for saying so. Four of the seven are asserted
// where the behaviour they describe is: `TiffOldStyleLzw` in
// `an_old_style_lzw_strip_is_detected_and_reported`, `TiffColorMapIsEightBit`
// in `a_color_map_written_at_eight_bits_is_read_as_one`, `TiffDirectoryCycle`
// in `a_directory_chain_that_cycles_is_cut_and_reported` and
// `TiffSegmentUndecodable` immediately above. These are the other three.

/// `SamplesPerPixel` smaller than the photometric needs: an RGB image that
/// says it has one sample.
///
/// The photometric wins, because it is the stronger claim -- it decides how
/// many arrays a `ColorMap` has and what a strip holds -- and a reader that
/// believed the count would read every third byte and produce a picture rather
/// than a refusal.
#[test]
fn a_samples_per_pixel_below_the_photometric_is_corrected_and_reported() {
    let pixels = distinct_rgb(3, 2);
    let file = TiffFile::new(true)
        .tag(long(TAG_IMAGE_WIDTH, 3))
        .tag(long(TAG_IMAGE_LENGTH, 2))
        .tag(short(TAG_BITS_PER_SAMPLE, 8))
        .tag(short(TAG_COMPRESSION, 1))
        .tag(short(TAG_PHOTOMETRIC, 2))
        .tag(short(TAG_SAMPLES_PER_PIXEL, 1))
        .tag(long(TAG_ROWS_PER_STRIP, 2))
        .segments(vec![pixels.clone()], false)
        .build();

    let scan = tiff_scan(&file).expect("scans");
    assert_eq!(scan.samples_per_pixel, 3);
    assert!(scan.warnings.contains(&Warning::TiffSamplesPerPixelWrong));
    assert_eq!(scan.decode(&CAP).expect("decodes").data, pixels);
}

/// `FillOrder` 2 on a byte-oriented coding, which is not what p.32 is about.
///
/// Reversing the bits of a DEFLATE strip would destroy it, so the tag is
/// reported and ignored -- and the picture is the one the file holds, which is
/// the half of this that a warning alone would not say.
#[test]
fn fill_order_two_on_a_byte_stream_is_reported_and_ignored() {
    let pixels = distinct_rgb(4, 2);
    let file = TiffFile::new(true)
        .tag(long(TAG_IMAGE_WIDTH, 4))
        .tag(long(TAG_IMAGE_LENGTH, 2))
        .tag(shorts(TAG_BITS_PER_SAMPLE, &[8, 8, 8]))
        .tag(short(TAG_COMPRESSION, 8))
        .tag(short(TAG_PHOTOMETRIC, 2))
        .tag(short(TAG_SAMPLES_PER_PIXEL, 3))
        .tag(short(TAG_FILL_ORDER, 2))
        .tag(long(TAG_ROWS_PER_STRIP, 2))
        .segments(vec![crate::zlib_compress(&pixels)], false)
        .build();
    let img = tiff_decode(&file, &CAP).expect("decodes");
    assert!(img.warnings.contains(&Warning::TiffFillOrderIgnored));
    assert_eq!(img.data, pixels, "the strip was not reversed");
}

/// `FillOrder` 2 on a **bit** stream, which is what p.32 *is* about: the bits
/// of every byte are reversed before the coding sees them.
#[test]
fn fill_order_two_on_a_bit_stream_is_honoured() {
    let file = TiffFile::new(true)
        .tag(long(TAG_IMAGE_WIDTH, 8))
        .tag(long(TAG_IMAGE_LENGTH, 1))
        .tag(short(TAG_BITS_PER_SAMPLE, 1))
        .tag(short(TAG_COMPRESSION, 1))
        .tag(short(TAG_PHOTOMETRIC, 1))
        .tag(short(TAG_SAMPLES_PER_PIXEL, 1))
        .tag(short(TAG_FILL_ORDER, 2))
        .tag(long(TAG_ROWS_PER_STRIP, 1))
        .segments(vec![vec![0b0000_0111]], false)
        .build();
    let img = tiff_decode(&file, &CAP).expect("decodes");
    assert!(!img.warnings.contains(&Warning::TiffFillOrderIgnored));
    // 0b0000_0111 reversed is 0b1110_0000.
    assert_eq!(img.data, vec![255, 255, 255, 0, 0, 0, 0, 0]);
}

/// A second image file directory: the first is the image and the rest are
/// reported and not read.
#[test]
fn a_file_with_a_second_directory_reads_the_first_and_says_so() {
    let mut file = TiffFile::new(true)
        .tag(long(TAG_IMAGE_WIDTH, 2))
        .tag(long(TAG_IMAGE_LENGTH, 1))
        .tag(short(TAG_BITS_PER_SAMPLE, 8))
        .tag(short(TAG_COMPRESSION, 1))
        .tag(short(TAG_PHOTOMETRIC, 1))
        .tag(short(TAG_SAMPLES_PER_PIXEL, 1))
        .tag(long(TAG_ROWS_PER_STRIP, 1))
        .segments(vec![vec![5, 6]], false)
        .build();

    // The next-IFD pointer sits after the entry array; point it at a second,
    // empty directory appended to the file.
    let entries = usize::from(u16::from_le_bytes([file[8], file[9]]));
    let next_at = 8 + 2 + 12 * entries;
    let second = file.len() as u32;
    file[next_at..next_at + 4].copy_from_slice(&second.to_le_bytes());
    // Zero entries, and no directory after it.
    file.extend_from_slice(&[0, 0, 0, 0, 0, 0]);

    let scan = tiff_scan(&file).expect("scans");
    assert_eq!(scan.pages, 2);
    assert!(scan.warnings.contains(&Warning::TiffExtraPagesIgnored));
    assert_eq!(scan.decode(&CAP).expect("decodes").data, vec![5, 6]);
}

#[test]
fn a_truncated_strip_keeps_the_rows_that_arrived() {
    let pixels = distinct_rgb(4, 4);
    let mut short = pixels.clone();
    short.truncate(4 * 3 * 2);
    let file = image(
        Simple {
            little: true,
            width: 4,
            height: 4,
            depth: 8,
            samples: 3,
            photometric: 2,
            compression: 1,
        },
        short,
    );
    let img = tiff_decode(&file, &CAP).expect("decodes");
    assert!(!img.complete);
    assert_eq!(&img.data[..24], &pixels[..24]);
    assert_eq!(&img.data[24..], &vec![0u8; 24][..]);
}

// ---- hostile input, on stable ------------------------------------------

/// A hand-rolled xorshift, so the sweep is identical everywhere (ruling 4).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
}

/// The fixtures above, damaged deterministically, decoded, and required only
/// not to panic.
///
/// `crates/tinker-pdf/tests/hostile_input.rs` is this idea for whole
/// documents and it is where the reasoning is written down: `fuzz/` covers the
/// same entry points far more deeply and needs a nightly toolchain, so nobody
/// runs it by accident, and ruling 1 would be enforced by review alone between
/// releases. This is the TIFF-shaped version, close to the builders so a
/// mutation lands on a field rather than on a wrapper.
///
/// The damage is aimed where a TIFF is trusting: a directory entry's count and
/// offset, a strip's offset, and the length prefixes each of those indexes
/// with. A flipped byte in the entry array is worth a hundred flipped bytes in
/// a strip, because a strip that decodes to nonsense is *allowed* to.
#[test]
fn mutated_fixtures_never_panic() {
    let pixels = distinct_rgb(8, 4);
    let rows = fax_rows();
    let originals: Vec<Vec<u8>> = vec![
        image(
            Simple {
                little: true,
                width: 8,
                height: 4,
                depth: 8,
                samples: 3,
                photometric: 2,
                compression: 1,
            },
            pixels.clone(),
        ),
        image(
            Simple {
                little: false,
                width: 8,
                height: 4,
                depth: 8,
                samples: 3,
                photometric: 2,
                compression: 5,
            },
            encode_lzw(&pixels, true, true),
        ),
        image(
            Simple {
                little: true,
                width: 8,
                height: 4,
                depth: 8,
                samples: 3,
                photometric: 2,
                compression: 5,
            },
            encode_lzw(&pixels, false, false),
        ),
        image(
            Simple {
                little: true,
                width: 8,
                height: 4,
                depth: 8,
                samples: 3,
                photometric: 2,
                compression: 32773,
            },
            encode_packbits(&pixels),
        ),
        image(
            Simple {
                little: false,
                width: 8,
                height: 4,
                depth: 8,
                samples: 3,
                photometric: 2,
                compression: 8,
            },
            crate::zlib_compress(&pixels),
        ),
        TiffFile::new(true)
            .tag(long(TAG_IMAGE_WIDTH, 16))
            .tag(long(TAG_IMAGE_LENGTH, rows.len() as u32))
            .tag(short(TAG_BITS_PER_SAMPLE, 1))
            .tag(short(TAG_COMPRESSION, 4))
            .tag(short(TAG_PHOTOMETRIC, 0))
            .tag(short(TAG_SAMPLES_PER_PIXEL, 1))
            .tag(long(TAG_ROWS_PER_STRIP, rows.len() as u32))
            .segments(vec![encode_ccitt(&rows, Fax::G4)], false)
            .build(),
    ];

    let mut rng = Rng(0x5DEE_CE66_D1CE_B00D);
    for original in &originals {
        for round in 0..400u32 {
            let mut bytes = original.clone();
            match round % 4 {
                // A byte anywhere.
                0 => {
                    let at = (rng.next() as usize) % bytes.len();
                    bytes[at] ^= (rng.next() & 0xFF) as u8;
                }
                // A byte inside the entry array, where every length and every
                // offset lives.
                1 => {
                    let entries = usize::from(u16::from_le_bytes([bytes[8], bytes[9]]))
                        .min(usize::from(u16::from_be_bytes([bytes[8], bytes[9]])));
                    let span = (2 + entries * 12).min(bytes.len() - 8);
                    let at = 8 + (rng.next() as usize) % span.max(1);
                    bytes[at] ^= (rng.next() & 0xFF) as u8;
                }
                // Truncation, which is what a half-copied file looks like.
                2 => {
                    let keep = (rng.next() as usize) % bytes.len();
                    bytes.truncate(keep);
                }
                // A four-byte word set to something enormous, which is how an
                // offset or a dimension attacks an allocation.
                _ => {
                    let at = ((rng.next() as usize) % bytes.len().saturating_sub(4).max(1)) & !3;
                    if at + 4 <= bytes.len() {
                        bytes[at..at + 4].copy_from_slice(&0xFFFF_FFF0u32.to_le_bytes());
                    }
                }
            }
            // Only that it did not panic and did not allocate the world. A
            // mutated file that decodes is not required to be *right*.
            if let Ok(image) = tiff_decode(&bytes, &Limits::new(1 << 20)) {
                assert!(image.data.len() <= 1 << 20);
            }
            let _ = tiff_decode(&bytes, &Limits::new(1));
        }
    }
}

// ---- the fuzz corpus ---------------------------------------------------

/// Writes twelve of the seeds `fuzz/corpus/tiff/` carries, so the seeds and the
/// fixtures here cannot drift apart.
///
/// Run with `--ignored` when a fixture changes; the corpus is committed, and a
/// run that rewrites it is a diff to look at rather than to apply blindly.
///
/// Each seed is the target's **control byte** and then a file, because the
/// first byte is what picks the output ceiling. One of them carries a
/// control byte of zero — a ceiling of one byte — since that is the only value
/// from which `ExceedsOutputLimit` fires on an otherwise perfectly good file.
///
/// **One is not written here and must not be deleted by a run of this
/// test.** `samples-per-pixel-past-any-ink-set` is the input libFuzzer built
/// on 20 September 2026, kept byte for byte because a generated input is
/// evidence about what the mutator reached and a transcription of it is not.
/// `the_seed_that_found_the_unread_sample_multiplier_is_refused` reads it, and
/// what it found is the multiplier that test names: a sample cap charged on
/// the output raster while the decode read `SamplesPerPixel` samples per
/// pixel.
#[test]
#[ignore = "writes into fuzz/corpus/tiff, which is committed"]
fn write_the_fuzz_seeds() {
    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/corpus/tiff");

    let pixels = distinct_rgb(8, 4);
    let rows = fax_rows();
    let map: Vec<u16> = (0..12u16).map(|v| v * 5000).collect();

    let strip_lzw = image(
        Simple {
            little: true,
            width: 8,
            height: 4,
            depth: 8,
            samples: 3,
            photometric: 2,
            compression: 5,
        },
        encode_lzw(&pixels, true, true),
    );
    let old_lzw = image(
        Simple {
            little: false,
            width: 8,
            height: 4,
            depth: 8,
            samples: 3,
            photometric: 2,
            compression: 5,
        },
        encode_lzw(&pixels, false, false),
    );
    let g4 = TiffFile::new(false)
        .tag(long(TAG_IMAGE_WIDTH, 16))
        .tag(long(TAG_IMAGE_LENGTH, rows.len() as u32))
        .tag(short(TAG_BITS_PER_SAMPLE, 1))
        .tag(short(TAG_COMPRESSION, 4))
        .tag(short(TAG_PHOTOMETRIC, 0))
        .tag(short(TAG_SAMPLES_PER_PIXEL, 1))
        .tag(long(TAG_ROWS_PER_STRIP, rows.len() as u32))
        .segments(vec![encode_ccitt(&rows, Fax::G4)], false)
        .build();
    let palette = TiffFile::new(true)
        .tag(long(TAG_IMAGE_WIDTH, 4))
        .tag(long(TAG_IMAGE_LENGTH, 2))
        .tag(short(TAG_BITS_PER_SAMPLE, 2))
        .tag(short(TAG_COMPRESSION, 32773))
        .tag(short(TAG_PHOTOMETRIC, 3))
        .tag(short(TAG_SAMPLES_PER_PIXEL, 1))
        .tag(long(TAG_ROWS_PER_STRIP, 2))
        .tag(shorts(TAG_COLOR_MAP, &map))
        .segments(
            vec![encode_packbits(&[0b00_01_10_11, 0b11_10_01_00])],
            false,
        )
        .build();
    let tiled = {
        let tile = vec![0x7Fu8; 16 * 16];
        TiffFile::new(true)
            .tag(long(TAG_IMAGE_WIDTH, 16))
            .tag(long(TAG_IMAGE_LENGTH, 16))
            .tag(short(TAG_BITS_PER_SAMPLE, 8))
            .tag(short(TAG_COMPRESSION, 1))
            .tag(short(TAG_PHOTOMETRIC, 1))
            .tag(short(TAG_SAMPLES_PER_PIXEL, 1))
            .tag(long(TAG_TILE_WIDTH, 16))
            .tag(long(TAG_TILE_LENGTH, 16))
            .segments(vec![tile], true)
            .build()
    };

    let coloured = |width, compression| Simple {
        little: true,
        width,
        height: 9,
        depth: 8,
        samples: 3,
        photometric: 6,
        compression,
    };
    let frame = |width| flat_frame((width, 9), 3, |bx, by, c| (60 * c + 9 * bx + by) as u8);
    let jpeg = image(coloured(20, 7), whole_jpeg(&[], &frame(24)));
    let old_jpeg = old_style(coloured(12, 6), &whole_jpeg(&[], &frame(12)), |at| {
        vec![short(512, 1), long(513, at)]
    });

    // Four data units of 2 by 2, two planes of chrominance beside a luminance's,
    // and the codes of `L*a*b*` in four bits.
    let unit = |at: u8| [40 + at, 90, 200 - at, 30, 100 + 9 * at, 160 - 7 * at];
    let units = encode_lzw(&(0..4).flat_map(unit).collect::<Vec<u8>>(), true, true);
    let units = three(8, (4, 4), 6, vec![short(TAG_COMPRESSION, 5)])
        .tag(reference([15, 235, 128, 240, 128, 240]))
        .segments(vec![units], false)
        .build();
    let planes = vec![
        (0..16).map(|at| at * 15).collect(),
        vec![90; 4],
        vec![170; 4],
    ];
    let planes = three(8, (4, 4), 6, vec![short(TAG_PLANAR_CONFIGURATION, 2)])
        .segments(planes, false)
        .build();
    let lab = three(4, (2, 1), 8, vec![shorts(TAG_SAMPLE_FORMAT, &[1, 2, 2])])
        .segments(vec![vec![0xA7, 0x8F, 0x10]], false)
        .build();
    let inks = Tag {
        tag: 333,
        kind: 2,
        values: Values::Bytes(b"Cyan\0Black\0Orange\0".to_vec()),
    };
    let inks = vec![
        short(TAG_INK_SET, 2),
        inks,
        shorts(336, &[20, 220]),
        short(338, 2),
    ];
    let inks = separated(8, 4, (0..16).map(|at| at * 16).collect(), inks);
    // Codes of sixteen bits on either side of a black and a white.
    let video: Vec<u8> = (0..24u16)
        .flat_map(|at| (at * 2_800).to_be_bytes())
        .collect();
    let video = three(16, (4, 2), 2, vec![between([4112, 60_395])])
        .segments(vec![video], false)
        .build();

    for (name, bytes) in [
        ("ycbcr-data-units", [&[0x03u8][..], &units].concat()),
        ("ycbcr-planes", [&[0x03][..], &planes].concat()),
        ("cielab4", [&[0x03][..], &lab].concat()),
        ("inks-dot-range", [&[0x03][..], &inks].concat()),
        ("rgb16-reference", [&[0x03][..], &video].concat()),
        ("jpeg-strip", [&[0x03u8][..], &jpeg].concat()),
        ("jpeg-interchange-stream", [&[0x03][..], &old_jpeg].concat()),
        ("lzw-rgb-strip", [&[0x03u8][..], &strip_lzw].concat()),
        ("lzw-old-style-mm", [&[0x03][..], &old_lzw].concat()),
        ("g4-bilevel", [&[0x03][..], &g4].concat()),
        ("palette-packbits", [&[0x03][..], &palette].concat()),
        ("tiled-grey", [&[0x03][..], &tiled].concat()),
        // The same file against a one-byte ceiling.
        ("lzw-rgb-strip-tight", [&[0x00][..], &strip_lzw].concat()),
    ] {
        std::fs::write(base.join(name), bytes).expect("the corpus directory exists");
    }
}
