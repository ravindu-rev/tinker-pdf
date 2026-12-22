//! The frames this encoder writes, read back by T.81's text rather than by
//! the decoder beside it: the segments of a datastream, the symbols each scan
//! codes, and the coefficients they stand for, with K.2's procedure worked
//! through over those symbols.
//!
//! The reader takes a scan a bit at a time from the tables the stream itself
//! defines, so what it counts is what was coded. The decoder's part is the
//! samples: a frame coded another way has to decode to the baseline frame's,
//! every one.

use super::optimise;
use super::{
    jpeg_encode, JpegHuffman, JpegOptions, JpegQuantisation, JpegSampling, JpegSource,
    JpegSourceColour,
};
use crate::jpeg::decode;
use std::collections::HashMap;

/// A Huffman table as a DHT segment defines it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Table {
    bits: [u8; 16],
    values: Vec<u8>,
}

impl Table {
    /// Annex C.2's code words: length and code to value.
    fn codes(&self) -> HashMap<(u32, u32), u8> {
        let mut codes = HashMap::new();
        let mut values = self.values.iter();
        let mut code = 0u32;
        for (length, &count) in (1u32..).zip(&self.bits) {
            for _ in 0..count {
                let value = values.next().expect("a value for every code");
                assert!(code + 1 < 1 << length, "a code of all ones, or too many");
                codes.insert((length, code), *value);
                code += 1;
            }
            code <<= 1;
        }
        assert!(values.next().is_none(), "a code for every value");
        codes
    }
}

/// One scan: its header, the tables in force when it starts, and its
/// entropy-coded data, unstuffed and cut at the RSTm markers.
struct Scan {
    /// Each component's place in the frame, and its two table destinations.
    parts: Vec<(usize, usize, usize)>,
    band: (usize, usize),
    approximation: (u32, u32),
    dc: Vec<Option<Table>>,
    ac: Vec<Option<Table>>,
    intervals: Vec<Vec<u8>>,
}

/// A datastream's frame and scans.
struct Stream {
    frame: u8,
    size: (usize, usize),
    /// Each component's `H` and `V`.
    sampling: Vec<(usize, usize)>,
    restart_interval: usize,
    scans: Vec<Scan>,
}

fn parse(bytes: &[u8]) -> Stream {
    let mut stream = Stream {
        frame: 0,
        size: (0, 0),
        sampling: Vec::new(),
        restart_interval: 0,
        scans: Vec::new(),
    };
    let mut ids = Vec::new();
    let mut tables = [vec![None; 4], vec![None; 4]];
    assert_eq!(bytes[..2], [0xFF, 0xD8]);
    let mut at = 2;
    loop {
        assert_eq!(bytes[at], 0xFF, "a marker at {at}");
        let code = bytes[at + 1];
        if code == 0xD9 {
            assert_eq!(at + 2, bytes.len(), "nothing follows EOI");
            return stream;
        }
        let length = usize::from(bytes[at + 2]) << 8 | usize::from(bytes[at + 3]);
        let body = &bytes[at + 4..at + 2 + length];
        at += 2 + length;
        let pair = |i: usize| usize::from(body[i]) << 8 | usize::from(body[i + 1]);
        match code {
            0xC0 | 0xC2 => {
                stream.frame = code;
                assert_eq!(body[0], 8);
                stream.size = (pair(3), pair(1));
                for part in body[6..].chunks(3) {
                    ids.push(part[0]);
                    let (h, v) = (part[1] >> 4, part[1] & 15);
                    stream.sampling.push((usize::from(h), usize::from(v)));
                }
            }
            0xC4 => {
                let mut bits = [0u8; 16];
                bits.copy_from_slice(&body[1..17]);
                let table = Table {
                    bits,
                    values: body[17..].to_vec(),
                };
                tables[usize::from(body[0] >> 4)][usize::from(body[0] & 15)] = Some(table);
            }
            0xDD => stream.restart_interval = pair(0),
            0xDA => {
                let count = usize::from(body[0]);
                let parts = body[1..1 + 2 * count].chunks(2).map(|part| {
                    let place = ids.iter().position(|&id| id == part[0]);
                    (
                        place.expect("a component of the frame"),
                        usize::from(part[1] >> 4),
                        usize::from(part[1] & 15),
                    )
                });
                let last = &body[1 + 2 * count..];
                let mut scan = Scan {
                    parts: parts.collect(),
                    band: (usize::from(last[0]), usize::from(last[1])),
                    approximation: (u32::from(last[2] >> 4), u32::from(last[2] & 15)),
                    dc: tables[0].clone(),
                    ac: tables[1].clone(),
                    intervals: vec![Vec::new()],
                };
                loop {
                    match (bytes[at], bytes[at + 1]) {
                        (0xFF, 0x00) => {
                            scan.intervals.last_mut().unwrap().push(0xFF);
                            at += 2;
                        }
                        (0xFF, rst @ 0xD0..=0xD7) => {
                            assert_eq!(usize::from(rst - 0xD0), (scan.intervals.len() - 1) % 8);
                            scan.intervals.push(Vec::new());
                            at += 2;
                        }
                        (0xFF, _) => break,
                        (byte, _) => {
                            scan.intervals.last_mut().unwrap().push(byte);
                            at += 1;
                        }
                    }
                }
                stream.scans.push(scan);
            }
            _ => {}
        }
    }
}

