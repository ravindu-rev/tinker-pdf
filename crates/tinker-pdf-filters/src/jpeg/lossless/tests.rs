//! The lossless process, held to T.81 Annex H.
//!
//! What is decoded is what the samples were: a writer here codes them by the
//! annex's own text — Table H.1's predictors, H.1.2.1's rules for a line's first
//! sample and an interval's first line, Table H.2's categories and A.2's order of
//! the samples — sharing nothing with the decoder, and one frame is worked out by
//! hand, code by code.

use super::super::streams::Noise;
use super::super::{
    decode, decode_as, decode_counted, decode_strips, decode_wide, JpegColor, JpegError, JpegFrame,
    JpegImage, JpegLayout, JpegScale, JpegSink, JpegTransform, JpegWide,
};
use crate::Warning;

const CEILING: usize = 1 << 24;

/// Entropy-coded bits, a zero stuffed after every `X'FF'` (F.1.2.3).
#[derive(Default)]
struct Bits {
    out: Vec<u8>,
    held: Vec<u8>,
}

impl Bits {
    fn put(&mut self, value: u32, length: u32) {
        for bit in (0..length).rev() {
            self.held.push((value >> bit & 1) as u8);
            if self.held.len() == 8 {
                let byte = self.held.drain(..).fold(0u8, |byte, bit| byte << 1 | bit);
                self.out.push(byte);
                if byte == 0xFF {
                    self.out.push(0);
                }
            }
        }
    }

    /// Fills the last byte with ones, as an encoder does before a marker.
    fn fill(&mut self) {
        while !self.held.is_empty() {
            self.put(1, 1);
        }
    }
}

fn segment(out: &mut Vec<u8>, marker: u8, body: &[u8]) {
    out.extend_from_slice(&[0xFF, marker]);
    let length = u16::try_from(body.len() + 2).expect("a short segment");
    out.extend_from_slice(&length.to_be_bytes());
    out.extend_from_slice(body);
}

/// A Huffman table for the seventeen categories of Table H.2: how many codes
/// there are of each length, the categories in the order of their codes.
struct Codes {
    counts: [u8; 16],
    categories: Vec<u8>,
}

impl Codes {
    /// Every category in five bits.
    fn even() -> Codes {
        let mut counts = [0; 16];
        counts[4] = 17;
        Codes {
            counts,
            categories: (0..17).collect(),
        }
    }

    /// Codes of two bits to sixteen, the large differences first.
    fn long() -> Codes {
        let mut counts = [1; 16];
        (counts[0], counts[1], counts[15]) = (0, 2, 2);
        Codes {
            counts,
            categories: (0..17).rev().collect(),
        }
    }

    /// The code of `category` and its length, by C.2's procedure.
    fn of(&self, category: u32) -> (u32, u32) {
        let mut code = 0u32;
        let mut at = 0usize;
        for (length, &count) in (1u32..).zip(&self.counts) {
            for _ in 0..count {
                if u32::from(self.categories[at]) == category {
                    return (code, length);
                }
                code += 1;
                at += 1;
            }
            code <<= 1;
        }
        panic!("no code for category {category}");
    }

    fn segment(&self, out: &mut Vec<u8>, destination: u8) {
        let body = [&[destination][..], &self.counts, &self.categories].concat();
        segment(out, 0xC4, &body);
    }
}

/// One component's own samples: its sampling factors, a line's length and the
/// lines.
#[derive(Clone)]
struct Part {
    h: usize,
    v: usize,
    lines: Vec<Vec<u16>>,
}

impl Part {
    /// The sample at `(x, y)`, one past an edge being the edge's again: how
    /// A.2.4's note has an encoder complete an MCU.
    fn at(&self, x: usize, y: usize) -> u16 {
        let line = &self.lines[y.min(self.lines.len() - 1)];
        line[x.min(line.len() - 1)]
    }
}

/// A lossless frame to write.
#[derive(Clone)]
struct Frame {
    precision: u8,
    width: usize,
    height: usize,
    parts: Vec<Part>,
    /// The components of each scan, by their places in the frame.
    scans: Vec<Vec<usize>>,
    predictor: u8,
    point: u32,
    /// Rows of MCUs in a restart interval, or 0 for none.
    interval: usize,
}

impl Frame {
    /// A frame of one component, `lines` its samples.
    fn grey(precision: u8, lines: Vec<Vec<u16>>) -> Frame {
        Frame {
            precision,
            width: lines[0].len(),
            height: lines.len(),
            parts: vec![Part { h: 1, v: 1, lines }],
            scans: vec![vec![0]],
            predictor: 1,
            point: 0,
            interval: 0,
        }
    }

