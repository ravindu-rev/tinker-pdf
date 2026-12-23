//! `jpx_encode`, read back by this crate's own decoder.
//!
//! What a round trip is worth here is stated in
//! `docs/design/jpx-encoder.md`, "What holds it, and what does not". The
//! decoder is held by T.800's worked examples and by committed reference
//! decodes, so a codestream it reads back exactly is a codestream; what the
//! two share is held elsewhere, by the standard's own numbers
//! (`jpx_annex_j.rs`, `src/jpx/tests/encode_tier1.rs`, `encode_tier2.rs` and
//! `analysis.rs`).

#[path = "jpx_support/bound.rs"]
mod bound;

use std::collections::BTreeSet;
use std::panic::resume_unwind;
use std::thread;

use bound::Bound;
use tinker_pdf_filters::{
    jp2_file, jpx_decode, jpx_decode_attributed, jpx_encode, jpx_header, JpxCoding, JpxColour,
    JpxContainer, JpxEncodeError, JpxGrid, JpxImage, JpxOptions, JpxProgression, JpxRefusal,
    JpxSource, JpxStep, JpxSteps, Limits,
};

// --- images ---------------------------------------------------------------

fn next(seed: &mut u64) -> u64 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    *seed
}

/// A generated image: its samples as values, interleaved.
#[derive(Clone)]
struct Picture {
    width: u32,
    height: u32,
    components: u16,
    precision: u8,
    signed: bool,
    values: Vec<i32>,
}

impl Picture {
    /// The least and the most a sample can be.
    fn range(&self) -> (i32, i32) {
        let half = 1 << (self.precision - 1);
        if self.signed {
            (-half, half - 1)
        } else {
            (0, 2 * half - 1)
        }
    }

    /// Slopes a component leans a different way on, a disc, and noise over a
    /// quarter of the range, with the range's two ends scattered through it:
    /// something in every sub-band, and coefficients as large as they come.
    fn generated(
        seed: &mut u64,
        (width, height): (u32, u32),
        components: u16,
        precision: u8,
        signed: bool,
    ) -> Picture {
        let mut picture = Picture {
            width,
            height,
            components,
            precision,
            signed,
            values: Vec::new(),
        };
        let (least, most) = picture.range();
        let span = i64::from(most) - i64::from(least) + 1;
        let (w, h) = (i64::from(width), i64::from(height));
        for y in 0..h {
            for x in 0..w {
                for c in 0..i64::from(components) {
                    let slope = if c % 2 == 0 {
                        (x + 1) * span / (w + 1)
                    } else {
                        (h - y) * span / (h + 1)
                    };
                    let (dx, dy) = (2 * x - w, 2 * y - h);
                    let disc = if dx * dx + dy * dy < w * h / 3 {
                        span / 5
                    } else {
                        0
                    };
                    let roll = next(seed);
                    let noise = (roll >> 8) as i64 % (span / 4 + 1);
                    let value = match roll % 61 {
                        0 => 0,
                        1 => span - 1,
                        _ => (slope + disc + noise).clamp(0, span - 1),
                    };
                    picture.values.push((value + i64::from(least)) as i32);
                }
            }
        }
        picture
    }

    /// The samples as [`JpxSource`] takes them.
    fn bytes(&self) -> Vec<u8> {
        if self.precision > 8 {
            self.values
                .iter()
                .flat_map(|&v| (v as u16).to_be_bytes())
                .collect()
        } else {
            self.values.iter().map(|&v| v as u8).collect()
        }
    }

    fn row_bytes(&self) -> usize {
        self.width as usize * usize::from(self.components) * if self.precision > 8 { 2 } else { 1 }
    }

    fn encode(&self, options: &JpxOptions) -> Result<Vec<u8>, JpxEncodeError> {
        let data = self.bytes();
        jpx_encode(
            &JpxSource {
                width: self.width,
                height: self.height,
                components: self.components,
                precision: self.precision,
                signed: self.signed,
                colour: match self.components {
                    1 => JpxColour::Greyscale,
                    3 => JpxColour::Srgb,
                    _ => JpxColour::Unstated,
                },
                stride: self.row_bytes(),
                data: &data,
            },
            options,
        )
    }
}

/// `codestream` decoded, with nothing to warn of.
fn decoded(codestream: &[u8], what: &str) -> JpxImage {
    let mut warnings = Vec::new();
    let image = jpx_decode(codestream, &Limits::new(1 << 28), &mut warnings)
        .unwrap_or_else(|e| panic!("{what}: does not decode: {e:?}, {warnings:?}"));
    assert!(warnings.is_empty(), "{what}: {warnings:?}");
    image
}

/// The samples a decode holds, as the values they were at `precision` bits.
///
/// `JpxImage` widens a sample to 8 or 16 bits over the full range,
/// `v (2^to - 1) / (2^from - 1)` to the nearest, with a signed one's half
/// range added first. No two values of the narrower range land on one of the
/// wider, so this is its inverse and an equality here is an equality there.
fn values_of(image: &JpxImage, precision: u8, signed: bool) -> Vec<i32> {
    let wide = image.precision == 16;
    assert_eq!(wide, precision > 8, "the output precision");
    let (from, to) = ((1u64 << precision) - 1, if wide { 65_535u64 } else { 255 });
    let half = if signed { 1i32 << (precision - 1) } else { 0 };
    let back = |v: u64| ((v * from + to / 2) / to) as i32 - half;
    if wide {
        image
            .samples
            .chunks_exact(2)
            .map(|b| back(u64::from(u16::from_be_bytes([b[0], b[1]]))))
            .collect()
    } else {
        image.samples.iter().map(|&b| back(u64::from(b))).collect()
    }
}

/// What a decode of `picture` under `options` holds once every coded sample
/// comes back as it went in: `picture` itself, unless a component is
/// subsampled.
///
/// Such a component is coded at its own points of the reference grid (B.2),
/// and a decode gives each grid point the sample at `floor(X / XRsiz)`,
/// `floor(Y / YRsiz)`, or the nearest of the tile's own where that one is
/// another tile's. `None` where a tile holds no sample of the component at
/// all, for which a codestream says nothing.
fn replicated(picture: &Picture, options: &JpxOptions) -> Vec<Option<i32>> {
    let (xo, yo) = options.grid.image_offset;
    let (tx, ty) = options.grid.tile_offset;
    let (tw, th) = options
        .grid
        .tile_size
        .unwrap_or((xo + picture.width - tx, yo + picture.height - ty));
    // The grid column (or row) a point's sample stands at, along one axis:
    // `image` is where the image area begins and ends, `tile` where the tile
    // grid begins and how long a tile is.
    let along = |at: u32, separation: u32, image: (u32, u32), tile: (u32, u32)| -> Option<u32> {
        let index = (at - tile.0) / tile.1;
        let (from, to) = (
            (tile.0 + index * tile.1).max(image.0),
            (tile.0 + (index + 1) * tile.1).min(image.1),
        );
        let (first, end) = (from.div_ceil(separation), to.div_ceil(separation));
        (first < end).then(|| (at / separation).clamp(first, end - 1) * separation)
    };
    let mut out = Vec::with_capacity(picture.values.len());
    for y in yo..yo + picture.height {
        for x in xo..xo + picture.width {
            for c in 0..usize::from(picture.components) {
                let (dx, dy) = options.subsampling.get(c).copied().unwrap_or((1, 1));
                let at = along(x, u32::from(dx), (xo, xo + picture.width), (tx, tw)).zip(along(
                    y,
                    u32::from(dy),
                    (yo, yo + picture.height),
                    (ty, th),
                ));
                out.push(at.map(|(x, y)| {
                    let pixel = (y - yo) as usize * picture.width as usize + (x - xo) as usize;
                    picture.values[pixel * usize::from(picture.components) + c]
                }));
            }
        }
    }
    assert!(
        !options.subsampling.is_empty()
            || out
                .iter()
                .copied()
                .eq(picture.values.iter().map(|&v| Some(v))),
        "nothing is subsampled, so nothing is replicated"
    );
    out
}

/// A reversible encode of `picture` under `options` decodes to exactly what
/// [`replicated`] says, and to `picture` itself where nothing is subsampled.
/// Returns what was written.
fn round_trips(picture: &Picture, options: &JpxOptions, what: &str) -> Vec<u8> {
    let written = picture
        .encode(options)
        .unwrap_or_else(|e| panic!("{what}: {e}"));
    let image = decoded(&written, what);
    assert_eq!(
        (image.width, image.height, u16::from(image.components)),
        (picture.width, picture.height, picture.components),
        "{what}"
    );
    let got = values_of(&image, picture.precision, picture.signed);
    let want = replicated(picture, options);
    assert_eq!(got.len(), want.len(), "{what}");
    for (k, (got, want)) in got.iter().zip(&want).enumerate() {
        if let Some(want) = want {
            assert_eq!(got, want, "{what}: sample {k}");
        }
    }
    written
}

/// The decode of `codestream` is `picture`, its shape and every sample.
fn assert_exact(codestream: &[u8], picture: &Picture, what: &str) {
    let image = decoded(codestream, what);
    assert_eq!(
        (image.width, image.height, u16::from(image.components)),
        (picture.width, picture.height, picture.components),
        "{what}"
    );
    let got = values_of(&image, picture.precision, picture.signed);
    if let Some(k) = got.iter().zip(&picture.values).position(|(a, b)| a != b) {
        panic!(
            "{what}: sample {k} of {} is {}, not {}",
            got.len(),
            got[k],
            picture.values[k]
        );
    }
    assert_eq!(got.len(), picture.values.len(), "{what}");
}

// --- what a codestream says of itself --------------------------------------

/// The codestream of what [`jpx_encode`] wrote: all of it, or what a JP2 file's
/// `jp2c` holds.
fn codestream_of(written: &[u8]) -> &[u8] {
    if written.starts_with(&[0xFF, 0x4F]) {
        return written;
    }
    let mut at = 0;
    loop {
        let length = [0, 1, 2, 3].map(|k| written[at + k]);
        let end = at + u32::from_be_bytes(length) as usize;
        if written[at + 4..at + 8] == *b"jp2c" {
            return &written[at + 8..end];
        }
        at = end;
    }
}

/// A main header's marker segments, SOC's successor to the last before SOT,
/// each its marker and its body after the length.
fn segments(codestream: &[u8]) -> Vec<(u16, &[u8])> {
    let word = |at: usize| u16::from_be_bytes([codestream[at], codestream[at + 1]]);
    assert_eq!(word(0), 0xFF4F, "SOC");
    let mut at = 2;
    let mut out = Vec::new();
    while word(at) != 0xFF90 {
        let length = usize::from(word(at + 2));
        out.push((word(at), &codestream[at + 4..at + 2 + length]));
        at += 2 + length;
    }
    out
}

