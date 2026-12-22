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
    jpeg_encode, JpegHuffman, JpegOptions, JpegPreset, JpegProcess, JpegQuantisation, JpegSampling,
    JpegSource, JpegSourceColour,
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

    /// RECEIVE (Figure F.17).
    fn receive(&mut self, size: u32) -> i32 {
        (0..size).fold(0i32, |value, _| (value << 1) | self.bit() as i32)
    }

    /// RECEIVE and EXTEND (Figure F.12).
    fn signed(&mut self, size: u32) -> i32 {
        let value = self.receive(size);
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
    /// By component, the bit position each coefficient has been coded down to.
    reached: Vec<[Option<u32>; 64]>,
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
        let reached = vec![[None; 64]; grid.len()];
        Coefficients {
            grid,
            blocks,
            reached,
        }
    }

    /// Holds a scan's header to the control of its process, and takes its
    /// band down to its `Al`: every coefficient at once in a sequential frame;
    /// in a progressive one, G.1.1.1.1's order of bands and G.1.1.1.2's of
    /// bits.
    fn enter(&mut self, stream: &Stream, scan: &Scan) {
        let ((start, end), (high, low)) = (scan.band, scan.approximation);
        if stream.frame == 0xC0 {
            assert_eq!(((start, end), (high, low)), ((0, 63), (0, 0)));
        } else if start == 0 {
            assert_eq!(end, 0, "DC coefficients are always coded separately");
        } else {
            assert!(end <= 63 && start <= end, "a band");
            assert_eq!(scan.parts.len(), 1, "an AC scan has one component");
        }
        for &(part, ..) in &scan.parts {
            let reached = &mut self.reached[part];
            assert!(start == 0 || reached[0].is_some(), "a first DC scan before");
            for at in &mut reached[start..=end] {
                match *at {
                    None => assert_eq!(high, 0, "a first scan of a band"),
                    Some(before) => assert_eq!((high, low + 1), (before, before)),
                }
                *at = Some(low);
            }
        }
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

/// A component's own blocks, across and down (A.1.1): what completes an MCU
/// is not among them.
fn own(stream: &Stream, part: usize) -> (usize, usize) {
    let (h, v) = stream.sampling[part];
    let (most_h, most_v) = largest(stream);
    (
        (stream.size.0 * h).div_ceil(most_h).div_ceil(8),
        (stream.size.1 * v).div_ceil(most_v).div_ceil(8),
    )
}

/// The data units of a scan, in the order it codes them, an MCU at a time
/// (A.2): the component, and the block's place in it.
fn units(stream: &Stream, scan: &Scan) -> Vec<Vec<(usize, usize)>> {
    let (across, down) = mcus(stream);
    let mut units = Vec::new();
    if let [(part, ..)] = scan.parts[..] {
        // A.2.2: the component's own blocks and no others.
        let (wide, high) = own(stream, part);
        let row = across * stream.sampling[part].0;
        for by in 0..high {
            units.extend((0..wide).map(|bx| vec![(part, by * row + bx)]));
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

/// One block's symbols, sequential (F.2.2) or a progressive scan's (G.1.2 the
/// other way round), into `block`.
struct Reader<'a> {
    bits: Bits<'a>,
    band: (usize, usize),
    approximation: (u32, u32),
    progressive: bool,
    /// EOBRUN: the blocks still to come whose bands have ended.
    ended: i32,
}

impl Reader<'_> {
    fn dc(
        &mut self,
        block: &mut [i32; 64],
        predictor: &mut i32,
        codes: &HashMap<(u32, u32), u8>,
        counts: &mut [u64; 256],
    ) {
        let (high, low) = self.approximation;
        if high != 0 {
            block[0] |= self.bits.receive(1) << low;
            return;
        }
        let size = self.bits.symbol(codes);
        counts[usize::from(size)] += 1;
        *predictor += self.bits.signed(u32::from(size));
        block[0] = *predictor << low;
    }

    fn ac(
        &mut self,
        block: &mut [i32; 64],
        codes: &HashMap<(u32, u32), u8>,
        counts: &mut [u64; 256],
    ) {
        let (high, low) = self.approximation;
        let end = self.band.1;
        let mut k = self.band.0.max(1);
        while k <= end && self.ended == 0 {
            let symbol = self.bits.symbol(codes);
            counts[usize::from(symbol)] += 1;
            let (run, size) = (usize::from(symbol >> 4), u32::from(symbol & 15));
            if size == 0 && run < 15 {
                // Table G.1: EOBn is a run of 2^n blocks and as many more as
                // its n bits say; in a sequential scan, this one.
                assert!(self.progressive || run == 0, "EOB{run} in a baseline scan");
                self.ended = (1 << run) + self.bits.receive(run as u32);
                break;
            }
            let value = self.bits.signed(size) * (1 << low);
            assert!(high == 0 || size < 2, "a refinement places one bit");
            // The run's zeros, and in a refinement the corrections of what it
            // passes; then the coefficient itself, or ZRL's sixteenth zero.
            let mut zeros = run;
            loop {
                assert!(k <= end, "a run past the end of the band");
                if block[k] != 0 {
                    assert_ne!(high, 0, "a coefficient coded twice");
                    self.correct(&mut block[k]);
                } else if zeros == 0 {
                    break;
                } else {
                    zeros -= 1;
                }
                k += 1;
            }
            block[k] = value;
            k += 1;
        }
        if self.ended != 0 {
            self.ended -= 1;
            for coefficient in &mut block[k..=end] {
                if *coefficient != 0 {
                    self.correct(coefficient);
                }
            }
        }
    }

    /// G.1.2.3 b): "a 1-bit means that one shall be added to the (scaled)
    /// decoded magnitude of the coefficient".
    fn correct(&mut self, coefficient: &mut i32) {
        *coefficient += coefficient.signum() * (self.bits.receive(1) << self.approximation.1);
    }
}

/// Reads one scan into `held`, and counts what it asks of its tables.
fn read(stream: &Stream, scan: &Scan, held: &mut Coefficients) -> Counts {
    held.enter(stream, scan);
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
        let mut reader = Reader {
            bits: Bits { data, at: 0 },
            band: scan.band,
            approximation: scan.approximation,
            progressive: stream.frame == 0xC2,
            ended: 0,
        };
        let mut predictors = [0i32; 4];
        for &(part, place) in units.iter().flatten() {
            let &(_, td, ta) = scan
                .parts
                .iter()
                .find(|&&(at, ..)| at == part)
                .expect("a part of the scan");
            let block = &mut held.blocks[part][place];
            if scan.band.0 == 0 {
                reader.dc(block, &mut predictors[part], &dc[td], &mut counts[0][td]);
            }
            if scan.band.1 != 0 {
                reader.ac(block, &ac[ta], &mut counts[1][ta]);
            }
        }
        assert_eq!(reader.ended, 0, "an EOB run past its interval");
        reader.bits.done();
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
            JpegQuantisation::default(),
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

/// **Each preset's tables are the ones `docs/features/filters.md` lists**, the
/// luminance table on the left and the chrominance one on the right, and a
/// frame quantised by its name defines them.
#[test]
fn the_presets_are_the_tables_the_feature_doc_lists() {
    let doc = include_str!("../../../../../docs/features/filters.md");
    let mut listed = Vec::new();
    for preset in JpegPreset::ALL {
        let name = preset.name();
        assert_eq!(JpegPreset::named(name), Some(preset));
        let heading = format!("\n{name}: ");
        assert_eq!(doc.matches(&heading).count(), 1, "{name} is listed once");
        let (_, after) = doc.split_once(&heading).expect("it is listed");
        let (mut luminance, mut chrominance) = (Vec::new(), Vec::new());
        for row in after.lines().skip(1).take(8) {
            let row: Vec<u8> = row
                .split_whitespace()
                .map(|entry| entry.parse().expect("an entry"))
                .collect();
            assert_eq!(row.len(), 16, "{name}: {row:?}");
            luminance.extend_from_slice(&row[..8]);
            chrominance.extend_from_slice(&row[8..]);
        }
        let tables = preset.tables();
        assert_eq!(
            (&tables.0[..], &tables.1[..]),
            (&luminance[..], &chrominance[..]),
            "{name}"
        );
        listed.push(name);

        for picture in pictures() {
            let written = picture.encode(&JpegOptions {
                quantisation: JpegQuantisation::Preset(preset),
                ..JpegOptions::default()
            });
            let own = picture.encode(&JpegOptions {
                quantisation: JpegQuantisation::Tables {
                    luminance: tables.0,
                    chrominance: tables.1,
                },
                ..JpegOptions::default()
            });
            assert_eq!(written, own, "{name} {}", picture.label);
        }
    }
    let others = doc
        .lines()
        .filter_map(|line| line.split_once(':'))
        .filter(|(name, _)| name.starts_with("annex-k") && !listed.contains(name));
    assert_eq!(others.count(), 0, "the doc lists a preset there is not");
    assert_eq!(JpegPreset::named("annex-k-90"), None);
    assert_eq!(
        JpegQuantisation::default(),
        JpegQuantisation::Preset(JpegPreset::AnnexK)
    );
}

/// Every scan of a datastream read, and what each asked of its tables.
fn read_whole(stream: &Stream) -> (Coefficients, Vec<Counts>) {
    let mut held = Coefficients::new(stream);
    let counts = stream
        .scans
        .iter()
        .map(|scan| read(stream, scan, &mut held))
        .collect();
    for reached in &held.reached {
        assert_eq!(reached, &[Some(0); 64], "full precision is reached");
    }
    (held, counts)
}

/// The blocks whose samples a frame shows, by component, and the DC
/// coefficient alone of those that complete an MCU: a progressive frame codes
/// no more of them, since only its DC scans interleave.
fn shown(stream: &Stream, held: &Coefficients) -> Vec<Vec<[i32; 64]>> {
    held.blocks
        .iter()
        .enumerate()
        .map(|(part, blocks)| {
            let (wide, high) = own(stream, part);
            let across = held.grid[part].0;
            let kept = blocks.iter().enumerate().map(|(at, block)| {
                let mut kept = *block;
                if at % across >= wide || at / across >= high {
                    kept[1..].fill(0);
                }
                kept
            });
            kept.collect()
        })
        .collect()
}

/// A picture that is mostly zeros once quantised: every block a faint grid of
/// its highest frequencies, whose few coefficients follow long runs, over
/// tables that keep only them.
fn sparse(colour: JpegSourceColour) -> (Picture, JpegQuantisation) {
    let (width, height) = (96u32, 80u32);
    let mut data = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let strength = 6 + (x / 8 * 5 + y / 8 * 3) % 60;
            let up = (x + y) % 2 == 0;
            for _ in 0..colour.components() {
                data.push(if up { 128 + strength } else { 128 - strength } as u8);
            }
        }
    }
    let mut table = [90u8; 64];
    // The four corners of the block's high frequencies, in natural order.
    for at in [7, 56, 62, 63] {
        table[at] = 20;
    }
    let picture = Picture {
        label: "sparse",
        size: (width, height),
        colour,
        data,
    };
    let quantisation = JpegQuantisation::Tables {
        luminance: table,
        chrominance: table,
    };
    (picture, quantisation)
}

/// **A progressive frame is the baseline one**: its scans follow Annex G's
/// control, one after another they come to the baseline frame's coefficients,
/// and the decoder makes the same samples of both, for grayscale and for
/// YCbCr at 4:4:4 and 4:2:0.
#[test]
fn a_progressive_frame_decodes_to_the_baseline_frames_samples() {
    // ZRL codes in a refinement, which only a long run before a coefficient
    // that is new there asks for.
    let mut long_runs = 0;
    let check = |label: &str, baseline: &[u8], progressive: &[u8], long_runs: &mut u64| {
        let (sequential, stream) = (parse(baseline), parse(progressive));
        assert_eq!((sequential.frame, stream.frame), (0xC0, 0xC2), "{label}");
        let scans = if stream.sampling.len() == 1 { 6 } else { 14 };
        assert_eq!(stream.scans.len(), scans, "{label}");
        let (want, _) = read_whole(&sequential);
        let (held, counts) = read_whole(&stream);
        assert_eq!(shown(&stream, &held), shown(&sequential, &want), "{label}");
        assert_eq!(
            samples(label, progressive),
            samples(label, baseline),
            "{label}"
        );
        for (scan, counts) in stream.scans.iter().zip(&counts) {
            if scan.band.0 != 0 && scan.approximation.0 != 0 {
                *long_runs += counts[1].iter().map(|counts| counts[0xF0]).sum::<u64>();
            }
        }
    };
    for picture in pictures() {
        for plain in codings(picture.colour) {
            let label = format!("{} {:?} {plain:?}", picture.label, picture.size);
            let baseline = picture.encode(&plain);
            let progressive = picture.encode(&JpegOptions {
                process: JpegProcess::Progressive,
                ..plain
            });
            check(&label, &baseline, &progressive, &mut long_runs);
        }
    }
    let before = long_runs;
    for colour in [JpegSourceColour::Gray, JpegSourceColour::Rgb] {
        let (picture, quantisation) = sparse(colour);
        for plain in codings(colour) {
            let plain = JpegOptions {
                quantisation,
                ..plain
            };
            let baseline = picture.encode(&plain);
            let progressive = picture.encode(&JpegOptions {
                process: JpegProcess::Progressive,
                ..plain
            });
            check(picture.label, &baseline, &progressive, &mut long_runs);
        }
    }
    assert!(long_runs > before, "a refinement coded a run past fifteen");
}

/// **Every scan of an optimised progressive frame has K.2's tables for its own
/// symbols**, end-of-band runs among them, a scan of correction bits alone has
/// none, and the frame decodes to the baseline frame's samples.
#[test]
fn every_progressive_scan_has_k_2_s_tables_for_its_own_symbols() {
    let mut runs = 0;
    for picture in pictures() {
        for plain in codings(picture.colour) {
            let label = format!("{} {:?} {plain:?}", picture.label, picture.size);
            let baseline = picture.encode(&plain);
            let on_annex_k = picture.encode(&JpegOptions {
                process: JpegProcess::Progressive,
                ..plain
            });
            let optimised = picture.encode(&JpegOptions {
                process: JpegProcess::Progressive,
                huffman: JpegHuffman::Optimised,
                ..plain
            });

            let stream = parse(&optimised);
            let (held, counts) = read_whole(&stream);
            for (scan, counts) in stream.scans.iter().zip(&counts) {
                for (counts, tables) in counts.iter().zip([&scan.dc, &scan.ac]) {
                    for (counts, table) in counts.iter().zip(tables) {
                        // A table the scan does not ask for may be a scan's
                        // before it.
                        if counts.iter().any(|&count| count != 0) {
                            assert_eq!(table, &Some(k_2(counts)), "{label}");
                        }
                    }
                    runs += (1..=14)
                        .map(|n| counts.iter().map(|c| c[n << 4]).sum::<u64>())
                        .sum::<u64>();
                }
            }

            let sequential = parse(&baseline);
            let (want, _) = read_whole(&sequential);
            assert_eq!(shown(&stream, &held), shown(&sequential, &want), "{label}");
            assert_eq!(
                samples(&label, &optimised),
                samples(&label, &baseline),
                "{label}"
            );
            assert!(
                optimised.len() < on_annex_k.len(),
                "{label}: {} bytes against {}",
                optimised.len(),
                on_annex_k.len()
            );
        }
    }
    assert!(runs > 0, "no band ended over several blocks");
}

/// G.1.2.2: "if an EOB run is greater than 32 767, it is coded as a sequence of
/// EOB runs of length 32 767 followed by a final EOB run". A flat image has one
/// run in each AC scan, over every block it has.
#[test]
fn an_end_of_band_run_past_table_g_1_is_coded_in_several() {
    let (width, height) = (8 * 200u32, 8 * 170u32);
    let picture = Picture {
        label: "flat",
        size: (width, height),
        colour: JpegSourceColour::Gray,
        data: vec![128; (width * height) as usize],
    };
    let bytes = picture.encode(&JpegOptions {
        process: JpegProcess::Progressive,
        huffman: JpegHuffman::Optimised,
        ..JpegOptions::default()
    });
    let stream = parse(&bytes);
    let (held, counts) = read_whole(&stream);
    assert!(held.blocks[0].iter().all(|block| *block == [0; 64]));
    for (scan, counts) in stream.scans.iter().zip(&counts) {
        if scan.band.0 != 0 {
            // 34 000 blocks: EOB14's 32 767, and EOB10's 1 233.
            let mut want = [0; 256];
            (want[0xE0], want[0xA0]) = (1, 1);
            assert_eq!(counts[1][0], want);
        }
    }
    assert_eq!(samples("flat", &bytes), picture.data);
}

/// A frame on Annex K's tables defines them once, before its first scan, and
/// ends every block's band by itself: K.5 and K.6 have no code for a run of
/// more.
#[test]
fn a_progressive_frame_on_annex_k_ends_every_band_by_itself() {
    for picture in pictures() {
        let bytes = picture.encode(&JpegOptions {
            process: JpegProcess::Progressive,
            ..JpegOptions::default()
        });
        let stream = parse(&bytes);
        let (_, counts) = read_whole(&stream);
        for (scan, counts) in stream.scans.iter().zip(counts) {
            assert_eq!(
                (&scan.dc, &scan.ac),
                (&stream.scans[0].dc, &stream.scans[0].ac)
            );
            for ending in (1..=14).map(|n| n << 4) {
                assert!(counts[1].iter().all(|counts| counts[ending] == 0));
            }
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