    /// A frame of components of `sampling`, their samples drawn from `noise`:
    /// some a slope, some anything, and some one end of the range or the other.
    fn drawn(
        noise: &mut Noise,
        precision: u8,
        (width, height): (usize, usize),
        sampling: &[(usize, usize)],
    ) -> Frame {
        let top = (1u64 << precision) - 1;
        let most = |of: fn(&(usize, usize)) -> usize| sampling.iter().map(of).max().unwrap();
        let (h_max, v_max) = (most(|s| s.0), most(|s| s.1));
        let parts = sampling
            .iter()
            .map(|&(h, v)| {
                let (across, down) = ((width * h).div_ceil(h_max), (height * v).div_ceil(v_max));
                let lines = (0..down).map(|y| {
                    let line = (0..across).map(|x| match noise.below(8) {
                        0 => 0,
                        1 => top as u16,
                        2 | 3 => noise.below(top + 1) as u16,
                        _ => ((x + 3 * y) as u64 * (1 + top / 40) % (top + 1)) as u16,
                    });
                    line.collect()
                });
                Part {
                    h,
                    v,
                    lines: lines.collect(),
                }
            })
            .collect();
        Frame {
            precision,
            width,
            height,
            parts,
            scans: vec![(0..sampling.len()).collect()],
            predictor: 1,
            point: 0,
            interval: 0,
        }
    }

    /// Each component in a scan of its own.
    fn alone(mut self) -> Frame {
        self.scans = (0..self.parts.len()).map(|part| vec![part]).collect();
        self
    }

    /// The largest sampling factors.
    fn most(&self) -> (usize, usize) {
        let h = self.parts.iter().map(|part| part.h).max();
        let v = self.parts.iter().map(|part| part.v).max();
        (h.unwrap(), v.unwrap())
    }

    /// The frame as Annex B lays it out and Annex H codes it, `marked` between
    /// its SOI and its frame header.
    fn written(&self, codes: &Codes, marked: &[u8]) -> Vec<u8> {
        let mut out = vec![0xFF, 0xD8];
        out.extend_from_slice(marked);
        let mut header = vec![self.precision];
        header.extend_from_slice(&(self.height as u16).to_be_bytes());
        header.extend_from_slice(&(self.width as u16).to_be_bytes());
        header.push(self.parts.len() as u8);
        for (id, part) in (1u8..).zip(&self.parts) {
            header.extend_from_slice(&[id, (part.h << 4 | part.v) as u8, 0]);
        }
        segment(&mut out, 0xC3, &header);
        for scan in &self.scans {
            codes.segment(&mut out, 2);
            let (across, down) = self.units(scan);
            if self.interval > 0 {
                let interval = u16::try_from(self.interval * across).expect("a short interval");
                segment(&mut out, 0xDD, &interval.to_be_bytes());
            }
            let mut header = vec![scan.len() as u8];
            for &part in scan {
                header.extend_from_slice(&[part as u8 + 1, 0x20]);
            }
            header.extend_from_slice(&[self.predictor, 0, self.point as u8]);
            segment(&mut out, 0xDA, &header);

            let mut bits = Bits::default();
            for uy in 0..down {
                if self.interval > 0 && uy > 0 && uy % self.interval == 0 {
                    bits.fill();
                    let restarts = uy / self.interval - 1;
                    bits.out
                        .extend_from_slice(&[0xFF, 0xD0 + (restarts % 8) as u8]);
                }
                for ux in 0..across {
                    for &part in scan {
                        self.unit(&mut bits, codes, scan.len() == 1, part, (ux, uy));
                    }
                }
            }
            bits.fill();
            out.append(&mut bits.out);
        }
        out.extend_from_slice(&[0xFF, 0xD9]);
        out
    }

    /// How many MCUs a scan of `scan` has across and down: a component alone has
    /// one a sample (A.2.2), and several together one an `H` by `V` of each.
    fn units(&self, scan: &[usize]) -> (usize, usize) {
        match scan {
            [alone] => {
                let lines = &self.parts[*alone].lines;
                (lines[0].len(), lines.len())
            }
            _ => {
                let (h, v) = self.most();
                (self.width.div_ceil(h), self.height.div_ceil(v))
            }
        }
    }