/// The body of the main header's one segment of `marker`.
fn segment(codestream: &[u8], marker: u16) -> &[u8] {
    let of_it: Vec<&[u8]> = segments(codestream)
        .into_iter()
        .filter_map(|(m, body)| (m == marker).then_some(body))
        .collect();
    assert_eq!(of_it.len(), 1, "one segment of {marker:#06x}");
    of_it[0]
}

const COD: u16 = 0xFF52;
const QCD: u16 = 0xFF5C;

/// A QCD as A.6.4 lays it out.
#[derive(Debug, PartialEq)]
struct Quantisation {
    /// `Sqcd`'s three high bits.
    guard_bits: u8,
    /// And its five low ones, Table A.28's style.
    style: u8,
    /// Each `SPqcd`: Table A.29's exponent alone, or Table A.30's two.
    steps: Vec<(u8, u16)>,
}

impl Quantisation {
    fn of(codestream: &[u8]) -> Quantisation {
        let (sqcd, spqcd) = segment(codestream, QCD).split_first().expect("Sqcd");
        let style = sqcd & 0x1F;
        let steps = if style == 0 {
            spqcd.iter().map(|b| (b >> 3, 0)).collect()
        } else {
            spqcd
                .chunks_exact(2)
                .map(|b| (b[0] >> 3, u16::from_be_bytes([b[0], b[1]]) & 0x7FF))
                .collect()
        };
        Quantisation {
            guard_bits: sqcd >> 5,
            style,
            steps,
        }
    }

    /// The step in force in each sub-band of `levels` decompositions, F.3.1's
    /// order, in the scale of `Bound`. For the derived style (E-5):
    /// `exponent - levels + nb`, and the one mantissa.
    fn steps_in_force(&self, precision: u8, levels: u8) -> Vec<f64> {
        let step = |(exponent, mantissa)| bound::step(precision, exponent, mantissa);
        match self.style {
            1 => {
                let (exponent, mantissa) = self.steps[0];
                let mut out = vec![step((exponent, mantissa))];
                for nb in (1..=levels).rev() {
                    out.extend([step((exponent + nb - levels, mantissa)); 3]);
                }
                out
            }
            2 => self.steps.iter().copied().map(step).collect(),
            other => panic!("style {other} has no steps"),
        }
    }
}

/// The most each component's samples may be off by in a decode of
/// `codestream`, an irreversible encode of `picture`: [`Bound`]'s for the steps
/// it carries, and what the ICT makes of three of them where its COD signals
/// the component transform. A tile is no longer than the image, nor a
/// tile-component than its tile, so the image's extent serves for them all.
fn allowed(codestream: &[u8], picture: &Picture) -> Vec<i32> {
    // Table A.14 and A.15's fields: Scod, the order, two bytes of layers, the
    // component transform, the levels.
    let cod = segment(codestream, COD);
    let (transformed, levels) = (cod[4] == 1, cod[5]);
    let steps = Quantisation::of(codestream).steps_in_force(picture.precision, levels);
    let each =
        Bound::new(picture.precision, levels, (picture.width, picture.height)).component(&steps);
    let mut errors = vec![each; usize::from(picture.components)];
    if transformed {
        errors[..3].copy_from_slice(&bound::through_the_ict(picture.precision, [each; 3]));
    }
    errors.into_iter().map(bound::whole).collect()
}

/// What [`stays_within`] saw.
struct Within {
    /// What was written.
    written: Vec<u8>,
    /// The most any sample was allowed to be off by.
    allowed: i32,
    /// And the most one was.
    furthest: i32,
}

/// An irreversible encode of `picture` under `options` decodes to `picture`'s
/// shape, each sample within [`allowed`] of what [`replicated`] says.
fn stays_within(picture: &Picture, options: &JpxOptions, what: &str) -> Within {
    let written = picture
        .encode(options)
        .unwrap_or_else(|e| panic!("{what}: {e}"));
    let allowed = allowed(codestream_of(&written), picture);

    let image = decoded(&written, what);
    assert_eq!(
        (image.width, image.height, u16::from(image.components)),
        (picture.width, picture.height, picture.components),
        "{what}"
    );
    let got = values_of(&image, picture.precision, picture.signed);
    let want = replicated(picture, options);
    assert_eq!(got.len(), want.len(), "{what}");
    let mut furthest = 0;
    for (k, (got, want)) in got.iter().zip(&want).enumerate() {
        let Some(want) = want else { continue };
        let off = (got - want).abs();
        let allowed = allowed[k % allowed.len()];
        assert!(
            off <= allowed,
            "{what}: sample {k} is {got}, {off} from {want} and past {allowed}"
        );
        furthest = furthest.max(off);
    }
    Within {
        written,
        allowed: allowed.into_iter().max().unwrap_or(0),
        furthest,
    }
}

// --- the reversible path --------------------------------------------------

/// Odd sizes, and one-sample rows and columns.
const SIZES: [(u32, u32); 6] = [(1, 1), (1, 7), (5, 1), (13, 9), (33, 17), (67, 45)];

/// Table A.18's code-blocks at both ends of either exponent and both ends of
/// their sum.
const CODE_BLOCKS: [(u8, u8); 7] = [(6, 6), (2, 2), (10, 2), (2, 10), (3, 9), (5, 4), (4, 6)];

/// **A reversible encode decodes to its source, sample for sample**: one to
/// four components of every precision from one bit to sixteen, signed and
/// unsigned, at every size above, and one image of many code-blocks at each
/// precision, the levels and code-blocks turning over underneath.
#[test]
fn reversible_encodes_decode_exactly() {
    let mut images = Vec::new();
    for components in 1..=4u16 {
        for precision in 1..=16u8 {
            for signed in [false, true] {
                images.extend(SIZES.map(|size| (size, components, precision, signed)));
            }
        }
    }
    images.extend((1..=16).map(|precision| ((150, 131), 1, precision, precision % 3 == 0)));

    let mut seed = 0x4A50_5845_4E43_4F44;
    for (k, (size, components, precision, signed)) in images.into_iter().enumerate() {
        let options = JpxOptions {
            levels: [0, 1, 2, 3, 5, 6, 4][k % 7],
            code_block: CODE_BLOCKS[k % 13 % CODE_BLOCKS.len()],
            ..JpxOptions::default()
        };
        let what = format!(
            "{size:?}, {components} components of {precision} bits, signed {signed}, {options:?}"
        );
        let picture = Picture::generated(&mut seed, size, components, precision, signed);
        let codestream = picture
            .encode(&options)
            .unwrap_or_else(|e| panic!("{what}: {e}"));
        assert_exact(&codestream, &picture, &what);
    }
}

/// Table A.15's most levels, on an image that is one sample long before them,
/// and `MAX_JPX_COMPONENTS` of them.
#[test]
fn the_most_levels_and_the_most_components_decode_exactly() {
    let mut seed = 0x4D4F_5354_4C45_5645;
    let picture = Picture::generated(&mut seed, (21, 30), 3, 8, false);
    let options = JpxOptions {
        levels: 32,
        ..JpxOptions::default()
    };
    assert_exact(
        &picture.encode(&options).expect("32 levels"),
        &picture,
        "32 levels",
    );
    let picture = Picture::generated(&mut seed, (9, 5), 64, 12, false);
    assert_exact(
        &picture
            .encode(&JpxOptions::default())
            .expect("64 components"),
        &picture,
        "64 components",
    );
}

/// An image that decodes to nothing but zeros, and one that is all one value:
/// packets nothing is in.
#[test]
fn a_flat_image_is_empty_packets_and_decodes_exactly() {
    for value in [0, 128, 255] {
        let picture = Picture {
            width: 40,
            height: 30,
            components: 1,
            precision: 8,
            signed: false,
            values: vec![value; 1200],
        };
        let codestream = picture.encode(&JpxOptions::default()).expect("it encodes");
        assert_exact(&codestream, &picture, "a flat image");
        if value == 128 {
            // Level-shifted to zero, so nothing is coded: the six resolutions'
            // packets are B.10.3's one bit each, before EOC.
            assert_eq!(
                codestream[codestream.len() - 8..],
                [0, 0, 0, 0, 0, 0, 0xFF, 0xD9]
            );
        }
    }
}

/// **Two guard bits are not always enough for the 5/3.** Its filters' own
/// magnitudes sum to under four, which two hold, and each floor adds what a
/// sum does not count. In a one-bit image a floor is as large as a sample:
/// these nine by nine samples make a coefficient of 5 in the lowest sub-band,
/// whose exponent is 1, and `Mb = G` planes of two would hold 3 and no more.
#[test]
fn a_one_bit_image_past_two_guard_bits_decodes_exactly() {
    const ROWS: [&str; 9] = [
        "100100010",
        "111000000",
        "100101100",
        "001111101",
        "001100011",
        "111100111",
        "001110100",
        "001001111",
        "000100011",
    ];
    let picture = Picture {
        width: 9,
        height: 9,
        components: 1,
        precision: 1,
        signed: false,
        values: ROWS
            .iter()
            .flat_map(|row| row.bytes().map(|b| i32::from(b - b'0')))
            .collect(),
    };
    let codestream = picture
        .encode(&JpxOptions {
            levels: 3,
            ..JpxOptions::default()
        })
        .expect("it encodes");
    assert_exact(&codestream, &picture, "a one-bit image");
    let quantisation = Quantisation::of(&codestream);
    assert_eq!(
        quantisation.steps[0],
        (1, 0),
        "the lowest sub-band's exponent"
    );
    assert_eq!(quantisation.guard_bits, 3);
}

/// The bytes between a row and the next are the caller's and are not read:
/// two buffers that differ only there encode alike, at one byte a sample and
/// at two, and the last row needs none after it.
#[test]
fn a_padded_stride_is_not_read() {
    let mut seed = 0x5354_5249_4445_5354;
    for precision in [7, 13] {
        let picture = Picture::generated(&mut seed, (19, 11), 3, precision, true);
        let tight = picture.encode(&JpxOptions::default()).expect("it encodes");
        let row = picture.row_bytes();
        let stride = row + 5;
        for fill in [0x00, 0xFF] {
            let mut data = Vec::new();
            for line in picture.bytes().chunks(row) {
                data.extend_from_slice(line);
                data.resize(data.len() + 5, fill);
            }
            data.truncate(stride * 10 + row);
            let padded = jpx_encode(
                &JpxSource {
                    width: 19,
                    height: 11,
                    components: 3,
                    precision,
                    signed: true,
                    colour: JpxColour::Srgb,
                    stride,
                    data: &data,
                },
                &JpxOptions::default(),
            )
            .expect("it encodes");
            assert!(padded == tight, "{precision} bits, padded with {fill:#04x}");
        }
    }
}

// --- the irreversible path ------------------------------------------------

