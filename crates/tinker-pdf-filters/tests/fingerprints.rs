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
    webp_decode, webp_encode_lossless, xxh64, Limits, WebpEffort, WebpLosslessOptions, WebpSamples,
    WebpSource,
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
fn webp_page() -> Vec<[u8; 4]> {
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
fn webp_slopes() -> Vec<[u8; 4]> {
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
fn webp_palette() -> Vec<[u8; 4]> {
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
    let pictures = [webp_page(), webp_slopes(), webp_palette()];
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