    /// The samples MCU `(ux, uy)` has of component `part`.
    fn unit(
        &self,
        bits: &mut Bits,
        codes: &Codes,
        alone: bool,
        part: usize,
        (ux, uy): (usize, usize),
    ) {
        let part = &self.parts[part];
        let (h, v) = if alone { (1, 1) } else { (part.h, part.v) };
        // The first line of the interval this MCU is in.
        let begins = match self.interval {
            0 => 0,
            rows => uy / rows * rows * v,
        };
        for y in uy * v..uy * v + v {
            for x in ux * h..ux * h + h {
                let input = |x: usize, y: usize| i64::from(part.at(x, y) >> self.point);
                let predicted = if y == begins {
                    match x {
                        0 => 1 << (u32::from(self.precision) - self.point - 1),
                        _ => input(x - 1, y),
                    }
                } else if x == 0 {
                    input(x, y - 1)
                } else {
                    table_h1(
                        self.predictor,
                        input(x - 1, y),
                        input(x, y - 1),
                        input(x - 1, y - 1),
                    )
                };
                code(bits, codes, input(x, y) - predicted);
            }
        }
    }

    /// What decoding it whole gives at its own precision: at each of the image's
    /// pixels, each component's sample that lies there, without the bits the
    /// point transform took.
    fn samples(&self) -> Vec<u16> {
        let (h_max, v_max) = self.most();
        let mut out = Vec::new();
        for y in 0..self.height {
            for x in 0..self.width {
                for part in &self.parts {
                    let sample = part.at(x * part.h / h_max, y * part.v / v_max);
                    out.push(sample >> self.point << self.point);
                }
            }
        }
        out
    }
}

/// Table H.1, a halving rounding down as an arithmetic shift does.
fn table_h1(predictor: u8, a: i64, b: i64, c: i64) -> i64 {
    match predictor {
        1 => a,
        2 => b,
        3 => c,
        4 => a + b - c,
        5 => a + (b - c).div_euclid(2),
        6 => b + (a - c).div_euclid(2),
        7 => (a + b).div_euclid(2),
        _ => panic!("no predictor {predictor}"),
    }
}

/// Codes a difference, modulo 2^16, by Table H.2: its category, and then as many
/// bits of it, one less for a negative one, as F.1.2.1.1 has them, but none for
/// 32 768.
fn code(bits: &mut Bits, codes: &Codes, difference: i64) {
    // The residue in -32 767..=32 768, which are the table's.
    let mut difference = difference.rem_euclid(1 << 16);
    if difference > 1 << 15 {
        difference -= 1 << 16;
    }
    let category = 64 - difference.unsigned_abs().leading_zeros();
    let (word, length) = codes.of(category);
    bits.put(word, length);
    if category < 16 {
        let low = if difference < 0 {
            difference - 1
        } else {
            difference
        };
        bits.put((low & ((1 << category) - 1)) as u32, category);
    }
}

/// `APP14` as Adobe writes it, its transform flag `flag`.
fn adobe(flag: u8) -> Vec<u8> {
    let mut out = Vec::new();
    let body = [&b"Adobe\0\x64\0\0\0\0"[..], &[flag]].concat();
    segment(&mut out, 0xEE, &body);
    out
}

fn wide(file: &[u8]) -> JpegWide {
    decode_wide(file, CEILING, JpegTransform::None).expect("it decodes")
}

/// The byte a sample of `precision` bits is handed out as: the rule of a
/// twelve-bit frame's above eight bits, and the nearest of 256 levels below.
fn byte(sample: u16, precision: u8) -> u8 {
    match precision {
        8.. => (sample >> (precision - 8)) as u8,
        _ => {
            let top = (1u32 << precision) - 1;
            ((u32::from(sample) * 510 + top) / (2 * top)) as u8
        }
    }
}

/// Holds a frame's file to its samples, at its own precision and in bytes.
#[track_caller]
fn holds(frame: &Frame, file: &[u8], what: &str) {
    let samples = frame.samples();
    let got = wide(file);
    assert_eq!(
        (got.width as usize, got.height as usize, got.precision),
        (frame.width, frame.height, frame.precision),
        "{what}"
    );
    assert_eq!(got.warnings, Vec::new(), "{what}");
    assert!(got.samples == samples, "{what}: the samples differ");

    let got = decode_as(file, CEILING, JpegTransform::None).expect("it decodes");
    let bytes: Vec<u8> = samples.iter().map(|&s| byte(s, frame.precision)).collect();
    assert!(got.data == bytes, "{what}: the bytes differ");
    let narrowed = vec![Warning::JpegPrecisionNarrowed];
    assert_eq!(
        got.warnings,
        if frame.precision > 8 {
            narrowed
        } else {
            Vec::new()
        },
        "{what}"
    );
}

/// **Every predictor gives back the samples it coded**, at every precision from
/// 2 to 16 bits, with no point transform and with each that leaves a bit, over
/// samples that are smooth, sharp and at both ends of the range, whose
/// differences reach every category.
#[test]
fn every_predictor_gives_back_what_it_coded_at_every_precision() {
    let mut noise = Noise(0x0A55_1E55_0081_0003);
    for precision in 2..=16u8 {
        for predictor in 1..=7u8 {
            for point in 0..u32::from(precision) {
                let mut frame = Frame::drawn(&mut noise, precision, (13, 9), &[(1, 1)]);
                (frame.predictor, frame.point) = (predictor, point);
                let codes = if point % 2 == 0 {
                    Codes::even()
                } else {
                    Codes::long()
                };
                let what = format!("{precision} bits, predictor {predictor}, point {point}");
                holds(&frame, &frame.written(&codes, &[]), &what);
            }
        }
    }
}