/// Expounded steps for `levels`, sub-band `k`'s exponent `exponent` or one or
/// two past it and its mantissa anywhere: no two neighbours alike, so a step
/// read for another band is a wrong one.
fn expounded(exponent: u8, levels: u8) -> JpxSteps {
    JpxSteps::Expounded(
        (0..=3 * u32::from(levels))
            .map(|k| JpxStep {
                exponent: (exponent + (k * 5 % 3) as u8).min(31),
                mantissa: (k * 709 % 2048) as u16,
            })
            .collect(),
    )
}

/// **An irreversible encode decodes to within the bound its own QCD gives**,
/// which `jpx_support/bound.rs` works out from the steps, the synthesis
/// filters and every rounding, and which nobody chose.
///
/// Grey and multi-component images at every level count Table A.15 has, in
/// both of Table A.28's styles, in steps from a sixty-fourth of a sample to
/// eight samples, at several precisions, signed and not.
#[test]
fn irreversible_encodes_decode_within_the_bound_the_test_computes() {
    let mut seed = 0x4952_5245_5645_5253;
    let mut ran = 0usize;
    for levels in 0..=32u8 {
        for (fine, style) in [(6i8, 0), (0, 1), (2, 0), (-3, 1)] {
            let precision = [8u8, 12, 5, 16, 1, 10][ran % 6];
            let exponent = (precision as i8 + fine).clamp(0, 31) as u8;
            let steps = if style == 0 {
                expounded(exponent, levels)
            } else {
                // (E-5) takes one from the exponent a resolution.
                JpxSteps::Derived(JpxStep {
                    exponent: (exponent + levels.min(5))
                        .max(levels.saturating_sub(1))
                        .min(31),
                    mantissa: (ran * 389 % 2048) as u16,
                })
            };
            let options = JpxOptions {
                coding: JpxCoding::Irreversible(steps),
                levels,
                code_block: CODE_BLOCKS[ran % CODE_BLOCKS.len()],
                ..JpxOptions::default()
            };
            let size = [(61, 47), (1, 90), (33, 34), (100, 1), (128, 65)][ran % 5];
            let components = [1, 3, 2, 1, 4][ran % 5];
            let picture = Picture::generated(&mut seed, size, components, precision, ran % 3 == 0);
            let what = format!("{size:?}, {components} of {precision} bits, {options:?}");
            stays_within(&picture, &options, &what);
            ran += 1;
        }
    }
    assert_eq!(ran, 33 * 4);
}

/// **The finest steps decode an eight-bit image exactly**, at none to five
/// levels, because the bound then has no room for a sample to move: every
/// rounding of both transforms together comes to under half a sample, and so
/// do they and the steps. And a coarser step is a coarser picture, so the
/// quantiser is what the difference between them is.
#[test]
fn the_finest_steps_decode_eight_bits_exactly_and_coarser_ones_do_not() {
    let mut seed = 0x4649_4E45_5354_4550;
    for levels in 0..=5u8 {
        let picture = Picture::generated(&mut seed, (75, 58), 1, 8, levels % 2 == 0);
        let mut previous = 0;
        for (exponent, exact) in [(31, true), (24, true), (8, false), (6, false), (4, false)] {
            let options = JpxOptions {
                coding: JpxCoding::Irreversible(expounded(exponent, levels)),
                levels,
                ..JpxOptions::default()
            };
            let what = format!("exponent {exponent}, {levels} levels");
            let Within {
                allowed, furthest, ..
            } = stays_within(&picture, &options, &what);
            assert_eq!(allowed == 0, exact, "{what}: {allowed} allowed");
            assert!(furthest >= previous, "{what}: {furthest} after {previous}");
            previous = furthest;
        }
        assert!(previous > 4, "{levels} levels: {previous} at the coarsest");
    }
}

/// **The QCD carries the steps asked for** (A.6.4): one exponent and mantissa
/// in the derived style, one a sub-band in the expounded one, each in Table
/// A.30's fields, under two guard bits. And the reversible path's carries
/// (E-10)'s exponents and no mantissa.
#[test]
fn the_qcd_carries_the_steps_asked_for() {
    let mut seed = 0x5143_445F_5354_4550;
    let picture = Picture::generated(&mut seed, (40, 40), 1, 8, false);
    let encoded = |coding: JpxCoding| {
        let options = JpxOptions {
            coding,
            levels: 2,
            ..JpxOptions::default()
        };
        Quantisation::of(&picture.encode(&options).expect("it encodes"))
    };
    for (exponent, mantissa) in [(9, 0), (31, 2047), (1, 1)] {
        assert_eq!(
            encoded(JpxCoding::Irreversible(JpxSteps::Derived(JpxStep {
                exponent,
                mantissa
            }))),
            Quantisation {
                guard_bits: 2,
                style: 1,
                steps: vec![(exponent, mantissa)],
            }
        );
    }
    let asked = [
        (0, 0),
        (31, 2047),
        (8, 1024),
        (17, 1),
        (1, 2046),
        (30, 512),
        (12, 777),
    ];
    assert_eq!(
        encoded(JpxCoding::Irreversible(JpxSteps::Expounded(
            asked
                .iter()
                .map(|&(exponent, mantissa)| JpxStep { exponent, mantissa })
                .collect()
        ))),
        Quantisation {
            guard_bits: 2,
            style: 2,
            steps: asked.to_vec(),
        }
    );
    assert_eq!(
        encoded(JpxCoding::Reversible),
        Quantisation {
            guard_bits: 2,
            style: 0,
            steps: [8, 9, 9, 10, 9, 9, 10].map(|e| (e, 0)).to_vec(),
        }
    );
}

// --- the component transforms ---------------------------------------------

/// **RGB through the RCT decodes exactly** (G.2, the reversible path's): at
/// every precision, signed and not, with components past the third left alone,
/// and with (E-10)'s extra bit for the chrominances in every exponent.
#[test]
fn rgb_through_the_rct_decodes_exactly() {
    let mut seed = 0x5247_425F_5F52_4354;
    for precision in 1..=16u8 {
        for (signed, components, levels) in [(false, 3, 3), (true, 5, 2), (false, 4, 0)] {
            let picture = Picture::generated(&mut seed, (39, 28), components, precision, signed);
            let options = JpxOptions {
                component_transform: true,
                levels,
                ..JpxOptions::default()
            };
            let what = format!("{components} components of {precision} bits, signed {signed}");
            let codestream = round_trips(&picture, &options, &what);
            assert_eq!(segment(&codestream, COD)[4], 1, "SGcod signals it");
            assert_eq!(
                Quantisation::of(&codestream).steps[0].0,
                precision + 1,
                "{what}"
            );
        }
    }
}

/// The signs that make a line's second high-pass coefficient at two levels of
/// the 5/3 as large as its samples let it be: those of the filter's own taps,
/// F.4.8.1's two steps worked through both levels, whose magnitudes sum to 2.5.
/// Outside them the sign is of no account.
const HIGHEST: [i32; 16] = [1, 1, 1, -1, -1, 1, 1, 1, -1, -1, 1, 1, 1, 1, 1, 1];

/// The high-pass and the low-pass half of one line's analysis.
type Halves = (Vec<i32>, Vec<i32>);

/// One line analysed by F.4.8.1's two steps.
fn analysed(line: &[i32]) -> Halves {
    let mut line = line.to_vec();
    let last = line.len() - 1;
    let at = |line: &[i32], k: isize| {
        let k = k.unsigned_abs();
        line[if k > last { 2 * last - k } else { k }]
    };
    for n in (1..line.len()).step_by(2) {
        let n = n as isize;
        line[n as usize] -= (at(&line, n - 1) + at(&line, n + 1)).div_euclid(2);
    }
    for n in (0..line.len()).step_by(2) {
        let n = n as isize;
        line[n as usize] += (at(&line, n - 1) + at(&line, n + 1) + 2).div_euclid(4);
    }
    let every = |from: usize| line.iter().skip(from).step_by(2).copied().collect();
    (every(1), every(0))
}

/// **A region of interest changes no sample of a lossless picture** (H.1).
///
/// A picture that is all region is coded in the planes it was, whatever its
/// shift `s`: Maxshift puts the `s` planes below them, none of which such a
/// codestream carries, and H.1's third step takes the first `Mb` as they are.
/// So an RGN marker for each component changes nothing a decode draws, of a
/// generated picture and of the one whose chrominance makes the largest
/// coefficient two levels can: blue against green in [`HIGHEST`]'s signs
/// along both axes, 6.25 times the RCT's nine bits, past the `2^(R + 2)` an
/// irreversible coefficient is held to.
#[test]
fn a_region_of_interest_over_a_lossless_picture_changes_no_sample() {
    let mut highest = Picture {
        width: 16,
        height: 16,
        components: 3,
        precision: 8,
        signed: false,
        values: Vec::new(),
    };
    let mut chrominance = Vec::new();
    for down in HIGHEST {
        let mut row = Vec::new();
        for across in HIGHEST {
            let blue = down * across > 0;
            let (green, blue) = if blue { (0, 255) } else { (255, 0) };
            highest.values.extend([128, green, blue]);
            row.push(blue - green);
        }
        chrominance.push(row);
    }
    // The largest of the second level's HH band, rows and then columns.
    let mut plane = chrominance;
    let mut largest = 0;
    for level in 0..2 {
        let by_row: Vec<Halves> = plane.iter().map(|row| analysed(row)).collect();
        let columns = |half: fn(&Halves) -> &Vec<i32>| -> Vec<Halves> {
            (0..half(&by_row[0]).len())
                .map(|x| {
                    let column: Vec<i32> = by_row.iter().map(|row| half(row)[x]).collect();
                    analysed(&column)
                })
                .collect()
        };
        if level == 1 {
            largest = columns(|row| &row.0)
                .iter()
                .flat_map(|(high, _)| high.iter().map(|v| v.abs()))
                .max()
                .expect("a band");
        }
        let low = columns(|row| &row.1);
        plane = (0..low[0].1.len())
            .map(|y| low.iter().map(|(_, low)| low[y]).collect())
            .collect();
    }
    assert!(largest > 1 << (8 + 2), "the largest is {largest}");

    let mut seed = 0x524F_495F_3533;
    for (name, picture) in [
        ("the largest coefficient", highest),
        (
            "generated",
            Picture::generated(&mut seed, (39, 28), 3, 8, false),
        ),
        (
            "sixteen bits",
            Picture::generated(&mut seed, (39, 28), 3, 16, true),
        ),
    ] {
        let options = JpxOptions {
            component_transform: true,
            levels: 2,
            ..JpxOptions::default()
        };
        let whole = round_trips(&picture, &options, name);
        let sot = whole
            .windows(4)
            .position(|bytes| bytes == [0xFF, 0x90, 0x00, 0x0A])
            .expect("a tile-part");
        for shift in [0u8, 1, 12, 37, 255] {
            let mut regions = whole[..sot].to_vec();
            for component in 0..3 {
                regions.extend([0xFF, 0x5E, 0x00, 0x05, component, 0x00, shift]);
            }
            regions.extend_from_slice(&whole[sot..]);
            assert_exact(&regions, &picture, &format!("{name}, a shift of {shift}"));
        }
    }
}