/// One interval's bits, from its first.
struct Bits<'a> {
    data: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    fn bit(&mut self) -> u32 {
        let byte = self.data[self.at / 8];
        self.at += 1;
        u32::from(byte >> ((8 - self.at % 8) % 8)) & 1
    }

    /// RECEIVE and EXTEND (Figures F.17 and F.12).
    fn signed(&mut self, size: u32) -> i32 {
        let value = (0..size).fold(0i32, |value, _| (value << 1) | self.bit() as i32);
        if size != 0 && value < 1 << (size - 1) {
            value - (1 << size) + 1
        } else {
            value
        }
    }

    /// Figure F.16's DECODE, a bit at a time.
    fn symbol(&mut self, codes: &HashMap<(u32, u32), u8>) -> u8 {
        let mut code = 0;
        for length in 1..=16 {
            code = (code << 1) | self.bit();
            if let Some(&value) = codes.get(&(length, code)) {
                return value;
            }
        }
        panic!("no code of the table is {code:016b}");
    }

    /// Only the padding of B.1.1.5's NOTE 1 is left: under a byte of ones.
    fn done(mut self) {
        assert!(self.data.len() * 8 - self.at < 8, "coded data left over");
        while self.at < self.data.len() * 8 {
            assert_eq!(self.bit(), 1, "the segment is padded with ones");
        }
    }
}

/// How often each table of a scan is asked for each symbol: `[dc, ac]`, by
/// destination.
type Counts = [Vec<[u64; 256]>; 2];

/// The coefficients of a frame in zig-zag order, a block at a time: by
/// component, over the blocks its MCUs hold.
struct Coefficients {
    /// Blocks across and down.
    grid: Vec<(usize, usize)>,
    blocks: Vec<Vec<[i32; 64]>>,
}

impl Coefficients {
    fn new(stream: &Stream) -> Coefficients {
        let (across, down) = mcus(stream);
        let grid: Vec<(usize, usize)> = stream
            .sampling
            .iter()
            .map(|&(h, v)| (across * h, down * v))
            .collect();
        let blocks = grid.iter().map(|&(x, y)| vec![[0; 64]; x * y]).collect();
        Coefficients { grid, blocks }
    }
}

fn largest(stream: &Stream) -> (usize, usize) {
    let h = stream.sampling.iter().map(|s| s.0).max().unwrap();
    let v = stream.sampling.iter().map(|s| s.1).max().unwrap();
    (h, v)
}

fn mcus(stream: &Stream) -> (usize, usize) {
    let (h, v) = largest(stream);
    (stream.size.0.div_ceil(8 * h), stream.size.1.div_ceil(8 * v))
}