/// **One frame worked out by hand.** Three samples by three of eight bits:
///
/// ```text
/// 130 131 128
/// 129 134 135
/// 126 130 140
/// ```
///
/// The first is predicted as 128 and the rest of its line from the left: 2, 1,
/// −3. By predictor 4, a line's first is predicted from above, −1, and the others
/// as `Ra + Rb − Rc`: 129 + 131 − 130 = 130 for 134, a 4, and 134 + 128 − 131 =
/// 131 for 135, a 4; then −3, and 126 + 134 − 129 = 131 for 130, a −1, and 130 +
/// 135 − 134 = 131 for 140, a 9.
///
/// Their categories (Table H.2) are 2, 1, 2, 1, 3, 3, 2, 1 and 4. The codes give
/// category 1 a `0`, 2 a `10`, 3 a `110` and 4 a `1110`, and after each its bits:
/// 2 is `10`, 1 is `1`, −3 is `00`, −1 is `0`, 4 is `100` and 9 is `1001`.
#[test]
fn a_frame_worked_by_hand_decodes_to_its_samples() {
    let coded = [
        "1010", "01", "1000", "00", "110100", "110100", "1000", "00", "11101001",
    ];
    let mut bits = coded.concat();
    while bits.len() % 8 != 0 {
        bits.push('1');
    }
    let mut file = vec![0xFF, 0xD8];
    segment(&mut file, 0xC3, &[8, 0, 3, 0, 3, 1, 1, 0x11, 0]);
    let mut table = vec![0x00, 1, 1, 1, 1];
    table.extend_from_slice(&[0; 12]);
    table.extend_from_slice(&[1, 2, 3, 4]);
    segment(&mut file, 0xC4, &table);
    segment(&mut file, 0xDA, &[1, 1, 0x00, 4, 0, 0]);
    for byte in bits.as_bytes().chunks(8) {
        file.push(byte.iter().fold(0, |held, bit| held << 1 | (bit & 1)));
    }
    file.extend_from_slice(&[0xFF, 0xD9]);

    let image = decode(&file, 1 << 10).expect("it decodes");
    assert_eq!((image.width, image.height, image.precision), (3, 3, 8));
    assert_eq!(image.color, JpegColor::Gray);
    assert_eq!(image.data, [130, 131, 128, 129, 134, 135, 126, 130, 140]);
    assert_eq!(image.warnings, Vec::new());
}

/// **A difference of 32 768 has no bits after its category**, and the sum is
/// modulo 2^16: of samples of sixteen bits, 0 is as far from the first
/// prediction as can be, and 65 535 follows it by −1.
#[test]
fn the_widest_difference_has_no_bits_and_the_sum_wraps() {
    let frame = Frame::grey(16, vec![vec![0, 65_535, 32_767, 65_535, 0, 0]]);
    let mut categories = Bits::default();
    let codes = Codes::even();
    for (category, low) in [(16, 0), (1, 0), (16, 0), (16, 0), (1, 1), (0, 0)] {
        categories.put(category, 5);
        categories.put(low, category % 16);
    }
    categories.fill();
    let file = frame.written(&codes, &[]);
    let coded = file.len() - 2 - categories.out.len();
    assert_eq!(file[coded..file.len() - 2], categories.out);
    holds(&frame, &file, "the ends of the range");
}

/// The sampling factors the tests below give a frame's components: alike,
/// halved each way, and in ratios that do not divide.
const SAMPLINGS: [&[(usize, usize)]; 8] = [
    &[(1, 1)],
    &[(2, 2)],
    &[(1, 1), (1, 1), (1, 1)],
    &[(2, 1), (1, 1), (1, 1)],
    &[(2, 2), (1, 1), (1, 1)],
    &[(1, 2), (1, 1), (1, 2)],
    &[(3, 2), (2, 3), (1, 1)],
    &[(1, 1), (2, 1), (1, 1), (2, 2)],
];