/// **RGB through the ICT decodes within the bound** (G.3, the irreversible
/// path's), which gains what the forward and the inverse transform each round
/// and combines the three components' errors by the inverse's rows.
#[test]
fn rgb_through_the_ict_decodes_within_the_bound() {
    let mut seed = 0x5247_425F_5F49_4354;
    for (k, precision) in [1u8, 4, 8, 8, 11, 16].into_iter().enumerate() {
        for (signed, components, levels) in [(false, 3, 5), (true, 4, 2), (false, 3, 0)] {
            for fine in [-3i8, 0, 4, 12] {
                let picture =
                    Picture::generated(&mut seed, (52, 37), components, precision, signed);
                let exponent = (precision as i8 + fine).clamp(0, 29) as u8;
                let options = JpxOptions {
                    coding: JpxCoding::Irreversible(expounded(exponent, levels)),
                    component_transform: true,
                    levels,
                    code_block: CODE_BLOCKS[k],
                    ..JpxOptions::default()
                };
                let what =
                    format!("signed {signed}, {components} of {precision} bits, {options:?}");
                stays_within(&picture, &options, &what);
            }
        }
    }
}

/// What a component transform is for: a grey picture held as red, green and
/// blue costs little more than its one component, either way round.
#[test]
fn a_grey_picture_through_a_component_transform_is_nearly_one_component() {
    let mut seed = 0x4752_4559_5F52_4742;
    let grey = Picture::generated(&mut seed, (90, 70), 1, 8, false);
    let rgb = Picture {
        components: 3,
        values: grey.values.iter().flat_map(|&v| [v; 3]).collect(),
        ..grey.clone()
    };
    for coding in [
        JpxCoding::Reversible,
        JpxCoding::Irreversible(expounded(9, 5)),
    ] {
        let of = |picture: &Picture, component_transform| {
            picture
                .encode(&JpxOptions {
                    coding: coding.clone(),
                    component_transform,
                    ..JpxOptions::default()
                })
                .expect("it encodes")
                .len()
        };
        let (one, three, transformed) = (of(&grey, false), of(&rgb, false), of(&rgb, true));
        assert!(three > 2 * one, "{one} bytes and {three}");
        // Two chrominances of nothing are an empty packet a resolution each.
        assert!(transformed < one + 100, "{one} bytes and {transformed}");
    }
}

// --- tiles and subsampled components --------------------------------------

/// Each tile-part of a codestream, `(Isot, TPsot, TNsot, its packets)`, to EOC.
fn tile_parts(codestream: &[u8]) -> Vec<(u16, u8, u8, &[u8])> {
    let word = |at: usize| u16::from_be_bytes([codestream[at], codestream[at + 1]]);
    let headers: usize = segments(codestream)
        .iter()
        .map(|(_, body)| body.len() + 4)
        .sum();
    let mut at = 2 + headers;
    let mut out = Vec::new();
    while word(at) != 0xFFD9 {
        assert_eq!((word(at), word(at + 2)), (0xFF90, 10), "SOT and Lsot");
        let psot = usize::from(word(at + 6)) << 16 | usize::from(word(at + 8));
        assert_eq!(word(at + 12), 0xFF93, "SOD");
        out.push((
            word(at + 4),
            codestream[at + 10],
            codestream[at + 11],
            &codestream[at + 14..at + psot],
        ));
        at += psot;
    }
    assert_eq!(at + 2, codestream.len(), "EOC and nothing after it");
    out
}

/// Image and tile grids, each an image's size, `XOsiz` and `YOsiz`, `XTsiz` and
/// `YTsiz`, and `XTOsiz` and `YTOsiz`.
type Pair = (u32, u32);
const GRIDS: [(Pair, Pair, Pair, Pair); 8] = [
    // Tiles that divide the image, and tiles that do not.
    ((64, 48), (0, 0), (16, 16), (0, 0)),
    ((61, 47), (0, 0), (20, 17), (0, 0)),
    // A last column of tiles one sample wide and a last row one high.
    ((65, 33), (0, 0), (32, 16), (0, 0)),
    // A first column one sample wide and a first row one high, each standing
    // at an odd coordinate: a line of one high-pass sample at every level.
    ((50, 40), (31, 15), (32, 16), (0, 0)),
    // An image offset and a tile offset, neither a multiple of anything.
    ((70, 52), (37, 21), (25, 19), (30, 10)),
    // Every tile one sample wide, at both parities, and every tile one high.
    ((9, 13), (3, 2), (1, 5), (3, 0)),
    ((13, 9), (2, 3), (5, 1), (0, 3)),
    // A tile larger than the image, begun before it.
    ((30, 20), (5, 5), (100, 100), (2, 3)),
];

/// **Every tile is coded on its own and every one decodes**: the grids above,
/// at none to four levels, with components at one separation and at several,
/// reversible exactly and irreversible within the bound.
#[test]
fn tiled_encodes_decode_exactly_and_within_the_bound() {
    let separations: [&[(u8, u8)]; 5] = [
        &[],
        &[(1, 1), (2, 2), (2, 2)],
        &[(2, 1), (1, 1), (1, 2)],
        &[(3, 2), (1, 3), (4, 5)],
        &[(2, 2), (2, 2), (2, 2)],
    ];
    let mut seed = 0x5449_4C45_535F_5F21;
    for (k, (size, image_offset, tile_size, tile_offset)) in GRIDS.into_iter().enumerate() {
        for (j, subsampling) in separations.into_iter().enumerate() {
            let levels = ((k + j) % 5) as u8;
            let precision = [8, 12, 5][(k + 2 * j) % 3];
            let picture = Picture::generated(&mut seed, size, 3, precision, j % 2 == 1);
            let options = JpxOptions {
                // One separation is what a component transform needs.
                component_transform: matches!(j, 0 | 4) && k % 2 == 0,
                levels,
                code_block: (3, 3),
                grid: JpxGrid {
                    image_offset,
                    tile_size: Some(tile_size),
                    tile_offset,
                },
                subsampling: subsampling.to_vec(),
                ..JpxOptions::default()
            };
            let what = format!("{size:?}, {precision} bits, {options:?}");
            let codestream = round_trips(&picture, &options, &what);

            // One tile-part a tile, in index order, each saying it is whole.
            let across = (image_offset.0 + size.0 - tile_offset.0).div_ceil(tile_size.0);
            let down = (image_offset.1 + size.1 - tile_offset.1).div_ceil(tile_size.1);
            let parts = tile_parts(&codestream);
            assert_eq!(parts.len() as u32, across * down, "{what}");
            for (t, &(isot, tpsot, tnsot, _)) in parts.iter().enumerate() {
                assert_eq!((usize::from(isot), tpsot, tnsot), (t, 0, 1), "{what}");
            }

            for fine in [-2i8, 3, 14] {
                let exponent = (precision as i8 + fine) as u8;
                let options = JpxOptions {
                    coding: JpxCoding::Irreversible(expounded(exponent, levels)),
                    ..options.clone()
                };
                stays_within(&picture, &options, &format!("{size:?}, {options:?}"));
            }
        }
    }
}

/// An image that stands away from the grid's origin in one tile, and one whose
/// components share no factor: the same samples as at the origin.
#[test]
fn an_offset_image_decodes_exactly_in_one_tile() {
    let mut seed = 0x4F46_4653_4554_5321;
    for image_offset in [(0, 0), (1, 0), (0, 1), (1, 1), (6, 3), (1000, 77)] {
        for tile_offset in [(0, 0), image_offset] {
            let picture = Picture::generated(&mut seed, (43, 38), 2, 8, false);
            let options = JpxOptions {
                levels: 4,
                grid: JpxGrid {
                    image_offset,
                    tile_size: None,
                    tile_offset,
                },
                ..JpxOptions::default()
            };
            let what = format!("{options:?}");
            let codestream = round_trips(&picture, &options, &what);
            assert_eq!(tile_parts(&codestream).len(), 1, "{what}");
        }
    }
}

/// **A.5.1's 65 535 tiles, and not one more**: 255 by 257 one-sample tiles are
/// exactly that many, each its own tile-part and the last of them `Isot`'s
/// 65 534, and 256 by 256 are one too many.
#[test]
fn a_grid_past_a_5_1s_65535_tiles_is_refused_by_name() {
    let mut seed = 0x3635_3533_355F_5F21;
    let options = JpxOptions {
        levels: 0,
        grid: JpxGrid {
            tile_size: Some((1, 1)),
            ..JpxGrid::default()
        },
        ..JpxOptions::default()
    };
    let most = Picture::generated(&mut seed, (255, 257), 1, 8, false);
    let codestream = most.encode(&options).expect("65 535 tiles");
    let parts = tile_parts(&codestream);
    assert_eq!(parts.len(), 65_535);
    for (t, (isot, _, _, packets)) in parts.into_iter().enumerate() {
        assert_eq!(usize::from(isot), t);
        // One sample is one packet: empty where it is the mid-grey the level
        // shift takes to zero, and a code-block's bytes otherwise.
        assert_eq!(packets == [0], most.values[t] == 128, "tile {t}");
    }

    let over = Picture::generated(&mut seed, (256, 256), 1, 8, false);
    assert_eq!(
        over.encode(&options),
        Err(JpxEncodeError::TooManyTiles {
            across: 256,
            down: 256
        })
    );
}

// --- precincts -------------------------------------------------------------

/// **A resolution divided into precincts decodes exactly**, from precincts of
/// one coefficient of the lowest sub-band, the smallest there are, to the
/// default: under code-blocks smaller than the precinct and larger, at an
/// origin and off it, in tiles, and with subsampled components, whose
/// precincts hold less of the image and are oftener partly empty.
#[test]
fn precinct_partitions_decode_exactly() {
    let partitions: [&[(u8, u8)]; 7] = [
        &[(0, 0), (1, 1), (1, 1)],
        &[(0, 3), (1, 4), (2, 1)],
        &[(2, 2), (3, 3), (4, 4)],
        &[(5, 1), (1, 5), (6, 6)],
        &[(3, 3), (15, 2), (2, 15)],
        &[(15, 15), (15, 15), (15, 15)],
        &[],
    ];
    let mut seed = 0x5052_4543_494E_4354;
    for (k, precincts) in partitions.into_iter().enumerate() {
        for (j, code_block) in [(2, 2), (4, 4), (6, 6), (2, 10)].into_iter().enumerate() {
            for (i, (image_offset, tile_size)) in
                [((0, 0), None), ((5, 3), None), ((7, 2), Some((19, 16)))]
                    .into_iter()
                    .enumerate()
            {
                let picture = Picture::generated(&mut seed, (45, 38), 3, 8, i == 1);
                let options = JpxOptions {
                    levels: 2,
                    code_block,
                    precincts: precincts.to_vec(),
                    grid: JpxGrid {
                        image_offset,
                        tile_size,
                        ..JpxGrid::default()
                    },
                    subsampling: if (i + j + k) % 2 == 0 {
                        vec![(1, 1), (2, 2), (3, 1)]
                    } else {
                        Vec::new()
                    },
                    ..JpxOptions::default()
                };
                let what = format!("{options:?}");
                let codestream = round_trips(&picture, &options, &what);

                // A.6.1: Scod's bit 0 and a byte a resolution, PPx in the low
                // four bits, or neither.
                let cod = segment(&codestream, COD);
                assert_eq!(cod[0], u8::from(!precincts.is_empty()), "{what}: Scod");
                let named: Vec<(u8, u8)> = cod[10..].iter().map(|b| (b & 15, b >> 4)).collect();
                assert_eq!(named, precincts, "{what}: SPcod");
            }
        }
    }
}