/// The data units of a scan, in the order it codes them, an MCU at a time
/// (A.2): the component, and the block's place in it.
fn units(stream: &Stream, scan: &Scan) -> Vec<Vec<(usize, usize)>> {
    let (across, down) = mcus(stream);
    let mut units = Vec::new();
    if let [(part, ..)] = scan.parts[..] {
        // A.2.2: the component's own blocks and no others.
        let (h, v) = stream.sampling[part];
        let (most_h, most_v) = largest(stream);
        let wide = (stream.size.0 * h).div_ceil(most_h).div_ceil(8);
        let high = (stream.size.1 * v).div_ceil(most_v).div_ceil(8);
        for by in 0..high {
            units.extend((0..wide).map(|bx| vec![(part, by * across * h + bx)]));
        }
        return units;
    }
    for my in 0..down {
        for mx in 0..across {
            let mut unit = Vec::new();
            for &(part, ..) in &scan.parts {
                let (h, v) = stream.sampling[part];
                for by in 0..v {
                    let row = (my * v + by) * across * h + mx * h;
                    unit.extend((0..h).map(|bx| (part, row + bx)));
                }
            }
            units.push(unit);
        }
    }
    units
}

/// Reads one scan into `held`, and counts what it asks of its tables.
fn read(stream: &Stream, scan: &Scan, held: &mut Coefficients) -> Counts {
    let mut counts: Counts = [vec![[0; 256]; 4], vec![[0; 256]; 4]];
    let codes = |tables: &[Option<Table>]| -> Vec<HashMap<(u32, u32), u8>> {
        tables
            .iter()
            .map(|table| table.as_ref().map_or_else(HashMap::new, Table::codes))
            .collect()
    };
    let (dc, ac) = (codes(&scan.dc), codes(&scan.ac));
    let units = units(stream, scan);
    let every = match stream.restart_interval {
        0 => units.len(),
        every => every,
    };
    let intervals = units.chunks(every);
    assert_eq!(
        intervals.len(),
        scan.intervals.len(),
        "a segment an interval"
    );
    for (units, data) in intervals.zip(&scan.intervals) {
        let mut bits = Bits { data, at: 0 };
        let mut predictors = [0i32; 4];
        for &(part, place) in units.iter().flatten() {
            let &(_, td, ta) = scan
                .parts
                .iter()
                .find(|&&(at, ..)| at == part)
                .expect("a part of the scan");
            let block = &mut held.blocks[part][place];
            // F.2.2.1 and F.2.2.2.
            let size = bits.symbol(&dc[td]);
            counts[0][td][usize::from(size)] += 1;
            predictors[part] += bits.signed(u32::from(size));
            block[0] = predictors[part];
            let mut k = 1;
            while k < 64 {
                let symbol = bits.symbol(&ac[ta]);
                counts[1][ta][usize::from(symbol)] += 1;
                match (usize::from(symbol >> 4), u32::from(symbol & 15)) {
                    (15, 0) => k += 16,
                    (0, 0) => break,
                    (run, size) => {
                        k += run;
                        block[k] = bits.signed(size);
                        k += 1;
                    }
                }
            }
            assert!(k <= 64, "a run past the block's end");
        }
        bits.done();
    }
    counts
}

/// Figure K.1's code sizes, over whole branches of the code tree rather than
/// chained vectors: the bits of each of the 257 entries.
fn k_1(counts: &[u64; 256]) -> [usize; 257] {
    // A branch: its frequency, the entry it goes by, and its symbols.
    let mut branches: Vec<(u64, usize, Vec<usize>)> = counts
        .iter()
        .enumerate()
        .filter(|(_, &count)| count != 0)
        .map(|(value, &count)| (count, value, vec![value]))
        .collect();
    branches.push((1, 256, vec![256]));
    let mut length = [0usize; 257];
    while branches.len() > 1 {
        // The rarest last, and the largest entry last of those as rare.
        branches.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        let (first, entry, mut symbols) = branches.pop().unwrap();
        let (second, _, others) = branches.pop().unwrap();
        symbols.extend(others);
        for &symbol in &symbols {
            length[symbol] += 1;
        }
        branches.push((first + second, entry, symbols));
    }
    length
}