/// **Several components, interleaved or not, with restarts or without**, of
/// every sampling above: each pixel is each component's sample that lies there,
/// the samples that completed an MCU dropped (A.2.2 to A.2.4, H.1.1).
#[test]
fn components_interleaved_or_alone_give_back_their_samples() {
    let mut noise = Noise(0x1A7E_11EA_7ED0_0001);
    for sampling in SAMPLINGS {
        for (precision, size) in [(8, (17, 21)), (16, (1, 19)), (12, (16, 1)), (5, (7, 18))] {
            for interval in [0, 1, 3] {
                let mut frame = Frame::drawn(&mut noise, precision, size, sampling);
                frame.predictor = 1 + noise.below(7) as u8;
                frame.interval = interval;
                let marked = adobe(0);
                let mut split = frame.clone();
                if sampling.len() > 1 {
                    split.scans = vec![vec![0, 1], (2..sampling.len()).collect()];
                }
                for (frame, how) in [
                    (split, "split"),
                    (frame.clone().alone(), "alone"),
                    (frame, "together"),
                ] {
                    let what =
                        format!("{sampling:?}, {precision} bits, {size:?}, {interval}, {how}");
                    holds(&frame, &frame.written(&Codes::even(), &marked), &what);
                }
            }
        }
    }
}

/// **A colour is converted as a DCT-based frame's is** (T.872 6.1, 6.5.3): of
/// eight bits by T.871's expressions, of more narrowed first and then converted,
/// and of fewer converted at their own precision, where the middle level is the
/// one without colour, and widened then.
#[test]
fn a_luminance_coding_is_converted_at_eight_bits_or_the_frames_own() {
    let one = |precision: u8, coded: &[u16]| {
        let part = |&sample: &u16| Part {
            h: 1,
            v: 1,
            lines: vec![vec![sample]],
        };
        let frame = Frame {
            parts: coded.iter().map(part).collect(),
            scans: vec![(0..coded.len()).collect()],
            ..Frame::grey(precision, vec![vec![0]])
        };
        frame.written(&Codes::even(), &[])
    };
    let read = |file: &[u8], transform| {
        let image = decode_as(file, CEILING, transform).expect("it decodes");
        (image.color, image.data)
    };
    let unstated = JpegTransform::Unstated;
    // R = 100 + 1.402 · 72 = 200.9, G = 100 + 0.344136 · 38 − 0.714136 · 72 =
    // 61.7 and B = 100 − 1.772 · 38 = 32.7.
    let file = one(8, &[100, 90, 200]);
    assert_eq!(read(&file, unstated), (JpegColor::Rgb, vec![200, 61, 32]));
    let coded = JpegTransform::None;
    assert_eq!(read(&file, coded), (JpegColor::Rgb, vec![100, 90, 200]));
    let file = one(12, &[1607, 1440, 3215]);
    assert_eq!(read(&file, unstated), (JpegColor::Rgb, vec![200, 61, 32]));
    // Without colour, at 9 of 0..=15, whose middle level is 8: 153 of 255.
    let file = one(4, &[9, 8, 8]);
    assert_eq!(read(&file, unstated), (JpegColor::Rgb, vec![153; 3]));
    // R = 9 + 1.402 · 3 = 13.2, G = 9 + 0.344136 · 2 − 0.714136 · 3 = 7.5 and
    // B = 9 − 1.772 · 2 = 5.5, each cut to the level below; and as YCCK, their
    // complements in 0..=15 beside the black.
    let file = one(4, &[9, 6, 11]);
    let light = vec![13 * 17, 7 * 17, 5 * 17];
    assert_eq!(read(&file, unstated), (JpegColor::Rgb, light));
    let file = one(4, &[9, 6, 11, 4]);
    let ink = vec![2 * 17, 8 * 17, 10 * 17, 4 * 17];
    let luminance = JpegTransform::Luminance;
    assert_eq!(read(&file, luminance), (JpegColor::Cmyk, ink));
}

/// What a strip decode hands out, held to come in order.
#[derive(Default)]
struct Kept {
    layout: Option<JpegLayout>,
    rows: Vec<u32>,
    data: Vec<u8>,
}

impl JpegSink for Kept {
    fn begin(&mut self, layout: JpegLayout) {
        assert!(self.layout.replace(layout).is_none(), "one layout");
    }

    fn strip(&mut self, y: u32, rows: u32, data: &[u8]) {
        assert_eq!(y, self.rows.iter().sum::<u32>(), "the strips in order");
        self.rows.push(rows);
        self.data.extend_from_slice(data);
    }
}

fn strips(file: &[u8], scale: JpegScale) -> (JpegFrame, Kept) {
    let mut kept = Kept::default();
    let frame = decode_strips(file, CEILING, scale, &mut kept).expect("it decodes");
    assert_eq!(kept.layout, Some(frame.layout));
    (frame, kept)
}