/// The irreversible path's bound does not depend on the partition, and nor do
/// its samples: what a precinct changes is which packet a code-block is in.
#[test]
fn precincts_change_no_sample_of_an_irreversible_decode() {
    let mut seed = 0x5341_4D45_5F39_5F37;
    let picture = Picture::generated(&mut seed, (61, 50), 1, 8, false);
    let of = |precincts: &[(u8, u8)]| {
        let options = JpxOptions {
            coding: JpxCoding::Irreversible(expounded(8, 2)),
            levels: 2,
            code_block: (2, 2),
            precincts: precincts.to_vec(),
            ..JpxOptions::default()
        };
        let codestream = stays_within(&picture, &options, "precincts").written;
        (codestream.len(), decoded(&codestream, "precincts").samples)
    };
    let (whole, samples) = of(&[]);
    for precincts in [[(2, 2), (3, 3), (3, 3)], [(5, 3), (4, 6), (5, 5)]] {
        let (length, divided) = of(&precincts);
        assert!(divided == samples, "{precincts:?}");
        assert!(length > whole, "a header a precinct");
    }
}

// --- quality layers -------------------------------------------------------

/// `codestream` with its COD saying `layers` and each tile-part `parts`'
/// `TNsot` and packets.
fn rebuilt(codestream: &[u8], layers: u16, parts: &[(u8, &[u8])]) -> Vec<u8> {
    let headers = 2 + segments(codestream)
        .iter()
        .map(|(_, body)| body.len() + 4)
        .sum::<usize>();
    let mut out = codestream[..headers].to_vec();
    // SGcod's layers are the third and fourth bytes of the COD's body.
    let cod = segments(codestream)
        .iter()
        .take_while(|(marker, _)| *marker != COD)
        .map(|(_, body)| body.len() + 4)
        .sum::<usize>()
        + 2
        + 4;
    out[cod + 2..cod + 4].copy_from_slice(&layers.to_be_bytes());
    for (t, (tnsot, data)) in parts.iter().enumerate() {
        out.extend_from_slice(&[0xFF, 0x90, 0, 10]);
        out.extend_from_slice(&(t as u16).to_be_bytes());
        out.extend_from_slice(&(data.len() as u32 + 14).to_be_bytes());
        out.extend_from_slice(&[0, *tnsot, 0xFF, 0x93]);
        out.extend_from_slice(data);
    }
    out.extend_from_slice(&[0xFF, 0xD9]);
    out
}

/// A codestream whose packets are in layer order, cut after its first `layers`
/// layers: what a reader who stopped there would have, and what a layer's
/// budget is of.
///
/// Where a tile's layers end is what the decoder says it is. The packets of a
/// tile consume its data exactly or it is refused, for want of a byte or for
/// one too many, so there is one length each tile reads at. Every other tile is
/// left blank while it is looked for, one part of two that did not arrive.
fn cut_after(codestream: &[u8], layers: u16) -> Vec<u8> {
    let whole: Vec<&[u8]> = tile_parts(codestream).iter().map(|part| part.3).collect();
    let ends: Vec<&[u8]> = (0..whole.len())
        .map(|t| {
            let (mut short, mut long) = (0, whole[t].len() + 1);
            while short < long {
                let middle = short + (long - short) / 2;
                let mut parts: Vec<(u8, &[u8])> = vec![(2, &[]); whole.len()];
                parts[t] = (1, &whole[t][..middle]);
                let alone = rebuilt(codestream, layers, &parts);
                match jpx_decode_attributed(&alone, &Limits::new(1 << 28)) {
                    Ok(_) => return &whole[t][..middle],
                    Err(JpxRefusal::Truncated(_)) => short = middle + 1,
                    Err(JpxRefusal::PacketLength) => long = middle,
                    Err(other) => panic!("tile {t} at {middle} bytes: {other:?}"),
                }
            }
            panic!("tile {t} reads as {layers} layers at no length");
        })
        .collect();
    let parts: Vec<(u8, &[u8])> = ends.into_iter().map(|data| (1, data)).collect();
    rebuilt(codestream, layers, &parts)
}

/// The squared error of a decode of `codestream` against `picture`.
fn squared_error(codestream: &[u8], picture: &Picture, what: &str) -> u64 {
    let got = values_of(
        &decoded(codestream, what),
        picture.precision,
        picture.signed,
    );
    got.iter()
        .zip(&picture.values)
        .map(|(got, want)| u64::from(got.abs_diff(*want)).pow(2))
        .sum()
}

/// **Every layer keeps the codestream cut after it within its budget, and the
/// whole codestream decodes as one of a single layer does**: one to eight
/// layers, reversible and irreversible, in one tile and in several, with a
/// component transform and with subsampled components.
///
/// A budget is also used: a layer that stopped far short of one would be within
/// it too. And a layer is worth having, the error falling at each.
#[test]
fn layered_encodes_meet_their_budgets_and_decode_alike() {
    let mut seed = 0x4C41_5945_5253_5F21;
    for layers in 1..=8usize {
        for (j, coding) in [
            JpxCoding::Reversible,
            JpxCoding::Irreversible(expounded(8, 3)),
        ]
        .into_iter()
        .enumerate()
        {
            let k = 2 * layers + j;
            let components = if k % 3 == 0 { 1 } else { 3 };
            let picture = Picture::generated(&mut seed, (90, 74), components, 8, k % 5 == 0);
            let single = JpxOptions {
                coding,
                component_transform: k % 3 == 1,
                levels: 3,
                code_block: (4, 4),
                grid: JpxGrid {
                    tile_size: (k % 4 == 1).then_some((50, 40)),
                    ..JpxGrid::default()
                },
                ..JpxOptions::default()
            };
            let what = format!("{layers} layers of {single:?}");
            let alone = picture.encode(&single).expect("one layer");
            // From a tenth of the bytes one layer takes, evenly up to them.
            let budgets: Vec<u64> = (1..layers as u64)
                .map(|l| alone.len() as u64 * (9 * l / layers as u64 + 1) / 10)
                .collect();
            let options = JpxOptions {
                layers: budgets.clone(),
                ..single
            };
            let codestream = if j == 0 {
                round_trips(&picture, &options, &what)
            } else {
                stays_within(&picture, &options, &what).written
            };
            let cod = segment(&codestream, COD);
            assert_eq!(cod[2..4], (layers as u16).to_be_bytes(), "SGcod");
            assert!(
                decoded(&codestream, &what).samples == decoded(&alone, &what).samples,
                "{what}: not the samples of one layer"
            );

            let mut error = u64::MAX;
            for (l, &budget) in budgets.iter().enumerate() {
                let cut = cut_after(&codestream, l as u16 + 1);
                let length = cut.len() as u64;
                assert!(
                    length <= budget,
                    "{what}: layer {l} is {length} of {budget}"
                );
                assert!(
                    length * 100 >= budget * 85,
                    "{what}: layer {l} is only {length} of {budget}"
                );
                let after = squared_error(&cut, &picture, &what);
                assert!(after < error, "{what}: layer {l} takes {error} to {after}");
                error = after;
            }
            assert!(
                squared_error(&codestream, &picture, &what) < error,
                "{what}: the last layer"
            );
        }
    }
}

/// The two ends of a budget. One that holds the headers and a byte a packet and
/// no more is met by packets nothing is in. One past the whole codestream takes
/// every pass that improves the image, so its layer alone decodes exactly, the
/// next has nothing to add, and the last is left the passes that take no error
/// away, such as a cleanup pass with nothing to clean up.
#[test]
fn a_layers_budget_may_hold_nothing_or_everything() {
    let mut seed = 0x4255_4447_4554_5321;
    let picture = Picture::generated(&mut seed, (50, 41), 2, 8, false);
    let of = |layers: Vec<u64>| {
        let options = JpxOptions {
            levels: 2,
            layers,
            ..JpxOptions::default()
        };
        picture.encode(&options)
    };
    let alone = of(vec![]).expect("one layer");
    // Two components of three resolutions, one precinct each.
    let packets = 6;
    let headers = alone.len() as u64 - tile_parts(&alone)[0].3.len() as u64;

    let nothing = headers + packets;
    let codestream = of(vec![nothing, nothing + packets, nothing + 2 * packets])
        .expect("three layers of nothing");
    assert_exact(&codestream, &picture, "three layers of nothing");
    for layers in 1..=3 {
        let cut = cut_after(&codestream, layers);
        assert_eq!(cut.len() as u64, headers + u64::from(layers) * packets);
    }
    assert_eq!(
        of(vec![nothing, nothing + packets - 1]),
        Err(JpxEncodeError::LayerBudget {
            layer: 1,
            budget: nothing + packets - 1,
            need: nothing + packets
        })
    );

    let everything = of(vec![u64::MAX, u64::MAX]).expect("a layer of everything");
    assert_exact(&everything, &picture, "a layer of everything");
    let first = cut_after(&everything, 1);
    assert_exact(&first, &picture, "the first layer of it alone");
    let second = cut_after(&everything, 2);
    assert_eq!(second.len(), first.len() + packets as usize);
    let left = everything.len() - second.len();
    assert!(
        left * 50 < alone.len(),
        "{left} bytes of {} left",
        alone.len()
    );
}

// --- progression orders ----------------------------------------------------

const PROGRESSIONS: [JpxProgression; 5] = [
    JpxProgression::Lrcp,
    JpxProgression::Rlcp,
    JpxProgression::Rpcl,
    JpxProgression::Pcrl,
    JpxProgression::Cprl,
];

