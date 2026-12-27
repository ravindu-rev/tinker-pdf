//! Ruling 4 for encoders nothing above this crate calls yet: the same picture
//! is the same bytes on every target.
//!
//! The encoders that the facade writes documents with are pinned by its
//! `tests/determinism.rs`, and this is in that file's register. What each hashes
//! is held to decode to its picture first, so an encoder that stops writing the
//! picture fails rather than becomes the pin; and where a pin moves, either the
//! encoder was changed, which its own tests hold, and the value is recorded
//! again in that change, or two targets disagree, which is a bug the value is
//! the only evidence of.
//!
//! The digest is [`xxh64`], which is this crate's own: what it stands against is
//! arithmetic a target rounds in its own way, not a choice of input.

use tinker_pdf_filters::{
    jxr_decode, jxr_encode, webp_decode, webp_encode_lossless, xxh64, JxrBandQuantizers,
    JxrChannels, JxrCoding, JxrOptions, JxrOrder, JxrOverlap, JxrQuantizers, JxrSource, JxrTiles,
    Limits, WebpEffort, WebpLosslessOptions, WebpSamples, WebpSource,
};

/// What [`webp_encoding_is_stable_across_targets`] hashes: the files of three
/// pictures at each effort, recorded from the first target it runs on, which
/// prints the lines to paste, and held on every other.
const WEBP_ENCODINGS: [(&str, u64); 9] = [
    ("a page, Fast", 0x08cda5e8ee3c9784),
    ("a page, Ratio", 0x08cda5e8ee3c9784),
    ("a page, Dense", 0xb17f080bd0f90a19),
    ("slopes, Fast", 0x9b54cab82ecc37c6),
    ("slopes, Ratio", 0x92115a1b3bf80f89),
    ("slopes, Dense", 0x92115a1b3bf80f89),
    ("a palette, Fast", 0x9f89851821bc65e5),
    ("a palette, Ratio", 0x1302b8f65cba845a),
    ("a palette, Dense", 0x90d2bb175199a0fe),
];

/// The sides of each of the pictures.
const SIDES: (usize, usize) = (72, 56);

/// Numbers below a bound, one after another.
fn draws(seed: u32) -> impl FnMut(u32) -> u32 {
    let mut state = seed;
    move |bound| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        (state >> 8) % bound
    }
}

/// Shapes that come back on white, and slopes whose colours go together with a
/// little noise, each its own way, with an alpha over some of one.
fn page() -> Vec<[u8; 4]> {
    let mut draw = draws(0x2545_F491);
    let shape: Vec<u32> = (0..48).map(|_| draw(0x40)).collect();
    let (width, height) = SIDES;
    let pixels = (0..width * height).map(|at| {
        let (x, y) = (at % width, at / width);
        let byte = |value: usize| (value % 256) as u8;
        if y >= 36 {
            let light = 60 + x + 2 * (y - 36) + draw(5) as usize;
            let blue = 255 - light + draw(4) as usize;
            return [byte(light * 5 / 4), byte(light), byte(blue), 255];
        }
        if x >= 40 {
            let light = 3 * x + 2 * y;
            let noise = draw(3) as usize;
            let alpha = if x + y > 90 {
                byte(255 - light / 3)
            } else {
                255
            };
            return [
                byte(light),
                byte(light * 7 / 8 + noise),
                byte(light / 2 + 30),
                alpha,
            ];
        }
        match (x % 10, y % 10) {
            (left, down) if left < 8 && down < 6 && (x / 10 + y / 10) % 4 != 1 => {
                let ink = shape[down * 8 + left] as u8;
                [ink, ink / 2, ink, 255]
            }
            _ => [255; 4],
        }
    });
    pixels.collect()
}

/// A slope that grows steeper both ways under noise, its red and blue by shares
/// of its green, and an alpha that falls off to the right.
fn slopes() -> Vec<[u8; 4]> {
    let mut draw = draws(0x0BAD_CAFE);
    let (width, height) = SIDES;
    let pixels = (0..width * height).map(|at| {
        let (x, y) = (at % width, at / width);
        let light = 60 + x * x / 40 + y * y / 50 + draw(6) as usize;
        let blue = 255 - light + draw(3) as usize;
        let alpha = if x < 50 { 255 } else { 255 - x };
        [light * 5 / 4, light, blue, alpha].map(|sample| (sample % 256) as u8)
    });
    pixels.collect()
}

/// A picture of nine colours in runs, two pixels to one under a palette.
fn palette() -> Vec<[u8; 4]> {
    let mut draw = draws(0x1234_5677);
    let colours: Vec<[u8; 4]> = (0..9)
        .map(|_| [draw(256) as u8, draw(256) as u8, draw(256) as u8, 255])
        .collect();
    let (width, height) = SIDES;
    let mut pixels = Vec::new();
    while pixels.len() < width * height {
        let colour = colours[draw(9) as usize];
        for _ in 0..1 + draw(9) {
            pixels.push(colour);
        }
    }
    pixels.truncate(width * height);
    pixels
}