/// **A frame of one scan streams**: it holds the lines of one strip, eight rows of
/// MCUs, and the line above them; and one with something after its scan that the
/// end of a decode reads holds the whole image and gives the same.
#[test]
fn a_frame_of_one_scan_streams_and_gives_what_the_whole_image_does() {
    let mut noise = Noise(0x57AE_A111_0055_1E55);
    for sampling in [SAMPLINGS[0], SAMPLINGS[1], SAMPLINGS[2], SAMPLINGS[4]] {
        for scale in JpegScale::ALL {
            let mut frame = Frame::drawn(&mut noise, 10, (23, 61), sampling);
            frame.predictor = 7;
            let file = frame.written(&Codes::long(), &adobe(0));
            let (streamed, kept) = strips(&file, scale);
            let (_, v) = frame.most();
            let mcus = (23usize.div_ceil(frame.most().0), 61usize.div_ceil(v));
            let held = |lines: &dyn Fn(&Part) -> usize| {
                let line = |part: &Part| mcus.0 * part.h * 2;
                let parts = frame.parts.iter().map(|part| lines(part) * line(part));
                parts.sum::<usize>()
            };
            let what = format!("{sampling:?} at {scale:?}");
            assert_eq!(
                streamed.held.coefficients,
                held(&|part| 8 * part.v + 1),
                "{what}: one strip's lines"
            );
            assert_eq!(streamed.transformed, 0, "{what}: nothing to transform");
            let rows = scale.block_samples() * v as u32;
            assert!(kept.rows.iter().rev().skip(1).all(|&held| held == rows));

            let mut buffered = file[..file.len() - 2].to_vec();
            segment(&mut buffered, 0xDB, &[&[0][..], &[1; 64]].concat());
            buffered.extend_from_slice(&[0xFF, 0xD9]);
            let (whole, all) = strips(&buffered, scale);
            assert_eq!(
                whole.held.coefficients,
                held(&|part| mcus.1 * part.v + 1),
                "{what}: the whole image's lines"
            );
            assert_eq!(whole.warnings, streamed.warnings, "{what}");
            assert!(all.data == kept.data, "{what}: the two differ");
        }
    }
}

/// **A reduced image's sample is the mean of those it covers**, rounded to
/// nearest at the frame's own precision, a subsampled component reduced by the
/// same factor before it is replicated.
#[test]
fn a_reduced_sample_is_the_mean_of_what_it_covers() {
    let mut noise = Noise(0x0E44_0F00_0055_1E55);
    for sampling in [SAMPLINGS[0], SAMPLINGS[2], SAMPLINGS[4], SAMPLINGS[6]] {
        for precision in [4u8, 8, 16] {
            let frame = Frame::drawn(&mut noise, precision, (29, 27), sampling);
            let file = frame.written(&Codes::even(), &adobe(0));
            let (h_max, v_max) = frame.most();
            for scale in [JpegScale::Half, JpegScale::Quarter, JpegScale::Eighth] {
                let step = 8 / scale.block_samples() as usize;
                let (frame_of, kept) = strips(&file, scale);
                let (width, height) = (29usize.div_ceil(step), 27usize.div_ceil(step));
                let layout = frame_of.layout;
                assert_eq!((layout.width, layout.height), (width as u32, height as u32));
                let mut expect = Vec::new();
                for y in 0..height {
                    for x in 0..width {
                        for part in &frame.parts {
                            let (left, top) =
                                (x * part.h / h_max * step, y * part.v / v_max * step);
                            let lines = part.lines.iter().skip(top).take(step);
                            let covered: Vec<u32> = lines
                                .flat_map(|line| line.iter().skip(left).take(step))
                                .map(|&sample| u32::from(sample))
                                .collect();
                            let count = covered.len() as u32;
                            // The nearest, a half rounding up.
                            let mean = (2 * covered.iter().sum::<u32>() + count) / (2 * count);
                            expect.push(byte(mean as u16, precision));
                        }
                    }
                }
                assert!(
                    kept.data == expect,
                    "{sampling:?}, {precision} bits, {scale:?}"
                );
            }
        }
    }
}

/// Where the entropy-coded data of a file's first scan begins.
fn first_scan(file: &[u8]) -> usize {
    let at = file.windows(2).position(|pair| pair == [0xFF, 0xDA]);
    let at = at.expect("a scan");
    at + 2 + usize::from(u16::from_be_bytes([file[at + 2], file[at + 3]]))
}