/// K.2's procedure as its text gives it.
fn k_2(counts: &[u64; 256]) -> Table {
    let length = k_1(counts);
    let mut lengths: Vec<usize> = length.iter().copied().filter(|&l| l != 0).collect();
    lengths.sort_unstable();
    while lengths.last().is_some_and(|&longest| longest > 16) {
        // "The symbols are removed from this length category two at a time.
        // The prefix for the pair (which is one bit shorter) is allocated to
        // one of the pair; then (skipping the BITS entry for that prefix
        // length) a code word from the next shortest non-zero BITS entry is
        // converted into a prefix for two code words one bit longer."
        let longest = lengths.pop().unwrap();
        assert_eq!(lengths.pop(), Some(longest), "the longest come in pairs");
        let at = lengths.iter().rposition(|&l| l < longest - 1).unwrap();
        let shorter = lengths.remove(at);
        lengths.extend([longest - 1, shorter + 1, shorter + 1]);
        lengths.sort_unstable();
    }
    // "The last step removes the reserved code point from the code length
    // count."
    lengths.pop();

    let mut bits = [0u8; 16];
    for length in lengths {
        bits[length - 1] += 1;
    }
    let mut values: Vec<u8> = (0..=255).filter(|&v| length[usize::from(v)] != 0).collect();
    values.sort_by_key(|&value| (length[usize::from(value)], value));
    Table { bits, values }
}

/// A xorshift generator: the same numbers on every target.
struct Noise(u32);

impl Noise {
    fn below(&mut self, n: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 % n
    }
}

/// A raster to encode, and what to call it.
struct Picture {
    label: &'static str,
    size: (u32, u32),
    colour: JpegSourceColour,
    data: Vec<u8>,
}

impl Picture {
    fn encode(&self, options: &JpegOptions) -> Vec<u8> {
        let source = JpegSource {
            width: self.size.0,
            height: self.size.1,
            colour: self.colour,
            stride: self.size.0 as usize * usize::from(self.colour.components()),
            data: &self.data,
        };
        jpeg_encode(&source, options).expect(self.label)
    }
}

/// Rasters of either colour, at sizes that fill their MCUs and that do not:
/// flat, smooth, smooth with edges, and noise.
fn pictures() -> Vec<Picture> {
    let mut noise = Noise(0x1357_9BDF);
    let mut out = Vec::new();
    for colour in [JpegSourceColour::Gray, JpegSourceColour::Rgb] {
        for (width, height) in [(1u32, 1u32), (13, 7), (40, 24), (67, 50)] {
            let mut picture = |label, sample: &mut dyn FnMut(u32, u32, u32) -> u32| {
                let mut data = Vec::new();
                for y in 0..height {
                    for x in 0..width {
                        for c in 0..u32::from(colour.components()) {
                            data.push(sample(x, y, c).min(255) as u8);
                        }
                    }
                }
                out.push(Picture {
                    label,
                    size: (width, height),
                    colour,
                    data,
                });
            };
            picture("flat", &mut |_, _, c| 40 + c * 70);
            picture("smooth", &mut |x, y, c| 20 + x * 2 + y * (c + 1));
            picture("edges", &mut |x, y, c| {
                let inside = (x / 9 + y / 7) % 3 == 0;
                x + y * 2 + if inside { 90 + c * 30 } else { 0 }
            });
            picture("noise", &mut |_, _, _| noise.below(256));
        }
    }
    out
}

/// Every way a picture can be sampled and quantised, with and without
/// restart intervals.
fn codings(colour: JpegSourceColour) -> Vec<JpegOptions> {
    let samplings: &[JpegSampling] = match colour {
        JpegSourceColour::Gray => &[JpegSampling::FourFourFour],
        JpegSourceColour::Rgb => &[JpegSampling::FourFourFour, JpegSampling::FourTwoZero],
    };
    let mut out = Vec::new();
    for &sampling in samplings {
        for quantisation in [
            JpegQuantisation::AnnexK,
            JpegQuantisation::Tables {
                luminance: [1; 64],
                chrominance: [2; 64],
            },
        ] {
            for restart_interval in [0, 5] {
                out.push(JpegOptions {
                    quantisation,
                    sampling,
                    restart_interval,
                    ..JpegOptions::default()
                });
            }
        }
    }
    out
}

/// The samples of a datastream, whole and with nothing to warn of.
fn samples(label: &str, bytes: &[u8]) -> Vec<u8> {
    let image = decode(bytes, 1 << 24).expect(label);
    assert!(image.warnings.is_empty(), "{label}: {:?}", image.warnings);
    image.data
}