/// **One image decodes to the same samples in each of the five progression
/// orders** (Table A.16), exactly when it is reversible: three components, two
/// of them subsampled, over tiles, precincts and layers off the grid's origin,
/// so that every one of the four axes an order nests has something in it.
///
/// The packets are the same packets, so the five codestreams are one length and
/// no two of them the same bytes.
#[test]
fn every_progression_order_decodes_alike() {
    let mut seed = 0x5052_4F47_5245_5353;
    let picture = Picture::generated(&mut seed, (93, 77), 3, 8, false);
    for coding in [
        JpxCoding::Reversible,
        JpxCoding::Irreversible(expounded(9, 2)),
    ] {
        let mut written: Vec<Vec<u8>> = Vec::new();
        let mut samples: Option<Vec<u8>> = None;
        for (value, progression) in (0u8..).zip(PROGRESSIONS) {
            let options = JpxOptions {
                coding: coding.clone(),
                levels: 2,
                code_block: (3, 3),
                precincts: vec![(3, 2), (3, 4), (5, 4)],
                progression,
                layers: vec![4000, 9000],
                grid: JpxGrid {
                    image_offset: (11, 6),
                    tile_size: Some((50, 45)),
                    tile_offset: (3, 6),
                },
                subsampling: vec![(1, 1), (2, 2), (4, 1)],
                ..JpxOptions::default()
            };
            let what = format!("{progression:?}, {coding:?}");
            let codestream = if coding == JpxCoding::Reversible {
                round_trips(&picture, &options, &what)
            } else {
                stays_within(&picture, &options, &what).written
            };
            assert_eq!(segment(&codestream, COD)[1], value, "SGcod's order");
            let got = decoded(&codestream, &what).samples;
            assert!(
                samples.get_or_insert_with(|| got.clone()) == &got,
                "{what}: not the samples of the first order"
            );
            written.push(codestream);
        }
        let lengths: BTreeSet<usize> = written.iter().map(Vec::len).collect();
        assert_eq!(lengths.len(), 1, "the same packets: {lengths:?}");
        let distinct: BTreeSet<Vec<u8>> = written.into_iter().collect();
        assert_eq!(distinct.len(), 5, "in an order of its own each");
    }
}

/// B.12.1.5 asks nothing of the separations, unlike B.12.1.3 and B.12.1.4, and
/// nor do the two orders that nest no position.
#[test]
fn separations_of_three_and_five_decode_in_the_orders_that_allow_them() {
    let mut seed = 0x5448_5245_455F_3521;
    let picture = Picture::generated(&mut seed, (70, 64), 3, 8, true);
    for progression in PROGRESSIONS {
        let options = JpxOptions {
            levels: 2,
            code_block: (2, 2),
            precincts: vec![(1, 1), (2, 3), (3, 2)],
            progression,
            subsampling: vec![(1, 2), (3, 1), (5, 6)],
            ..JpxOptions::default()
        };
        match progression {
            JpxProgression::Rpcl | JpxProgression::Pcrl => assert_eq!(
                picture.encode(&options),
                Err(JpxEncodeError::ProgressionSeparation { component: 1 })
            ),
            _ => {
                round_trips(&picture, &options, &format!("{progression:?}"));
            }
        }
    }
}

// --- the JP2 file ----------------------------------------------------------

/// **A JP2 file has Annex I's boxes where I.2.2 puts them**: the signature, the
/// file type and the header, byte for byte, then the bare codestream in `jp2c`.
/// `ihdr` says what the codestream's own SIZ does, and the decoder reports the
/// colour and the bare codestream's samples.
#[test]
fn a_jp2_file_carries_its_boxes_where_annex_i_puts_them() {
    let mut seed = 0x4A50_325F_424F_5845;
    for (components, precision, value, colour) in [
        (3u16, 8u8, 16u8, JpxColour::Srgb),
        (1, 8, 17, JpxColour::Greyscale),
        (1, 1, 17, JpxColour::Greyscale),
        (3, 16, 16, JpxColour::Srgb),
    ] {
        let picture = Picture::generated(&mut seed, (57, 300), components, precision, false);
        let bare = JpxOptions {
            component_transform: components == 3,
            levels: 2,
            grid: JpxGrid {
                image_offset: (4, 9),
                ..JpxGrid::default()
            },
            ..JpxOptions::default()
        };
        let codestream = picture.encode(&bare).expect("it encodes");
        let file = picture
            .encode(&JpxOptions {
                container: JpxContainer::Jp2,
                ..bare
            })
            .expect("it encodes");

        let mut want = Vec::new();
        // I.5.1, at 0: twelve bytes.
        want.extend_from_slice(b"\0\0\0\x0cjP  \x0d\x0a\x87\x0a");
        // I.5.2, at 12: twenty.
        want.extend_from_slice(b"\0\0\0\x14ftypjp2 \0\0\0\0jp2 ");
        // I.5.3, at 32: the header, forty-five bytes with its two boxes.
        want.extend_from_slice(b"\0\0\0\x2djp2h");
        // I.5.3.1, at 40: 300 high, 57 wide, the components, their depth less
        // one, compression type 7, and nothing unknown and no rights.
        want.extend_from_slice(b"\0\0\0\x16ihdr\0\0\x01\x2c\0\0\0\x39");
        want.extend_from_slice(&[0, components as u8, precision - 1, 7, 0, 0]);
        // I.5.3.3, at 62: enumerated, and Table I.10's value.
        want.extend_from_slice(b"\0\0\0\x0fcolr\x01\0\0\0\0\0");
        want.push(value);
        // I.5.4, at 77.
        want.extend_from_slice(&(codestream.len() as u32 + 8).to_be_bytes());
        want.extend_from_slice(b"jp2c");
        assert_eq!(file[..want.len()], want, "{components} of {precision} bits");
        assert_eq!(want.len(), 85);
        assert!(file[85..] == codestream, "the bare codestream");
        assert!(jp2_file(&codestream) == Some(file.clone()), "put in one");

        // `ihdr` against SIZ: Ysiz less YOsiz, Xsiz less XOsiz, Csiz, Ssiz.
        let siz = segment(&codestream, 0xFF51);
        let word = |at: usize| u32::from_be_bytes([siz[at], siz[at + 1], siz[at + 2], siz[at + 3]]);
        let ihdr = &file[48..62];
        assert_eq!(ihdr[..4], (word(6) - word(14)).to_be_bytes());
        assert_eq!(ihdr[4..8], (word(2) - word(10)).to_be_bytes());
        assert_eq!(ihdr[8..11], siz[34..37]);

        let header = jpx_header(&file, &Limits::new(1 << 28)).expect("its header reads");
        assert_eq!(header.colour, colour);
        assert_eq!((header.width, header.height), (57, 300));
        let image = decoded(&file, "a JP2 file");
        assert_eq!(image.colour, colour);
        let alone = decoded(&codestream, "its codestream");
        assert_eq!(alone.colour, JpxColour::Unstated);
        assert!(image.samples == alone.samples);
        assert_eq!(values_of(&image, precision, false), picture.values);
    }
}

/// A codestream that says less of itself than a JP2 file has to is put in none:
/// one of a number of components that names no colour, one whose samples are
/// signed or not all as deep, one cut short, and what is a JP2 file already.
#[test]
fn a_codestream_a_jp2_file_could_not_describe_is_put_in_none() {
    let mut seed = 0x4E4F_545F_4A50_3200;
    let mut coded = |components: u16, signed: bool| {
        let picture = Picture::generated(&mut seed, (20, 9), components, 8, signed);
        picture.encode(&JpxOptions::default()).expect("it encodes")
    };
    for components in [2, 4] {
        assert_eq!(jp2_file(&coded(components, false)), None, "{components}");
    }
    assert_eq!(jp2_file(&coded(1, true)), None, "signed");
    let whole = coded(3, false);
    // `Ssiz` of the second component, after thirty-six bytes that every SIZ has
    // from its length on and the three of the first (A.5.1).
    let siz = whole.windows(2).position(|m| m == [0xFF, 0x51]);
    let mut deeper = whole.clone();
    deeper[siz.expect("a SIZ") + 2 + 38 + 3] = 11;
    assert_eq!(jp2_file(&deeper), None, "of 8, 12 and 8 bits");
    assert_eq!(jp2_file(&whole[..60]), None, "cut short");
    let file = jp2_file(&whole).expect("a file");
    assert_eq!(jp2_file(&file), None, "a file already");
}

// --- every configuration ---------------------------------------------------

/// How many packets a layer of `picture` under `options` is: one for each
/// precinct of each resolution of each tile-component, by (B-7) to (B-12),
/// (B-14) and (B-16).
fn packets(picture: &Picture, options: &JpxOptions) -> u64 {
    let JpxGrid {
        image_offset: (left, top),
        tile_size,
        tile_offset: (tiles_left, tiles_top),
    } = options.grid;
    let (right, bottom) = (left + picture.width, top + picture.height);
    let (wide, high) = tile_size.unwrap_or((right - tiles_left, bottom - tiles_top));
    let mut count = 0;
    for y in (tiles_top..bottom).step_by(high as usize) {
        for x in (tiles_left..right).step_by(wide as usize) {
            let across = (x.max(left), (x + wide).min(right));
            let down = (y.max(top), (y + high).min(bottom));
            for c in 0..usize::from(picture.components) {
                let (dx, dy) = options.subsampling.get(c).copied().unwrap_or((1, 1));
                for r in 0..=options.levels {
                    let precinct = options.precincts.get(usize::from(r));
                    let (ppx, ppy) = precinct.copied().unwrap_or((15, 15));
                    // The precincts along one axis, from a tile's edges on it.
                    let along = |(from, to): (u32, u32), separation: u8, precinct: u8| {
                        let [from, to] = [from, to].map(|at| {
                            at.div_ceil(separation.into())
                                .div_ceil(1 << (options.levels - r))
                        });
                        if to > from {
                            u64::from(to.div_ceil(1 << precinct) - (from >> precinct))
                        } else {
                            0
                        }
                    };
                    count += along(across, dx, ppx) * along(down, dy, ppy);
                }
            }
        }
    }
    count
}

/// One configuration of the sweep, but for the wavelet and the layers: what its
/// picture is, and how it is written.
#[derive(Clone)]
struct Cell {
    components: u16,
    precision: u8,
    signed: bool,
    options: JpxOptions,
}

/// `cells` at every one of `values`: one more axis of a product.
fn at_each<V: Copy>(cells: &[Cell], values: &[V], set: impl Fn(&mut Cell, V)) -> Vec<Cell> {
    let at = |cell: &Cell, value| {
        let mut cell = cell.clone();
        set(&mut cell, value);
        cell
    };
    cells
        .iter()
        .flat_map(|cell| values.iter().map(move |&value| at(cell, value)))
        .collect()
}