/// **What a cut file still had stays**, the samples after the cut the middle
/// level, and the decode says the file is short.
#[test]
fn a_cut_scan_keeps_what_it_decoded_and_says_so() {
    let mut noise = Noise(0x0C07_0000_0055_1E55);
    let mut frame = Frame::drawn(&mut noise, 8, (11, 12), &[(1, 1)]);
    frame.predictor = 2;
    let file = frame.written(&Codes::even(), &[]);
    let scan = first_scan(&file);
    let samples = frame.samples();
    for cut in scan..file.len() - 2 {
        let image = decode(&file[..cut], CEILING).expect("what decoded is kept");
        assert_eq!(image.warnings, [Warning::TruncatedInput], "cut at {cut}");
        let kept = image.data.iter().zip(&samples);
        let kept = kept
            .take_while(|(&got, &want)| u16::from(got) == want)
            .count();
        // Thirteen bits is the longest a sample of eight takes here.
        assert!(kept + 1 >= (cut - scan) * 8 / 13, "cut at {cut}: {kept}");
        let rest = &image.data[kept..];
        assert!(rest.iter().all(|&level| level == 128), "cut at {cut}");
    }
}

/// **A restart interval is predicted from nothing before it** (H.1.2.1): a bit of
/// the first sample's difference turned over changes that sample and all that is
/// predicted from it, which is the interval, and no sample of the next.
#[test]
fn a_restart_interval_is_predicted_from_nothing_before_it() {
    let mut noise = Noise(0x2E57_A270_0055_1E55);
    for sampling in [SAMPLINGS[0], SAMPLINGS[1], SAMPLINGS[4]] {
        for predictor in [1, 2, 4, 7] {
            let mut frame = Frame::drawn(&mut noise, 16, (8, 24), sampling);
            (frame.predictor, frame.interval) = (predictor, 2);
            // Far enough from the first prediction for bits after its code.
            frame.parts[0].lines[0][0] = 100;
            let file = frame.written(&Codes::even(), &adobe(0));
            let mut turned = file.clone();
            turned[first_scan(&file)] ^= 0x01;
            let (as_coded, turned) = (wide(&file), wide(&turned));
            let what = format!("{sampling:?}, predictor {predictor}");
            assert_eq!(as_coded.samples, frame.samples(), "{what}");
            let row = 8 * sampling.len();
            let interval = 2 * frame.most().1 * row;
            assert_ne!(
                turned.samples[..row],
                as_coded.samples[..row],
                "{what}: the first line"
            );
            assert_eq!(
                turned.samples[interval..],
                as_coded.samples[interval..],
                "{what}: the intervals after it"
            );
        }
    }
}

/// **A sample past the frame's precision is no lossless encoder's**: it is held at
/// the largest there is, and the file is said to be damaged.
#[test]
fn a_sample_past_its_precision_is_held_and_said() {
    // Samples of eight bits in a frame that says four.
    let mut frame = Frame::grey(8, vec![vec![9, 200, 15], vec![3, 4, 5]]);
    let file = frame.written(&Codes::even(), &[]);
    let mut lying = file.clone();
    let header = file.windows(2).position(|pair| pair == [0xFF, 0xC3]);
    lying[header.expect("a frame") + 4] = 4;
    let image = decode(&lying, CEILING).expect("it decodes");
    assert_eq!(image.warnings, [Warning::TruncatedInput]);
    assert!(image.data.contains(&255));
    // The first prediction is 8 rather than 128, so what is 9 there is −111.
    frame.precision = 4;
    assert_eq!(wide(&lying).samples[0], 15);
}

/// What the process does not have is refused by name: a precision Table B.2 does
/// not give it, a predictor Table H.1 does not, a point transform of the whole
/// sample, a second frame beside it, a count of components no colour has, and the
/// lossless frames that are not SOF3.
#[test]
fn what_the_process_does_not_have_is_refused_by_name() {
    let frame = Frame::grey(8, vec![vec![1, 2, 3]; 3]);
    let file = frame.written(&Codes::even(), &[]);
    assert!(decode(&file, CEILING).is_ok());
    let find = |marker: u8| {
        let at = file.windows(2).position(|pair| pair == [0xFF, marker]);
        at.expect("the marker")
    };
    let (header, scan) = (find(0xC3), find(0xDA));
    let with = |at: usize, value: u8| {
        let mut other = file.clone();
        other[at] = value;
        decode(&other, CEILING).err()
    };
    for precision in [0, 1, 17, 255] {
        let refused = Some(JpegError::UnsupportedPrecision);
        assert_eq!(with(header + 4, precision), refused, "{precision} bits");
    }
    for predictor in [0, 8, 255] {
        let refused = Some(JpegError::Lossless);
        assert_eq!(with(scan + 7, predictor), refused, "predictor {predictor}");
    }
    assert_eq!(with(scan + 9, 8), Some(JpegError::Lossless), "no bit left");
    assert_eq!(with(scan + 9, 7), None, "one bit left");
    for marker in [0xC7, 0xCB, 0xCF] {
        let refused = Some(JpegError::Lossless);
        assert_eq!(with(header + 1, marker), refused, "{marker:#04x}");
    }

    let mut second = file[..file.len() - 2].to_vec();
    second.extend_from_slice(&file[header..]);
    assert_eq!(decode(&second, CEILING).err(), Some(JpegError::Lossless));

    let mut two = Frame::grey(8, vec![vec![1, 2, 3]; 3]);
    two.parts.push(two.parts[0].clone());
    two.scans = vec![vec![0, 1]];
    let two = two.written(&Codes::even(), &[]);
    let refused = Some(JpegError::UnsupportedComponents);
    assert_eq!(decode(&two, CEILING).err(), refused);
    let short = decode(&file, 8).err();
    assert_eq!(short, Some(JpegError::ExceedsOutputLimit));
}

