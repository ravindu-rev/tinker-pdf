//! `jpx_encode`, read back by this crate's own decoder.
//!
//! What a round trip is worth here is stated in
//! `docs/design/jpx-encoder.md`, "What holds it, and what does not". The
//! decoder is held by T.800's worked examples and by committed reference
//! decodes, so a codestream it reads back exactly is a codestream; what the
//! two share is held elsewhere, by the standard's own numbers
//! (`jpx_annex_j.rs`, `src/jpx/tests/encode_tier1.rs`, `encode_tier2.rs` and
//! `analysis.rs`).

use std::collections::BTreeSet;

use tinker_pdf_filters::{
    jpx_decode, jpx_encode, JpxEncodeError, JpxImage, JpxOptions, JpxSource, Limits,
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
    // QCD follows SIZ: SOC, the marker, 41 bytes, the marker and its length.
    assert_eq!(codestream[45..47], [0xFF, 0x5C], "QCD");
    assert_eq!(codestream[49] >> 5, 3, "three guard bits");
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
        JpxEncodeError::TooManyCodeBlocks => "TooManyCodeBlocks",
        JpxEncodeError::TileTooLong { .. } => "TileTooLong",
    }
}

const REFUSALS: [&str; 10] = [
    "BadDimensions",
    "BadComponents",
    "BadPrecision",
    "ShortStride",
    "ShortData",
    "SampleOutOfRange",
    "BadLevels",
    "BadCodeBlock",
    "TooManyCodeBlocks",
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
        stride: 8,
        data: &raster,
    };
    let defaults = JpxOptions::default();
    jpx_encode(&good, &defaults).expect("the call the others differ from encodes");
    // A sample past seven bits in one byte, and one past twelve in two.
    let (mut high, mut low) = (vec![7u8; 24], vec![0u8; 48]);
    high[2 * (4 + 2) + 1] = 0x80;
    low[2 * (2 * (2 * 4 + 1))] = 0xF7;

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
                ..defaults
            },
            JpxEncodeError::BadLevels(33),
        ),
        (
            good,
            JpxOptions {
                code_block: (1, 6),
                ..defaults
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
                ..defaults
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
                ..defaults
            },
            JpxEncodeError::BadCodeBlock {
                width: 7,
                height: 6,
            },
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