/// The whole product of the axes below, each at every value it has here.
///
/// It is whole but where there is no such file: the two colours Table I.10 lets
/// a JP2 file name for a source here are of one component or three, unsigned.
fn cells() -> Vec<Cell> {
    let one = Cell {
        components: 1,
        precision: 8,
        signed: false,
        options: JpxOptions::default(),
    };
    let transformed = [
        (1, false),
        (2, false),
        (3, false),
        (3, true),
        (4, false),
        (4, true),
    ];
    let cells = at_each(&[one], &transformed, |cell, (components, transform)| {
        cell.components = components;
        cell.options.component_transform = transform;
    });
    let precisions = [(1, false), (8, false), (12, true), (16, false)];
    let cells = at_each(&cells, &precisions, |cell, (precision, signed)| {
        cell.precision = precision;
        cell.signed = signed;
    });
    let containers = [JpxContainer::Codestream, JpxContainer::Jp2];
    let mut cells = at_each(&cells, &containers, |cell, container| {
        cell.options.container = container;
    });
    cells.retain(|cell| match cell.options.container {
        JpxContainer::Codestream => true,
        JpxContainer::Jp2 => cell.components % 2 == 1 && !cell.signed,
    });
    let grids = [
        JpxGrid::default(),
        // Two tiles by two, the first of them cut short by the image's corner.
        JpxGrid {
            image_offset: (5, 3),
            tile_size: Some((10, 8)),
            tile_offset: (2, 1),
        },
    ];
    let cells = at_each(&cells, &grids, |cell, grid| cell.options.grid = grid);
    // None, some, and more than the image can be halved.
    let cells = at_each(&cells, &[0, 2, 5], |cell, levels| {
        cell.options.levels = levels;
    });
    let cells = at_each(&cells, &[false, true], |cell, divided| {
        cell.options.precincts = (0..=cell.options.levels)
            .filter(|_| divided)
            .map(|r| (2 + r % 2, 3 - r % 2))
            .collect();
    });
    let cells = at_each(&cells, &[(6, 6), (2, 3)], |cell, code_block| {
        cell.options.code_block = code_block;
    });
    at_each(&cells, &PROGRESSIONS, |cell, progression| {
        cell.options.progression = progression;
    })
}

/// Cell `number` through both wavelets, in one layer and in three: exactly
/// where it is reversible, and within the bound its own QCD gives where it is
/// not. Returns how many of each ran.
///
/// Its picture is the number's, and so is what no axis is of, the steps and
/// their style and the separations of components no transform ties together: a
/// cell that fails is the same one on its own.
fn decodes(number: usize, cell: &Cell) -> [usize; 2] {
    let Cell {
        components,
        precision,
        signed,
        ref options,
    } = *cell;
    let mut seed = 0x5357_4545_505F_5F21 ^ number as u64;
    let picture = Picture::generated(&mut seed, (17, 13), components, precision, signed);
    let turn = next(&mut seed) as usize;
    let options = JpxOptions {
        subsampling: if options.component_transform || turn % 2 == 0 {
            Vec::new()
        } else {
            [(1, 1), (2, 1), (1, 2), (4, 2)][..usize::from(components)].to_vec()
        },
        ..options.clone()
    };
    let exponent = (i32::from(precision) + [-2, 0, 3, 7][turn / 2 % 4]).clamp(0, 26) as u8;
    let steps = if turn / 8 % 2 == 0 {
        expounded(exponent, options.levels)
    } else {
        // (E-5) takes one from the exponent a resolution.
        JpxSteps::Derived(JpxStep {
            exponent: exponent + options.levels,
            mantissa: (turn >> 8) as u16 % 2048,
        })
    };

    let mut ran = [0; 2];
    for (coding, ran) in [JpxCoding::Reversible, JpxCoding::Irreversible(steps)]
        .into_iter()
        .zip(&mut ran)
    {
        let mut run = |layers: Vec<u64>| {
            let options = JpxOptions {
                coding: coding.clone(),
                layers,
                ..options.clone()
            };
            let what = format!(
                "cell {number}, {components} components of {precision} bits, signed {signed}, \
                 {options:?}"
            );
            *ran += 1;
            match coding {
                JpxCoding::Reversible => round_trips(&picture, &options, &what),
                JpxCoding::Irreversible(_) => stays_within(&picture, &options, &what).written,
            }
        };
        let written = run(Vec::new());

        // Two budgets, each a third of the packets' bytes past the one each
        // empty packet is.
        let codestream = codestream_of(&written);
        let parts = tile_parts(codestream);
        let packed = parts.iter().map(|part| part.3.len() as u64).sum::<u64>();
        let empty = packets(&picture, &options);
        let least = codestream.len() as u64 - packed + empty;
        let third = (packed - empty) / 3;
        run(vec![least + third, least + empty + 2 * third]);
    }
    ran
}

/// **Every configuration decodes through this crate's decoder**: the product
/// [`cells`] makes of components, precisions, containers, tiles, levels,
/// precincts, code-blocks and progression orders, through both wavelets, in one
/// layer and in three. None is skipped: one the encoder refuses fails, and so
/// does a product that is not all here.
#[test]
fn every_configuration_decodes_through_the_in_tree_decoder_within_its_bound() {
    let cells = cells();
    // Six ways to have components at four precisions, and the three of odd
    // counts at the three unsigned ones in a JP2 file too.
    assert_eq!(cells.len(), (6 * 4 + 3 * 3) * 2 * 3 * 2 * 2 * 5);

    // Thread `k` of `threads` takes cells `k`, `k + threads`, … and this one is
    // the first.
    let threads = thread::available_parallelism().map_or(1, usize::from);
    let share = |k: usize| {
        let mut ran = [0; 2];
        for (number, cell) in cells.iter().enumerate().skip(k).step_by(threads) {
            let [exact, within] = decodes(number, cell);
            ran = [ran[0] + exact, ran[1] + within];
        }
        ran
    };
    let [exact, within] = thread::scope(|scope| {
        let share = &share;
        let others: Vec<_> = (1..threads)
            .map(|k| scope.spawn(move || share(k)))
            .collect();
        let mut ran = share(0);
        for other in others {
            let [exact, within] = other.join().unwrap_or_else(|panic| resume_unwind(panic));
            ran = [ran[0] + exact, ran[1] + within];
        }
        ran
    });
    println!("RAN {exact} reversible configurations and {within} irreversible ones");
    assert_eq!([exact, within], [2 * cells.len(); 2]);
}

// --- refusals -------------------------------------------------------------

/// The refusal's name. No wildcard: a variant added to the enum does not
/// compile here until it has one, and does not pass below until it fires.
fn name(error: &JpxEncodeError) -> &'static str {
    match error {
        JpxEncodeError::BadDimensions { .. } => "BadDimensions",
        JpxEncodeError::BadComponents(_) => "BadComponents",
        JpxEncodeError::BadPrecision(_) => "BadPrecision",
        JpxEncodeError::ShortStride { .. } => "ShortStride",
        JpxEncodeError::ShortData { .. } => "ShortData",
        JpxEncodeError::SampleOutOfRange { .. } => "SampleOutOfRange",
        JpxEncodeError::BadLevels(_) => "BadLevels",
        JpxEncodeError::BadCodeBlock { .. } => "BadCodeBlock",
        JpxEncodeError::PrecinctCount { .. } => "PrecinctCount",
        JpxEncodeError::BadPrecinct { .. } => "BadPrecinct",
        JpxEncodeError::PastGrid { .. } => "PastGrid",
        JpxEncodeError::BadTileSize { .. } => "BadTileSize",
        JpxEncodeError::BadTileOffset { .. } => "BadTileOffset",
        JpxEncodeError::TooManyTiles { .. } => "TooManyTiles",
        JpxEncodeError::SubsamplingCount { .. } => "SubsamplingCount",
        JpxEncodeError::BadSubsampling { .. } => "BadSubsampling",
        JpxEncodeError::TransformComponents(_) => "TransformComponents",
        JpxEncodeError::TransformSeparations => "TransformSeparations",
        JpxEncodeError::BadStep { .. } => "BadStep",
        JpxEncodeError::StepCount { .. } => "StepCount",
        JpxEncodeError::DerivedExponent { .. } => "DerivedExponent",
        JpxEncodeError::ProgressionSeparation { .. } => "ProgressionSeparation",
        JpxEncodeError::TooManyLayers(_) => "TooManyLayers",
        JpxEncodeError::LayerBelowLast { .. } => "LayerBelowLast",
        JpxEncodeError::LayerBudget { .. } => "LayerBudget",
        JpxEncodeError::TooManyCodeBlocks => "TooManyCodeBlocks",
        JpxEncodeError::UnnamedColour(_) => "UnnamedColour",
        JpxEncodeError::ColourComponents { .. } => "ColourComponents",
        JpxEncodeError::SignedColour => "SignedColour",
        JpxEncodeError::TileTooLong { .. } => "TileTooLong",
    }
}

const REFUSALS: [&str; 30] = [
    "BadDimensions",
    "BadComponents",
    "BadPrecision",
    "ShortStride",
    "ShortData",
    "SampleOutOfRange",
    "BadLevels",
    "BadCodeBlock",
    "PrecinctCount",
    "BadPrecinct",
    "PastGrid",
    "BadTileSize",
    "BadTileOffset",
    "TooManyTiles",
    "SubsamplingCount",
    "BadSubsampling",
    "TransformComponents",
    "TransformSeparations",
    "BadStep",
    "StepCount",
    "DerivedExponent",
    "ProgressionSeparation",
    "TooManyLayers",
    "LayerBelowLast",
    "LayerBudget",
    "TooManyCodeBlocks",
    "UnnamedColour",
    "ColourComponents",
    "SignedColour",
    "TileTooLong",
];