/// **No bytes after a lossless header make it panic**, or decode to anything but
/// the frame's size, at any scale and either width, and the counted door says what
/// the uncounted one does.
#[test]
fn arbitrary_scans_terminate_at_every_scale() {
    let mut noise = Noise(0x0A5B_17A0_0055_1E55);
    for case in 0..400u32 {
        let sampling = SAMPLINGS[noise.below(8) as usize];
        let precision = 2 + noise.below(15) as u8;
        let size = (1 + noise.below(40) as usize, 1 + noise.below(40) as usize);
        let mut frame = Frame::drawn(&mut noise, precision, size, sampling);
        frame.predictor = 1 + noise.below(7) as u8;
        frame.point = noise.below(u64::from(precision)) as u32;
        frame.interval = noise.below(3) as usize;
        if case % 3 == 0 {
            frame = frame.alone();
        }
        let mut file = frame.written(&Codes::long(), &[]);
        for _ in 0..=noise.below(6) {
            let at = noise.below(file.len() as u64) as usize;
            file[at] = noise.next() as u8;
        }
        file.truncate(1 + noise.below(file.len() as u64) as usize);
        let sized = |image: &JpegImage| {
            let pixels = image.width as usize * image.height as usize;
            assert_eq!(image.data.len(), pixels * image.color.components());
        };
        let plain = decode(&file, 1 << 16);
        if let Ok(image) = &plain {
            sized(image);
        }
        let (counted, _) = decode_counted(&file, 1 << 16);
        assert_eq!(
            counted.map(|image| (image.data, image.warnings)),
            plain.map(|image| (image.data, image.warnings)),
        );
        let _ = decode_wide(&file, 1 << 16, JpegTransform::Luminance);
        for scale in JpegScale::ALL {
            let _ = decode_strips(&file, 1 << 16, scale, &mut Kept::default());
        }
    }
}

/// The lossless frames `fuzz/corpus/jpeg/` is seeded with, each with the name of
/// its file.
fn seeds() -> [(&'static str, Vec<u8>); 3] {
    let mut noise = Noise(0x5EED_0000_0055_1E55);
    let mut deep = Frame::drawn(&mut noise, 16, (9, 7), &[(1, 1)]);
    (deep.predictor, deep.point) = (7, 1);
    let mut colour = Frame::drawn(&mut noise, 8, (10, 9), &[(1, 1); 3]);
    (colour.predictor, colour.interval) = (4, 2);
    let mut halved = Frame::drawn(&mut noise, 12, (9, 6), &[(2, 2), (1, 1), (1, 1)]);
    halved.predictor = 6;
    [
        ("lossless-grey16.jpg", deep.written(&Codes::long(), &[])),
        (
            "lossless-rgb-restarts.jpg",
            colour.written(&Codes::even(), &adobe(0)),
        ),
        (
            "lossless-scans-apart.jpg",
            halved.alone().written(&Codes::even(), &[]),
        ),
    ]
}

/// The committed seeds are what the writer above makes, and each decodes without
/// a warning of damage.
#[test]
fn the_fuzz_seeds_are_the_writers_frames() {
    let committed: [&[u8]; 3] = [
        include_bytes!("../../../../../fuzz/corpus/jpeg/lossless-grey16.jpg"),
        include_bytes!("../../../../../fuzz/corpus/jpeg/lossless-rgb-restarts.jpg"),
        include_bytes!("../../../../../fuzz/corpus/jpeg/lossless-scans-apart.jpg"),
    ];
    for ((name, file), committed) in seeds().iter().zip(committed) {
        assert_eq!(file, committed, "{name} has drifted");
        assert_eq!(wide(file).warnings, Vec::new(), "{name}");
    }
}

#[test]
#[ignore = "writes into fuzz/corpus/jpeg, which is committed"]
fn write_the_lossless_fuzz_seeds() {
    let corpus = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/corpus/jpeg");
    for (name, file) in seeds() {
        std::fs::write(corpus.join(name), file).expect("the corpus directory is there");
    }
}