/// **The lossless WebP encoder writes the same bytes on every target** (FO-07a.1,
/// K-07). Which transforms a picture goes through, which predictor each block
/// has, where a copy is taken from and which tiles share codes are each weighed
/// in sixty-five-thousandths of a bit, by integer arithmetic over a table of
/// logarithms that integer arithmetic made, so a width assumption, or an order a
/// target gives two equal prices, is another hash.
#[test]
fn webp_encoding_is_stable_across_targets() {
    let (width, height) = SIDES;
    let mut moved = String::new();
    let pictures = [page(), slopes(), palette()];
    let runs = pictures
        .iter()
        .flat_map(|picture| WebpEffort::ALL.map(|effort| (picture, effort)));
    for ((picture, effort), (name, pinned)) in runs.zip(WEBP_ENCODINGS) {
        let source = WebpSource {
            width: width as u32,
            height: height as u32,
            samples: WebpSamples::Rgba,
            stride: 4 * width,
            data: picture.as_flattened(),
        };
        let options = WebpLosslessOptions {
            effort,
            ..WebpLosslessOptions::default()
        };
        let file = webp_encode_lossless(&source, &options).expect("a picture a WebP holds");
        let image = webp_decode(&file, &Limits::new(1 << 20)).expect("it decodes");
        let same = |(at, pixel): (usize, &[u8; 4])| image.pixels.rgba_at(at) == Some(*pixel);
        assert!(
            image.complete && picture.iter().enumerate().all(same),
            "{name}: the file decodes to another picture"
        );
        assert!(file.len() < picture.len(), "{name}: {} bytes", file.len());
        let hash = xxh64(&file);
        if hash != pinned {
            moved.push_str(&format!("    (\"{name}\", {hash:#018x}),\n"));
        }
    }
    assert!(
        moved.is_empty(),
        "the WebP encoder's output is not what it was. If two targets disagree, \
         this is a determinism bug -- find the arithmetic that is not \
         target-stable, do not update the pin. If the encoder writes something \
         else on purpose, `webp_encode/tests.rs` holds what it writes now; then \
         paste into `WEBP_ENCODINGS`:\n\n{moved}"
    );
}

/// What [`jxr_encoding_is_stable_across_targets`] hashes: the files of two
/// pictures without loss and with some, recorded as [`WEBP_ENCODINGS`] are.
const JXR_ENCODINGS: [(&str, u64); 6] = [
    ("a page, lossless", 0x889e43ca7d57d24c),
    ("a page, lossless in tiles by bands", 0x1a84a2659ab28b81),
    ("a page, lossy", 0x717f032757ed3b32),
    ("slopes of 16 bits, lossless", 0xcd849f1d213e8490),
    (
        "slopes of 16 bits, lossless in tiles by bands",
        0x0382569cd0f8fb58,
    ),
    ("slopes of 16 bits, lossy", 0xdc46aa804a12e2a7),
];

/// **The JPEG XR encoder writes the same bytes on every target** (FO-20.1, K-07).
/// The transform is a chain of shifts of `i32`s that go below nothing, the
/// quotient of a quantizer is one of integers, and a coefficient's magnitude is
/// parted at a bit that depends on all those before it: a target that shifted,
/// divided or widened in its own way would be another hash. The lossless files
/// are held to give their pictures back before they are hashed, and the lossy
/// ones to be whole and the smaller for what they lose.
#[test]
fn jxr_encoding_is_stable_across_targets() {
    let (width, height) = SIDES;
    let shapes = page().concat();
    // The same slopes at sixteen bits, each byte with the one after it.
    let slopes = slopes().concat();
    let next = slopes.iter().skip(1).chain([&0]);
    let slopes: Vec<u8> = slopes
        .iter()
        .zip(next)
        .flat_map(|(a, b)| [*b, *a])
        .collect();
    let bands = JxrBandQuantizers {
        dc: 12,
        lowpass: 20,
        highpass: 29,
    };
    let by = JxrQuantizers {
        luma: bands,
        chroma: [
            JxrBandQuantizers::uniform(35),
            JxrBandQuantizers::uniform(40),
        ],
        alpha: Some(bands),
    };
    let whole = JxrOptions::default();
    let tiled = JxrOptions {
        overlap: JxrOverlap::SamplesAndMeans,
        order: JxrOrder::Frequency,
        tiles: Some(JxrTiles {
            size: (2, 3),
            hard: false,
        }),
        ..whole
    };
    let lossy = JxrOptions {
        coding: JxrCoding::Lossy(by),
        overlap: JxrOverlap::Samples,
        ..whole
    };
    let mut moved = String::new();
    let pictures = [
        (&shapes, JxrChannels::Rgba, 8),
        (&slopes, JxrChannels::Rgba, 16),
    ];
    let runs = pictures
        .iter()
        .flat_map(|picture| [whole, tiled, lossy].map(|options| (picture, options)));
    let mut lossless = 0;
    for ((&(data, channels, bits), options), (name, pinned)) in runs.zip(JXR_ENCODINGS) {
        let source = JxrSource {
            width: width as u32,
            height: height as u32,
            channels,
            bits_per_component: bits,
            stride: data.len() / height,
            data,
        };
        let file = jxr_encode(&source, &options).expect("a picture there is");
        let image = jxr_decode(&file, &Limits::new(1 << 20)).expect("it decodes");
        assert!(image.complete && image.warnings.is_empty(), "{name}");
        if options.coding == JxrCoding::Lossless {
            // Eight bits with an alpha are blue first in every file.
            let mut read = image.data;
            if image.format.channels == JxrChannels::Bgra {
                read.chunks_mut(4).for_each(|pixel| pixel.swap(0, 2));
            }
            assert!(read == *data, "{name}: the file decodes to another picture");
            lossless = file.len();
        } else {
            assert!(file.len() < lossless, "{name}: {} bytes", file.len());
        }
        let hash = xxh64(&file);
        if hash != pinned {
            moved.push_str(&format!("    (\"{name}\", {hash:#018x}),\n"));
        }
    }
    assert!(
        moved.is_empty(),
        "the JPEG XR encoder's output is not what it was. If two targets \
         disagree, this is a determinism bug -- find the arithmetic that is not \
         target-stable, do not update the pin. If the encoder writes something \
         else on purpose, `jxr/tests/encode.rs` holds what it writes now; then \
         paste into `JXR_ENCODINGS`:\n\n{moved}"
    );
}