/// **Every refusal fires, by its own name and with its own figures**, each
/// from a call that encodes but for the one thing wrong with it.
///
/// All but one. `TileTooLong` needs four gigabytes of packets, and
/// `src/jpx/tests/encode.rs` asks the function that decides it instead.
#[test]
fn every_refusal_fires_by_its_own_name() {
    let raster = vec![7u8; 4 * 3 * 2];
    let good = JpxSource {
        width: 4,
        height: 3,
        components: 2,
        precision: 8,
        signed: false,
        colour: JpxColour::Unstated,
        stride: 8,
        data: &raster,
    };
    let defaults = JpxOptions::default();
    jpx_encode(&good, &defaults).expect("the call the others differ from encodes");
    // A sample past seven bits in one byte, and one past twelve in two.
    let (mut high, mut low) = (vec![7u8; 24], vec![0u8; 48]);
    high[2 * (4 + 2) + 1] = 0x80;
    low[2 * (2 * (2 * 4 + 1))] = 0xF7;

    // Two levels, so seven sub-bands, in the steps named.
    let quantised = |steps: JpxSteps| JpxOptions {
        coding: JpxCoding::Irreversible(steps),
        levels: 2,
        ..JpxOptions::default()
    };
    let fine = JpxStep {
        exponent: 9,
        mantissa: 0,
    };
    let with_fifth = |step: JpxStep| {
        let mut steps = vec![fine; 7];
        steps[5] = step;
        quantised(JpxSteps::Expounded(steps))
    };

    // The image from (9, 4), so to (13, 7), over the tile grid named.
    let on_grid = |tile_size: Option<(u32, u32)>, tile_offset: (u32, u32)| JpxOptions {
        grid: JpxGrid {
            image_offset: (9, 4),
            tile_size,
            tile_offset,
        },
        ..JpxOptions::default()
    };
    let separated = |subsampling: &[(u8, u8)]| JpxOptions {
        subsampling: subsampling.to_vec(),
        ..JpxOptions::default()
    };
    jpx_encode(&good, &on_grid(Some((5, 5)), (5, 0))).expect("a legal grid");
    let divided = |precincts: &[(u8, u8)]| JpxOptions {
        levels: 1,
        precincts: precincts.to_vec(),
        ..JpxOptions::default()
    };
    jpx_encode(&good, &divided(&[(0, 0), (1, 15)])).expect("legal precincts");

    let layered = |layers: Vec<u64>| JpxOptions {
        layers,
        ..JpxOptions::default()
    };
    // SOC, a SIZ of two components, a QCD of sixteen exponents, a COD, a tile-
    // part's fourteen bytes and EOC; and two components of six packets.
    let (headers, packets) = (2 + 46 + 21 + 14 + 14 + 2, 12);
    jpx_encode(&good, &layered(vec![headers + packets])).expect("a budget that holds them");

    let in_a_file = JpxOptions {
        container: JpxContainer::Jp2,
        ..JpxOptions::default()
    };

    let wide = 1 << 25;
    let cases: Vec<(JpxSource<'_>, JpxOptions, JpxEncodeError)> = vec![
        (
            JpxSource { width: 0, ..good },
            defaults.clone(),
            JpxEncodeError::BadDimensions {
                width: 0,
                height: 3,
            },
        ),
        (
            JpxSource { height: 0, ..good },
            defaults.clone(),
            JpxEncodeError::BadDimensions {
                width: 4,
                height: 0,
            },
        ),
        (
            JpxSource {
                components: 0,
                ..good
            },
            defaults.clone(),
            JpxEncodeError::BadComponents(0),
        ),
        (
            JpxSource {
                components: 65,
                ..good
            },
            defaults.clone(),
            JpxEncodeError::BadComponents(65),
        ),
        (
            JpxSource {
                precision: 0,
                ..good
            },
            defaults.clone(),
            JpxEncodeError::BadPrecision(0),
        ),
        (
            JpxSource {
                precision: 17,
                ..good
            },
            defaults.clone(),
            JpxEncodeError::BadPrecision(17),
        ),
        (
            JpxSource { stride: 7, ..good },
            defaults.clone(),
            JpxEncodeError::ShortStride {
                stride: 7,
                row_bytes: 8,
            },
        ),
        (
            JpxSource {
                precision: 9,
                stride: 15,
                ..good
            },
            defaults.clone(),
            JpxEncodeError::ShortStride {
                stride: 15,
                row_bytes: 16,
            },
        ),
        (
            JpxSource {
                data: &raster[..23],
                ..good
            },
            defaults.clone(),
            JpxEncodeError::ShortData { have: 23, need: 24 },
        ),
        (
            JpxSource {
                precision: 7,
                data: &high,
                ..good
            },
            defaults.clone(),
            JpxEncodeError::SampleOutOfRange {
                x: 2,
                y: 1,
                component: 1,
                value: 128,
            },
        ),
        (
            JpxSource {
                precision: 12,
                signed: true,
                stride: 16,
                data: &low,
                ..good
            },
            defaults.clone(),
            JpxEncodeError::SampleOutOfRange {
                x: 1,
                y: 2,
                component: 0,
                value: -2304,
            },
        ),
        (
            good,
            JpxOptions {
                levels: 33,
                ..defaults.clone()
            },
            JpxEncodeError::BadLevels(33),
        ),
        (
            good,
            JpxOptions {
                code_block: (1, 6),
                ..defaults.clone()
            },
            JpxEncodeError::BadCodeBlock {
                width: 1,
                height: 6,
            },
        ),
        (
            good,
            JpxOptions {
                code_block: (2, 11),
                ..defaults.clone()
            },
            JpxEncodeError::BadCodeBlock {
                width: 2,
                height: 11,
            },
        ),
        (
            good,
            JpxOptions {
                code_block: (7, 6),
                ..defaults.clone()
            },
            JpxEncodeError::BadCodeBlock {
                width: 7,
                height: 6,
            },
        ),
        (
            good,
            divided(&[(4, 4)]),
            JpxEncodeError::PrecinctCount { have: 1, need: 2 },
        ),
        (
            good,
            divided(&[(4, 16), (4, 4)]),
            JpxEncodeError::BadPrecinct {
                resolution: 0,
                width: 4,
                height: 16,
            },
        ),
        (
            good,
            divided(&[(0, 0), (0, 4)]),
            JpxEncodeError::BadPrecinct {
                resolution: 1,
                width: 0,
                height: 4,
            },
        ),
        (
            good,
            JpxOptions {
                grid: JpxGrid {
                    image_offset: (0, u32::MAX - 2),
                    ..JpxGrid::default()
                },
                ..defaults.clone()
            },
            JpxEncodeError::PastGrid {
                offset: (0, u32::MAX - 2),
            },
        ),
        (
            good,
            on_grid(Some((0, 5)), (5, 0)),
            JpxEncodeError::BadTileSize {
                width: 0,
                height: 5,
            },
        ),
        (
            // (B-3): the tile grid begins a row below the image.
            good,
            on_grid(Some((5, 5)), (5, 5)),
            JpxEncodeError::BadTileOffset { offset: (5, 5) },
        ),
        (
            // (B-4): the first tile is columns 4 to 8, and the image starts at 9.
            good,
            on_grid(Some((5, 5)), (4, 0)),
            JpxEncodeError::BadTileOffset { offset: (4, 0) },
        ),
        (
            JpxSource {
                width: 1 << 17,
                height: 1,
                stride: 1 << 18,
                ..good
            },
            JpxOptions {
                grid: JpxGrid {
                    tile_size: Some((1, 1)),
                    ..JpxGrid::default()
                },
                ..defaults.clone()
            },
            JpxEncodeError::TooManyTiles {
                across: 1 << 17,
                down: 1,
            },
        ),
        (
            good,
            separated(&[(1, 1)]),
            JpxEncodeError::SubsamplingCount { have: 1, need: 2 },
        ),
        (
            good,
            separated(&[(1, 1), (2, 0)]),
            JpxEncodeError::BadSubsampling { component: 1 },
        ),
        (
            good,
            JpxOptions {
                component_transform: true,
                ..defaults.clone()
            },
            JpxEncodeError::TransformComponents(2),
        ),
        (
            JpxSource {
                width: 2,
                components: 3,
                ..good
            },
            JpxOptions {
                component_transform: true,
                ..separated(&[(1, 1), (1, 1), (1, 2)])
            },
            JpxEncodeError::TransformSeparations,
        ),
        (
            good,
            with_fifth(JpxStep {
                exponent: 32,
                mantissa: 0,
            }),
            JpxEncodeError::BadStep {
                band: 5,
                exponent: 32,
                mantissa: 0,
            },
        ),
        (
            good,
            with_fifth(JpxStep {
                exponent: 31,
                mantissa: 2048,
            }),
            JpxEncodeError::BadStep {
                band: 5,
                exponent: 31,
                mantissa: 2048,
            },
        ),
        (
            good,
            quantised(JpxSteps::Derived(JpxStep {
                exponent: 255,
                mantissa: 0,
            })),
            JpxEncodeError::BadStep {
                band: 0,
                exponent: 255,
                mantissa: 0,
            },
        ),
        (
            good,
            quantised(JpxSteps::Expounded(vec![fine; 6])),
            JpxEncodeError::StepCount { have: 6, need: 7 },
        ),
        (
            good,
            quantised(JpxSteps::Derived(JpxStep {
                exponent: 0,
                mantissa: 9,
            })),
            JpxEncodeError::DerivedExponent {
                exponent: 0,
                levels: 2,
            },
        ),
        (
            good,
            JpxOptions {
                progression: JpxProgression::Pcrl,
                ..separated(&[(2, 8), (1, 6)])
            },
            JpxEncodeError::ProgressionSeparation { component: 1 },
        ),
        (
            good,
            layered(vec![0; 65_535]),
            JpxEncodeError::TooManyLayers(65_536),
        ),
        (
            good,
            layered(vec![400, 400, 399]),
            JpxEncodeError::LayerBelowLast { layer: 2 },
        ),
        (
            good,
            layered(vec![headers + packets - 1]),
            JpxEncodeError::LayerBudget {
                layer: 0,
                budget: headers + packets - 1,
                need: headers + packets,
            },
        ),
        (
            // A packet a sample a layer: 2 304 precincts of 2 000 layers.
            JpxSource {
                width: 48,
                height: 48,
                components: 1,
                stride: 48,
                ..good
            },
            JpxOptions {
                levels: 0,
                precincts: vec![(0, 0)],
                ..layered(vec![u64::MAX; 1_999])
            },
            JpxEncodeError::TooManyCodeBlocks,
        ),
        (
            // Precincts two columns wide at one resolution and four rows of the
            // grid high at the other: few of either, and 2^23 places to look
            // for one at.
            JpxSource {
                width: 8192,
                height: 8192,
                ..good
            },
            JpxOptions {
                progression: JpxProgression::Rpcl,
                ..divided(&[(15, 1), (1, 15)])
            },
            JpxEncodeError::TooManyCodeBlocks,
        ),
        (
            // The same in an order that does not look: it is the raster, which
            // is not there, that is wrong.
            JpxSource {
                width: 8192,
                height: 8192,
                ..good
            },
            divided(&[(15, 1), (1, 15)]),
            JpxEncodeError::ShortStride {
                stride: 8,
                row_bytes: 16_384,
            },
        ),
        (
            // Two components that say nothing of themselves, and two that say
            // they are three.
            good,
            in_a_file.clone(),
            JpxEncodeError::UnnamedColour(JpxColour::Unstated),
        ),
        (
            JpxSource {
                colour: JpxColour::Srgb,
                ..good
            },
            in_a_file.clone(),
            JpxEncodeError::ColourComponents {
                colour: JpxColour::Srgb,
                components: 2,
            },
        ),
        (
            JpxSource {
                colour: JpxColour::Greyscale,
                components: 1,
                signed: true,
                ..good
            },
            in_a_file.clone(),
            JpxEncodeError::SignedColour,
        ),
        (
            // One row of 2^25 samples is about 2^23 code-blocks four wide.
            JpxSource {
                width: wide,
                height: 1,
                components: 1,
                stride: wide as usize,
                ..good
            },
            JpxOptions {
                code_block: (2, 2),
                ..defaults
            },
            JpxEncodeError::TooManyCodeBlocks,
        ),
    ];

    let mut fired = BTreeSet::from(["TileTooLong"]);
    for (source, options, want) in &cases {
        let got = jpx_encode(source, options).expect_err(name(want));
        assert_eq!(got, *want);
        assert!(!got.to_string().is_empty());
        fired.insert(name(&got));
    }
    assert_eq!(
        fired,
        BTreeSet::from(REFUSALS),
        "a refusal no case above reaches"
    );
}