/// **K.2 over the symbols a scan codes yields the tables the frame defines**,
/// and the frame decodes to the samples of the one on Annex K's tables, every
/// one of them.
///
/// The symbols are read out of the scan itself, with the tables it was coded
/// with, and the procedure is worked through here on its own.
#[test]
fn the_optimised_tables_are_k_2_s_over_the_symbols_the_scan_codes() {
    for picture in pictures() {
        for plain in codings(picture.colour) {
            let label = format!("{} {:?} {plain:?}", picture.label, picture.size);
            let baseline = picture.encode(&plain);
            let optimised = picture.encode(&JpegOptions {
                huffman: JpegHuffman::Optimised,
                ..plain
            });

            let stream = parse(&optimised);
            assert_eq!((stream.frame, stream.scans.len()), (0xC0, 1), "{label}");
            let scan = &stream.scans[0];
            assert_eq!((scan.band, scan.approximation), ((0, 63), (0, 0)));
            let mut held = Coefficients::new(&stream);
            let counts = read(&stream, scan, &mut held);
            let destinations = if stream.sampling.len() == 1 { 1 } else { 2 };
            for (counts, tables) in counts.iter().zip([&scan.dc, &scan.ac]) {
                for (at, table) in tables.iter().enumerate() {
                    let want = (at < destinations).then(|| k_2(&counts[at]));
                    assert_eq!(table, &want, "{label}, destination {at}");
                }
            }

            let on_annex_k = parse(&baseline);
            let mut same = Coefficients::new(&on_annex_k);
            read(&on_annex_k, &on_annex_k.scans[0], &mut same);
            assert_eq!(held.blocks, same.blocks, "{label}");
            assert_eq!(held.grid, same.grid, "{label}");
            assert_eq!(
                samples(&label, &optimised),
                samples(&label, &baseline),
                "{label}"
            );
            assert!(
                optimised.len() < baseline.len(),
                "{label}: {} bytes against {}",
                optimised.len(),
                baseline.len()
            );
        }
    }
}

/// The procedure at its limits: one symbol, every symbol, and frequencies
/// that K.1's figure gives codes of far more than sixteen bits, and of more
/// than the thirty-two K.3's starts at.
#[test]
fn k_2_holds_every_code_to_sixteen_bits_and_none_to_all_ones() {
    let mut cases: Vec<(String, [u64; 256])> = vec![("nothing".into(), [0; 256])];
    for value in [0usize, 7, 255] {
        let mut counts = [0; 256];
        counts[value] = 9;
        cases.push((format!("only {value}"), counts));
    }
    cases.push(("every value once".into(), [1; 256]));
    cases.push(("every value often".into(), [1000; 256]));
    for symbols in [17usize, 20, 33, 60, 90] {
        // Fibonacci's numbers, from the last value down: every branch joined
        // is among the two rarest again, so each join adds a bit to all the
        // symbols before it.
        let mut counts = [0; 256];
        let (mut a, mut b) = (1u64, 1u64);
        for slot in counts.iter_mut().rev().take(symbols) {
            *slot = a;
            (a, b) = (b, a + b);
        }
        cases.push((format!("Fibonacci's first {symbols}"), counts));
    }
    let mut noise = Noise(0x0BAD_5EED);
    for case in 0..200 {
        let mut counts = [0; 256];
        for _ in 0..1 + noise.below(200) {
            let shift = noise.below(30);
            counts[noise.below(256) as usize] += u64::from(1 + noise.below(1 << shift));
        }
        cases.push((format!("drawn {case}"), counts));
    }

    let (mut limited, mut past_the_figures) = (0, 0);
    for (label, counts) in cases {
        let built = optimise::table(&counts);
        let table = Table {
            bits: built.spec().bits,
            values: built.spec().values.to_vec(),
        };
        assert_eq!(table, k_2(&counts), "{label}");
        // Every symbol counted has a code, and `codes` refuses one of all
        // ones.
        let codes = table.codes();
        assert_eq!(
            codes.len(),
            counts.iter().filter(|&&count| count != 0).count(),
            "{label}"
        );
        let longest = k_1(&counts).into_iter().max().unwrap();
        limited += usize::from(longest > 16);
        past_the_figures += usize::from(longest > 32);
    }
    assert!(
        limited > 5 && past_the_figures > 2,
        "the limits were reached"
    );
}
