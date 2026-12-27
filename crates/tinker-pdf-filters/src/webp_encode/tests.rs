//! What the encoder writes, read back by the decoder: whole files, and each
//! part of a bitstream by the decoder's reader of it.

use super::codes::{
    code_price, group_price, length_symbols, prefix, write_code, Alphabets, Prices, Token,
};
use super::groups::{part, Groups, Parting, Sent};
use super::parse::{
    best_cache, walk, Cache, Distances, Finder, Hits, Move, Search, LITERAL, MAX_CACHE_BITS,
    MAX_LENGTH, WINDOW,
};
use super::transforms::{
    chained, colours, decorrelate, differences, indexed, less, less_green, predict, Multipliers,
    Predictors, Raster, Shares, Start, MAX_COLOURS, MODES,
};
use super::vp8l::{Colour, Encoder, Plan};
use super::*;
use crate::deflate::Sink;
use crate::prices::{Log, BIT};
use crate::webp::vp8l::{
    bundled, delta, image_stream, plane_distance, predictor, prefix_value, read_code, Bits,
};
use crate::{webp_decode, ImagePixels, Limits, Warnings};

/// Numbers drawn from `seed`.
struct Draw(u64);

impl Draw {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    /// One below `limit`.
    fn below(&mut self, limit: usize) -> usize {
        (self.next() >> 16) as usize % limit
    }

    fn argb(&mut self) -> u32 {
        (self.next() >> 20) as u32
    }
}

/// A picture as ARGB words.
#[derive(Clone)]
struct Picture {
    width: usize,
    pixels: Vec<u32>,
}

impl Picture {
    fn new(width: usize, height: usize, mut of: impl FnMut(usize, usize) -> u32) -> Picture {
        let pixels = (0..width * height).map(|at| of(at % width, at / width));
        Picture {
            width,
            pixels: pixels.collect(),
        }
    }

    fn height(&self) -> usize {
        self.pixels.len() / self.width
    }

    fn raster(&self) -> Raster<'_> {
        Raster {
            pixels: &self.pixels,
            width: self.width,
        }
    }

    fn rgba(&self) -> Vec<u8> {
        let bytes = self.pixels.iter().flat_map(|argb| {
            let [a, r, g, b] = argb.to_be_bytes();
            [r, g, b, a]
        });
        bytes.collect()
    }
}

const OPAQUE: u32 = 0xff00_0000;

/// An opaque pixel of the three colours alike.
fn grey(value: u32) -> u32 {
    u32::from_be_bytes([255, value as u8, value as u8, value as u8])
}

/// Pictures of every kind that an encoder treats in a way of its own, about
/// `width` by `height`.
fn pictures(width: usize, height: usize) -> Vec<(&'static str, Picture)> {
    let mut draw = Draw(0x2545_f491_4f6c_dd1d);
    let mut palette = |colours: usize| -> Vec<u32> {
        let mut of: Vec<u32> = (0..colours).map(|_| draw.argb()).collect();
        of[0] |= OPAQUE;
        of
    };
    let (two, four, sixteen, many, most, past) = (
        palette(2),
        palette(4),
        palette(16),
        palette(100),
        palette(256),
        palette(257),
    );
    let mut draw = Draw(99);
    let mut few = |of: &[u32]| {
        // Every colour once, and then in runs.
        let mut last = of[0];
        Picture::new(width, height, |x, y| {
            let at = y * width + x;
            if at < of.len() || draw.below(4) == 0 {
                last = of[if at < of.len() {
                    at
                } else {
                    draw.below(of.len())
                }];
            }
            last
        })
    };
    let mut pictures = vec![
        ("two colours", few(&two)),
        ("four colours", few(&four)),
        ("sixteen colours", few(&sixteen)),
        ("a hundred colours", few(&many)),
        ("256 colours", few(&most)),
        ("257 colours", few(&past)),
    ];
    let mut draw = Draw(7);
    pictures.push((
        "one colour",
        Picture::new(width, height, |_, _| 0x80c0_ff31),
    ));
    pictures.push(("nothing", Picture::new(width, height, |_, _| 0)));
    pictures.push(("noise", Picture::new(width, height, |_, _| draw.argb())));
    pictures.push((
        "opaque noise",
        Picture::new(width, height, |_, _| OPAQUE | draw.argb()),
    ));
    pictures.push((
        "greys",
        Picture::new(width, height, |x, y| grey((x * y / 9 % 256) as u32)),
    ));
    pictures.push((
        "ramps",
        Picture::new(width, height, |x, y| {
            let of = |value: usize| (value % 256) as u32;
            of(x + 2 * y) << 24 | of(29 * x + 7 * y) << 16 | of(3 * x + 41 * y) << 8 | of(x * y)
        }),
    ));
    // Slopes with a little noise, the colours alike.
    pictures.push((
        "a photograph",
        Picture::new(width, height, |x, y| {
            let light = 40 + 2 * x + y + draw.below(6);
            let of = |by: usize, noise: usize| (light * by / 16 + noise).min(255) as u32;
            OPAQUE | of(15, draw.below(3)) << 16 | of(13, 0) << 8 | of(9, draw.below(2))
        }),
    ));
    // Shapes that come back on a ground, over a slope on the right.
    let shape: Vec<u32> = (0..49).map(|_| OPAQUE | draw.argb() & 0x3f3f3f).collect();
    pictures.push((
        "a page",
        Picture::new(width, height, |x, y| {
            let (at, line) = (x % 11, y % 12);
            if 3 * x > 2 * width {
                return grey(((x * 5 + y + draw.below(3)) % 256) as u32);
            }
            if at < 7 && line < 7 && (x / 11 + y / 12) % 5 < 3 {
                return shape[line * 7 + at];
            }
            0xffff_ffff
        }),
    ));
    pictures
}

/// `file` decoded, held to be whole and without a warning.
fn decoded(file: &[u8], what: &str) -> crate::WebpImage {
    let image = webp_decode(file, &Limits::new(1 << 30));
    let image = image.unwrap_or_else(|error| panic!("{what}: {error}"));
    assert!(image.complete, "{what}: cut short");
    assert!(image.warnings.is_empty(), "{what}: {:?}", image.warnings);
    image
}

/// Holds `file` to be `picture`, every channel of every pixel.
fn holds(file: &[u8], picture: &Picture, what: &str) {
    let image = decoded(file, what);
    assert_eq!(image.width as usize, picture.width, "{what}");
    assert_eq!(image.height as usize, picture.height(), "{what}");
    for (at, &argb) in picture.pixels.iter().enumerate() {
        let [a, r, g, b] = argb.to_be_bytes();
        let (x, y) = (at % picture.width, at / picture.width);
        let read = image.pixels.rgba_at(at);
        assert_eq!(read, Some([r, g, b, a]), "{what}, at {x}, {y}");
    }
    let opaque = picture.pixels.iter().all(|argb| argb >> 24 == 255);
    let direct = matches!(image.pixels, ImagePixels::Rgb(_));
    assert_eq!(direct, opaque, "{what}");
    // §3.4: the bit that says whether there is an alpha.
    assert_eq!(file[24] >> 4 & 1 == 0, opaque, "{what}: the alpha bit");
}

fn written(picture: &Picture, effort: WebpEffort) -> Vec<u8> {
    let options = WebpLosslessOptions {
        effort,
        ..WebpLosslessOptions::default()
    };
    let source = WebpSource {
        width: picture.width as u32,
        height: picture.height() as u32,
        samples: WebpSamples::Rgba,
        stride: 4 * picture.width,
        data: &picture.rgba(),
    };
    webp_encode_lossless(&source, &options).expect("a picture a WebP holds")
}

// ---- whole files ------------------------------------------------------------

/// **A decode gives back every sample** of a picture of any kind, at every
/// effort, the colour of a pixel of no alpha too; and a slower effort never
/// writes a larger file.
#[test]
fn every_effort_gives_back_every_sample() {
    for (width, height) in [(33, 26), (5, 40)] {
        for (name, picture) in pictures(width, height) {
            let mut last = usize::MAX;
            for effort in WebpEffort::ALL {
                let what = format!("{name}, {width} x {height}, {effort:?}");
                let file = written(&picture, effort);
                holds(&file, &picture, &what);
                assert!(
                    file.len() <= last,
                    "{what}: {} bytes past {last}",
                    file.len()
                );
                last = file.len();
            }
        }
    }
}

/// **A side is of one pixel to 16 384**, and any length between: one that no
/// tile, block or bundle divides, and one that is a pixel short or over.
#[test]
fn a_side_is_of_any_length_there_is() {
    let small = [1, 2, 3, 4, 7, 8, 9, 16, 17, 33];
    for (at, &width) in small.iter().enumerate() {
        for (down, &height) in small.iter().enumerate() {
            // Each kind in its turn, over the sizes there are.
            let kinds = pictures(width, height);
            let (name, picture) = &kinds[(3 * at + down) % kinds.len()];
            let what = format!("{name}, {width} x {height}");
            holds(&written(picture, WebpEffort::Fast), picture, &what);
        }
    }
    for (width, height, name) in [
        (16_384, 1, "257 colours"),
        (1, 16_384, "257 colours"),
        (16_384, 2, "two colours"),
        (2, 16_383, "a page"),
        (16_383, 1, "noise"),
        (16_384, 5, "one colour"),
    ] {
        let kinds = pictures(width, height);
        let kind = kinds.iter().find(|(kind, _)| *kind == name);
        let (_, picture) = kind.expect("a kind of that name");
        let what = format!("{name}, {width} x {height}");
        holds(&written(picture, WebpEffort::Fast), picture, &what);
    }
}

/// **A picture of one colour takes no bits a pixel**: every code is of one
/// symbol. Nor does one of two take more than the bit that tells them apart.
#[test]
fn a_picture_of_one_colour_takes_no_bits_a_pixel() {
    let one = Picture::new(120, 100, |_, _| 0xff12_3456);
    let mut draw = Draw(3);
    let two = Picture::new(
        120,
        100,
        |_, _| if draw.below(2) == 0 { OPAQUE } else { !0 },
    );
    for effort in [WebpEffort::Fast, WebpEffort::Ratio] {
        let file = written(&one, effort);
        assert!(file.len() <= 40, "{effort:?}: {} bytes", file.len());
        let file = written(&two, effort);
        // And a code for 256 values of eight of them at a time.
        let most = 120 * 100 / 8 * 103 / 100 + 60;
        assert!(file.len() <= most, "{effort:?}: {} bytes", file.len());
    }
}

/// **Noise takes little more than its samples**: nothing shortens it, and codes
/// of eight bits a value are what is left.
#[test]
fn noise_takes_little_more_than_its_samples() {
    let mut draw = Draw(0x1234_5678);
    let picture = Picture::new(70, 60, |_, _| draw.argb());
    for effort in [WebpEffort::Fast, WebpEffort::Ratio] {
        let file = written(&picture, effort);
        let raw = 4 * picture.pixels.len();
        assert!(file.len() <= raw + 400, "{effort:?}: {} bytes", file.len());
        holds(&file, &picture, "noise");
    }
}

/// **The colour of a pixel no one sees is kept**, unless the caller has no use
/// for it: then that alone is lost.
#[test]
fn a_hidden_colour_is_kept_or_cleared() {
    let mut draw = Draw(21);
    let picture = Picture::new(40, 40, |x, _| {
        let alpha = [0, 0, 1, 255][x / 10];
        alpha << 24 | draw.argb() & 0xff_ffff
    });
    let data = picture.rgba();
    let source = WebpSource {
        width: 40,
        height: 40,
        samples: WebpSamples::Rgba,
        stride: 160,
        data: &data,
    };
    let mut sizes = Vec::new();
    for hidden in [WebpHidden::Kept, WebpHidden::Cleared] {
        let options = WebpLosslessOptions {
            hidden,
            ..WebpLosslessOptions::default()
        };
        let file = webp_encode_lossless(&source, &options).expect("written");
        let expect = Picture {
            width: 40,
            pixels: picture
                .pixels
                .iter()
                .map(|&argb| match (hidden, argb >> 24) {
                    (WebpHidden::Cleared, 0) => 0,
                    _ => argb,
                })
                .collect(),
        };
        holds(&file, &expect, "hidden colours");
        sizes.push(file.len());
    }
    assert!(sizes[1] < sizes[0] * 2 / 3, "{sizes:?}");
}

/// **What the source's samples are makes no difference to the file**: a grey
/// picture is the same file from one byte a pixel, two, three or four, and so is
/// one whose rows are padded, whose padding is not read, and one whose buffer
/// ends with its last pixel.
#[test]
fn one_picture_is_one_file_whatever_it_is_held_in() {
    let (width, height) = (23usize, 11usize);
    let shade = |x: usize, y: usize| (x * 9 + y * 5 + x * y % 7) as u8;
    let options = WebpLosslessOptions::default();
    let mut files = Vec::new();
    for samples in [
        WebpSamples::Grey,
        WebpSamples::GreyAlpha,
        WebpSamples::Rgb,
        WebpSamples::Rgba,
    ] {
        for padding in [0, 5] {
            let stride = width * samples.per_pixel() + padding;
            let mut data = Vec::new();
            for y in 0..height {
                for x in 0..width {
                    let of = [shade(x, y); 3];
                    match samples {
                        WebpSamples::Grey => data.push(of[0]),
                        WebpSamples::GreyAlpha => data.extend([of[0], 255]),
                        WebpSamples::Rgb => data.extend(of),
                        WebpSamples::Rgba => data.extend([of[0], of[1], of[2], 255]),
                    }
                }
                if y + 1 < height {
                    data.extend((0..padding).map(|at| (at * 77 + y) as u8));
                }
            }
            let source = WebpSource {
                width: width as u32,
                height: height as u32,
                samples,
                stride,
                data: &data,
            };
            files.push(webp_encode_lossless(&source, &options).expect("written"));
        }
    }
    assert!(files.windows(2).all(|pair| pair[0] == pair[1]));
    let picture = Picture::new(width, height, |x, y| grey(u32::from(shade(x, y))));
    holds(&files[0], &picture, "grey");
}

/// **What is no picture a WebP holds is refused by name**.
#[test]
fn what_is_no_picture_is_refused_by_name() {
    let data = [0u8; 64];
    let refused = |width, height, stride, len: usize| {
        let source = WebpSource {
            width,
            height,
            samples: WebpSamples::Rgb,
            stride,
            data: &data[..len],
        };
        let error = webp_encode_lossless(&source, &WebpLosslessOptions::default()).err();
        let error = error.expect("refused");
        assert!(!error.to_string().is_empty());
        error
    };
    for (width, height) in [
        (0, 1),
        (1, 0),
        (16_385, 1),
        (1, 16_385),
        (u32::MAX, u32::MAX),
    ] {
        let error = WebpEncodeError::BadDimensions { width, height };
        assert_eq!(refused(width, height, 64, 64), error);
    }
    let error = WebpEncodeError::ShortStride {
        stride: 11,
        row_bytes: 12,
    };
    assert_eq!(refused(4, 2, 11, 64), error);
    let error = WebpEncodeError::ShortData { have: 27, need: 28 };
    assert_eq!(refused(4, 2, 16, 27), error);
    let error = WebpEncodeError::ShortData {
        have: 64,
        need: u64::from(u32::MAX) * 16_383 + 12,
    };
    assert_eq!(refused(4, 16_384, u32::MAX as usize, 64), error);
}

/// **The file is §2.6's**: a RIFF header whose size is all that is after it, and
/// one `VP8L` chunk, padded where its length is odd.
#[test]
fn the_file_is_the_simple_one() {
    let mut lengths = [false; 2];
    for width in 1..12 {
        let mut draw = Draw(width as u64);
        let picture = Picture::new(width, 3, |_, _| draw.argb());
        let file = written(&picture, WebpEffort::Fast);
        let size = |at: usize| {
            let of = file[at..at + 4].try_into().map(u32::from_le_bytes);
            of.expect("four bytes") as usize
        };
        assert_eq!(&file[..4], b"RIFF");
        assert_eq!(size(4), file.len() - 8);
        assert_eq!(&file[8..16], b"WEBPVP8L");
        let odd = size(16) % 2;
        assert_eq!(file.len(), 20 + size(16) + odd);
        if odd == 1 {
            assert_eq!(file.last(), Some(&0));
        }
        lengths[odd] = true;
    }
    assert_eq!(lengths, [true; 2], "lengths odd and even were both written");
}

// ---- the plans --------------------------------------------------------------

/// The kinds of transform a stream begins with (§3.5, Table 1), as far as it can
/// be read without what each holds: the first.
fn first_transform(stream: &Sink) -> Option<u32> {
    let mut stream = stream.clone();
    stream.align();
    let mut bits = Bits::new(&stream.out);
    (bits.read(1) == 1).then(|| bits.read(2))
}

/// **Every plan reads back**, and begins with the transform it says: a palette,
/// predictors, or one of the two that take green from the other colours.
#[test]
fn every_plan_reads_back() {
    let encoder = Encoder::new(WebpEffort::Fast);
    for (name, picture) in pictures(27, 18) {
        let raster = picture.raster();
        let colours = colours(&picture.pixels);
        let palettes = colours.map(|colours| encoder.palettes(&colours));
        let palettes = palettes.as_ref();
        let mut fitted = None;
        for palette in [true, false] {
            for predicted in [None, Some(Start::Entropy), Some(Start::Repeats)] {
                for colour in [Colour::Whole, Colour::LessGreen, Colour::LessShares] {
                    let plan = Plan {
                        palette,
                        predicted,
                        colour,
                    };
                    if palette && palettes.is_none() {
                        continue;
                    }
                    let (_, first) = encoder.trial(raster, palettes, plan, &mut fitted);
                    let sent = encoder.whole(raster, palettes, plan, first, &mut fitted);
                    let expect = match (palette, predicted, colour) {
                        (true, ..) => Some(3),
                        (_, Some(_), _) => Some(0),
                        (_, _, Colour::LessShares) => Some(1),
                        (_, _, Colour::LessGreen) => Some(2),
                        _ => None,
                    };
                    assert_eq!(first_transform(&sent), expect);
                    let what = format!("{name}, {plan:?}");
                    assert_eq!(read(&sent, &picture), picture.pixels, "{what}");
                }
            }
        }
    }
}

/// An image stream with no header, decoded.
fn read(stream: &Sink, picture: &Picture) -> Vec<u32> {
    let mut stream = stream.clone();
    stream.align();
    let mut warnings = Warnings::default();
    let (width, height) = (picture.width, picture.height());
    let read = image_stream(&stream.out, width, height, &mut warnings);
    let (pixels, complete) = read.expect("a stream the decoder reads");
    assert!(complete && warnings.into_vec().is_empty());
    pixels
}

/// **The pieces a plan is tried on come from all over an image**, whole, and are
/// no more than was asked for: the first and the last rows and columns of a
/// large image, one much wider than high and one much higher than wide.
#[test]
fn a_plan_is_tried_on_pieces_from_all_over() {
    for (width, height) in [(1_000, 900), (16_384, 40), (30, 16_000), (16_384, 7)] {
        let picture = Picture::new(width, height, |x, y| (y as u32) << 16 | x as u32);
        let mut encoder = Encoder::new(WebpEffort::Fast);
        encoder.params.tried = 1 << 15;
        let (part, wide) = encoder.part(picture.raster()).expect("a part of it");
        assert!(
            part.len() <= 1 << 15 && part.len() > 1 << 14,
            "{}",
            part.len()
        );
        assert_eq!(part.len() % wide, 0);
        let columns = part.iter().map(|&at| (at & 0xffff) as usize);
        let rows = part.iter().map(|&at| (at >> 16) as usize);
        let spread = |of: Vec<usize>, whole: usize| {
            let (least, most) = (of.iter().min(), of.iter().max());
            let (least, most) = (*least.expect("some"), *most.expect("some"));
            assert!(
                4 * least <= whole && 4 * most >= 3 * whole - 4,
                "{least} to {most}"
            );
        };
        spread(columns.collect(), width);
        spread(rows.collect(), height);
        // Each row of a piece is a row of the image.
        for line in part.chunks(64.min(width)) {
            assert!(line.windows(2).all(|pair| pair[1] == pair[0] + 1));
        }
    }
}

// ---- the transforms ---------------------------------------------------------

/// **What is taken is what the decoder gives back**: a difference and its sum,
/// and green from the others and to them, over every pair of a byte.
#[test]
fn differences_are_channel_by_channel() {
    for a in 0..=255u32 {
        for b in 0..=255u32 {
            let of = |a: u32| a << 24 | (255 - a) << 16 | (a ^ 0x5a) << 8 | a;
            let (a, b) = (of(a), of(b));
            let each = less(a, b).to_be_bytes();
            for (at, each) in each.into_iter().enumerate() {
                let expect = a.to_be_bytes()[at].wrapping_sub(b.to_be_bytes()[at]);
                assert_eq!(each, expect);
            }
            let [alpha, red, green, blue] = a.to_be_bytes();
            let expect = [
                alpha,
                red.wrapping_sub(green),
                green,
                blue.wrapping_sub(green),
            ];
            assert_eq!(less_green(a).to_be_bytes(), expect);
        }
    }
}

const PREDICTORS: Predictors = Predictors {
    bits: 3,
    sizes: 3,
    modes: &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13],
    rounds: 2,
};

/// **A picture made by a predictor is found out**: whichever of §3.5.1's
/// fourteen says each pixel from the ones before it, nothing is left of any but
/// those with no choice of one.
#[test]
fn a_picture_made_by_a_predictor_leaves_nothing() {
    let log = Log::table();
    for mode in 0..MODES as u32 {
        let mut draw = Draw(u64::from(mode) + 77);
        let (width, height) = (40, 33);
        let mut pixels: Vec<u32> = Vec::new();
        for at in 0..width * height {
            let (x, y) = (at % width, at / width);
            pixels.push(match (x, y) {
                (0, _) | (_, 0) => draw.argb(),
                _ => predictor(
                    mode,
                    pixels[at - 1],
                    pixels[at - width],
                    pixels[at - width + 1],
                    pixels[at - width - 1],
                ),
            });
        }
        let raster = Raster {
            pixels: &pixels,
            width,
        };
        for greened in [false, true] {
            let (blocks, left) = predict(log, raster, &PREDICTORS, Start::Entropy, greened);
            let inside = (0..left.len()).filter(|at| at % width > 0 && at / width > 0);
            let left = inside.filter(|&at| left[at] != 0).count();
            assert_eq!(left, 0, "mode {mode}, {greened}");
            // A pixel of the image says the mode in its green, and is opaque
            // black but for it.
            assert!(blocks.image.iter().all(|argb| argb & 0xffff_f0ff == OPAQUE));
        }
    }
}

/// **Blocks are of the size that costs least**: small where the modes change
/// within a large one, and large where they do not.
#[test]
fn blocks_are_as_large_as_serves() {
    let log = Log::table();
    let mut draw = Draw(12);
    // Of each eight pixels a side, the pixel above or the one before, by turns.
    let (width, height) = (64, 64);
    let made = |turns: usize, draw: &mut Draw| {
        let mut pixels: Vec<u32> = Vec::new();
        for at in 0..width * height {
            let (x, y) = (at % width, at / width);
            pixels.push(match (x, y, (x / 8 + y / 8) % turns) {
                (0, _, _) | (_, 0, _) => draw.argb(),
                (_, _, 0) => pixels[at - 1].wrapping_add(draw.below(2) as u32),
                _ => pixels[at - width].wrapping_add(draw.below(2) as u32),
            });
        }
        Picture { width, pixels }
    };
    let alike = made(1, &mut draw);
    let (large, _) = predict(log, alike.raster(), &PREDICTORS, Start::Entropy, false);
    assert_eq!(large.bits, 5);
    let turning = made(2, &mut draw);
    let (small, _) = predict(log, turning.raster(), &PREDICTORS, Start::Entropy, false);
    assert_eq!(small.bits, 3);
    assert_eq!(small.across, 8);
    // All but the first row's and the first column's are as they were made.
    for at in (0..64).filter(|at| at % 8 > 0 && at / 8 > 0) {
        let mode = small.image[at] >> 8 & 0xff;
        assert_eq!(
            mode,
            if (at % 8 + at / 8) % 2 == 0 { 1 } else { 2 },
            "block {at}"
        );
    }
}

/// **Runs are sought where they are asked for**: the mode that leaves pixels as
/// the one before was is not the one whose values cost least.
#[test]
fn a_start_from_repeats_finds_runs() {
    let picture = Picture::new(64, 48, |x, y| {
        let of = |value: usize| (value % 256) as u32;
        OPAQUE | of(29 * x + 7 * y) << 16 | of(3 * x + 41 * y) << 8 | of(x * y)
    });
    let repeats = |start| {
        let (_, left) = predict(Log::table(), picture.raster(), &PREDICTORS, start, false);
        left.windows(2).filter(|pair| pair[0] == pair[1]).count()
    };
    assert!(repeats(Start::Repeats) > 64 * 48 * 9 / 10);
    assert!(repeats(Start::Repeats) > repeats(Start::Entropy));
}

const SHARES: Shares = Shares {
    bits: 3,
    sizes: 3,
    every: 1,
    rounds: 2,
    step: 1,
};

/// **Shares of one colour in another are found**: of red and of blue little more
/// is left than what the shares were given to, and where that is nothing at all,
/// one block says it for as many as it can.
///
/// One that is another three times over and more, to the last value, is not
/// among them: until the right share is taken each of its values stays as rare
/// as it was, and nothing says which way that is.
#[test]
fn shares_of_a_colour_are_found() {
    let log = Log::table();
    let mut draw = Draw(31);
    for (to_red, to_blue, red_to_blue) in [
        (32, 32, 0),
        (32, 0, 32),
        (0, 0, 0),
        (-20, 9, 0),
        (50, -40, 0),
        (90, 0, 21),
        (-64, 100, 0),
    ] {
        for noise in [1, 3] {
            let by = Multipliers::new(to_red, to_blue, red_to_blue);
            let picture = Picture::new(48, 48, |_, _| {
                // Near nought on either side, as what predictors leave is.
                let green = draw.below(25) as i32 + draw.below(25) as i32 - 24;
                let green = green as u32 & 0xff;
                // What the inverse transform gives for these.
                let red = delta(to_red as u32, green) + draw.below(noise) as i32;
                let red = red as u32 & 0xff;
                let blue = delta(to_blue as u32, green) + delta(red_to_blue as u32, red);
                let blue = (blue + draw.below(noise) as i32) as u32 & 0xff;
                OPAQUE | red << 16 | green << 8 | blue
            });
            let (blocks, left) = decorrelate(log, picture.raster(), &SHARES);
            let varies = |shift: u32| {
                let mut counts = [0u32; 256];
                for argb in &left {
                    counts[(argb >> shift & 0xff) as usize] += 1;
                }
                log.entropy(&counts) / BIT
            };
            let (red, blue) = (varies(16), varies(0));
            // What varies by itself, and a bit and a quarter a pixel: two
            // shares that come to nearly the same leave what their rounding
            // differs by.
            let most = log.of(noise as u32) + BIT * 5 / 4;
            let most = most * picture.pixels.len() as u64 / BIT;
            assert!(red <= most && blue <= most, "{by:?}: {red} and {blue} bits");
            assert!(red + blue > 0 || (blocks.bits, blocks.image.len()) == (5, 4));
        }
    }
}

/// **The transform is its inverse's**: what [`Multipliers::applied`] takes is
/// what §3.5.2 adds, red's own share of blue from red as it was.
#[test]
fn shares_are_taken_as_they_are_given_back() {
    let mut draw = Draw(41);
    for _ in 0..20_000 {
        let argb = draw.argb();
        let byte = |draw: &mut Draw| draw.below(256) as i32 - 128;
        let by = Multipliers::new(byte(&mut draw), byte(&mut draw), byte(&mut draw));
        let [alpha, red, green, blue] = by.applied(argb).to_be_bytes().map(u32::from);
        let red = red.wrapping_add(delta(by.green_to_red as u32, green) as u32) & 0xff;
        let blue = blue
            .wrapping_add(delta(by.green_to_blue as u32, green) as u32)
            .wrapping_add(delta(by.red_to_blue as u32, red) as u32)
            & 0xff;
        assert_eq!(alpha << 24 | red << 16 | green << 8 | blue, argb, "{by:?}");
    }
}

/// **A palette is of 256 colours at most**, holds each once, and is sent as
/// differences, whichever order it is in.
#[test]
fn a_palette_holds_each_colour_once() {
    let mut draw = Draw(51);
    for count in [1, 2, 3, 100, 255, 256, 257, 300] {
        let mut of: Vec<u32> = (0..count).map(|_| draw.argb()).collect();
        of.sort_unstable();
        of.dedup();
        let pixels: Vec<u32> = (0..4_000)
            .map(|at| {
                of[if at < of.len() {
                    at
                } else {
                    draw.below(of.len())
                }]
            })
            .collect();
        let Some(found) = colours(&pixels) else {
            assert!(of.len() > MAX_COLOURS, "{count} colours were too many");
            continue;
        };
        assert!(of.len() <= MAX_COLOURS);
        assert_eq!(found, of);
        let near = chained(&found);
        let mut again = near.clone();
        again.sort_unstable();
        assert_eq!(again, of);
        let mut sum = 0u32;
        for (difference, colour) in differences(&near).into_iter().zip(near) {
            sum = less(sum, less(0, difference));
            assert_eq!(sum, colour);
        }
    }
}

/// **Pixels are bundled as Table 3 says**: eight to one of two colours, four of
/// four, two of sixteen, the first in the lowest bits.
#[test]
fn few_colours_are_bundled() {
    for (count, bundle) in [(2, 8), (3, 4), (4, 4), (5, 2), (16, 2), (17, 1)] {
        let of: Vec<u32> = (0..count as u32).map(|at| grey(at * 7)).collect();
        let picture = Picture::new(13, 2, |x, y| of[(x + 3 * y) % count]);
        let (pixels, width) = indexed(picture.raster(), &of);
        assert_eq!(1 << bundled(count), bundle);
        assert_eq!(width, 13usize.div_ceil(bundle));
        assert_eq!(pixels.len(), 2 * width);
        let depth = 8 / bundle;
        for at in 0..26 {
            let (x, y) = (at % 13, at / 13);
            let green = pixels[y * width + x / bundle] >> 8 & 0xff;
            let place = green >> (x % bundle * depth) & ((1 << depth) - 1);
            assert_eq!(place as usize, (x + 3 * y) % count);
        }
    }
}

// ---- the parse --------------------------------------------------------------

const SEARCH: Search = Search {
    near: 120,
    chain: 64,
    compared: 4_096,
    enough: MAX_LENGTH,
    lengths: 24,
};

/// **A distance is sent by the lowest code there is for it**, which gives it
/// back, in an image of any width.
#[test]
fn a_distance_has_its_lowest_code() {
    for width in (1..20).chain([100, 16_384]) {
        let distances = Distances::new(width);
        let far = [WINDOW - 1, WINDOW, 120_000, 5_000];
        for distance in (1..7 * width.min(300) + 30).chain(far) {
            let code = distances.code(distance);
            assert_eq!(plane_distance(code as usize, width), distance);
            let lower =
                (1..code.min(121)).find(|&lower| plane_distance(lower as usize, width) == distance);
            assert_eq!(lower, None, "{distance} in an image {width} wide");
        }
    }
}

/// **A value's prefix code and extra bits are Table 4's**, read back by
/// §3.6.2.2's own lines.
#[test]
fn a_value_has_its_prefix_code() {
    for (value, code, bits) in [
        (1, 0, 0),
        (4, 3, 0),
        (5, 4, 1),
        (8, 5, 1),
        (9, 6, 2),
        (16, 7, 2),
        (4_096, 23, 10),
        (524_289, 38, 18),
        (1 << 20, 39, 18),
    ] {
        let (is, extra, _) = prefix(value);
        assert_eq!((is, extra), (code, bits), "{value}");
    }
    for value in (1..5_000).chain((5_000..=1 << 20).step_by(997)) {
        let (code, bits, extra) = prefix(value);
        let mut sink = Sink::default();
        sink.put(extra, bits);
        sink.align();
        let mut read = Bits::new(&sink.out);
        assert_eq!(prefix_value(code as u32, &mut read), value as usize);
        assert!(code < 40 && extra < 1 << bits);
    }
}

/// What `moves` send of `picture`, one after another, and what they cost at
/// `prices`, those of a group for all of it.
fn paid(picture: &Picture, moves: &[Move], cache_bits: u32, prices: &Prices) -> u64 {
    let alphabets = Alphabets::new(cache_bits);
    let (mut price, mut at) = (0, 0);
    walk(&picture.pixels, moves, cache_bits, |from, token| {
        assert_eq!(from, at, "a token begins where the last ends");
        at += match token {
            Token::Copy { length, .. } => length as usize,
            _ => 1,
        };
        alphabets.visit(token, |symbol, bits, _| {
            price += u64::from(prices.symbols[symbol]) + u64::from(bits) * BIT;
        });
    });
    assert_eq!(at, picture.pixels.len());
    price
}

/// **A parse costs least**, of all there are: at each pixel, a copy of any
/// length one prefix code has at most, from anywhere those pixels stand, or the
/// pixel by itself. Held to a path worked out over every distance.
#[test]
fn a_parse_costs_the_least_there_is() {
    let log = Log::table();
    for (name, picture) in pictures(17, 13) {
        let pixels = &picture.pixels;
        let finder = Finder::new(picture.raster(), SEARCH);
        for cache_bits in [0, 3] {
            let alphabets = Alphabets::new(cache_bits);
            // Prices with something of every symbol in them.
            let mut counts = vec![1u32; alphabets.len()];
            let mut cache = Cache::new(cache_bits);
            let mut places = Vec::new();
            for &argb in pixels {
                let place = cache.meet(argb);
                places.push(place);
                let token = place.map_or(Token::Literal(argb), Token::Cached);
                alphabets.visit(token, |symbol, _, _| counts[symbol] += 1);
            }
            let prices = Prices::new(log, alphabets, &counts);
            let hits = Hits::new(pixels, cache_bits);
            let moves = finder.cheapest(std::slice::from_ref(&prices), &Groups::one(), &hits);

            let distances = Distances::new(picture.width);
            let mut least = vec![0u64; pixels.len() + 1];
            for at in (0..pixels.len()).rev() {
                least[at] = prices.pixel(pixels[at], places[at]) + least[at + 1];
                for distance in 1..=at {
                    let same =
                        (at..pixels.len()).take_while(|&at| pixels[at] == pixels[at - distance]);
                    for length in 1..=same.count() {
                        let price = prices.length(prefix(length as u32).0)
                            + prices.distance(distances.code(distance))
                            + least[at + length];
                        least[at] = least[at].min(price);
                    }
                }
            }
            let price = paid(&picture, &moves, cache_bits, &prices);
            // Only the longest length of each prefix code is priced, and only a
            // run's end is looked for: what a copy is short of by that is
            // little.
            assert!(price >= least[0], "{name}");
            assert!(
                price <= least[0] + least[0] / 20 + BIT,
                "{name}, {cache_bits}: {} bits, and {} are enough",
                price / BIT,
                least[0] / BIT
            );
        }
    }
}

/// **A copy reaches as far back as a distance can say and no farther.**
#[test]
fn a_copy_reaches_the_window_and_no_farther() {
    let mut draw = Draw(61);
    let shape: Vec<u32> = (0..64).map(|_| draw.argb()).collect();
    let width = 1 << 14;
    for (distance, reaches) in [(WINDOW, true), (WINDOW + 1, false)] {
        let mut pixels = shape.clone();
        pixels.resize(distance, 0);
        pixels.extend(&shape);
        pixels.push(1);
        pixels.resize(pixels.len().next_multiple_of(width), 0);
        let raster = Raster {
            pixels: &pixels,
            width,
        };
        let finder = Finder::new(raster, SEARCH);
        let mut found = Vec::new();
        finder.chain(distance, 0, |lengths, back| found.push((lengths.end, back)));
        let expect = if reaches {
            vec![(64, distance)]
        } else {
            Vec::new()
        };
        assert_eq!(found, expect);
        if reaches {
            let code = Distances::new(width).code(distance);
            assert_eq!(code, (1 << 20) - 1);
            assert_eq!(Move::copy(64, code).copied(), Some((64, code)));
            assert_ne!(Move::copy(MAX_LENGTH, code), LITERAL);
        }
    }
}

/// **A search ends when it has compared as much as it may**: a picture in which
/// every place is worth a look, and all but the last of a long copy alike,
/// costs a pixel no more than another.
#[test]
fn a_search_is_bounded() {
    // Two rows of noise by turns, each row a pixel other than the last time.
    let mut draw = Draw(71);
    let width = 256;
    let row: Vec<u32> = (0..width).map(|_| draw.argb()).collect();
    let picture = Picture::new(width, 64, |x, y| {
        if x == width - 1 - y {
            y as u32
        } else {
            row[x]
        }
    });
    for compared in [1, 7, 50, 1_000] {
        let search = Search { compared, ..SEARCH };
        let finder = Finder::new(picture.raster(), search);
        let mut total = 0;
        for at in (width..picture.pixels.len()).step_by(37) {
            let mut left = compared;
            let from = at - width;
            let length = finder.common(at, from, picture.pixels.len() - at, &mut left);
            assert!(length <= compared * 2 && left <= compared);
            let mut longest = 0;
            finder.chain(at, 0, |lengths, _| {
                assert!(lengths.start < lengths.end);
                longest = lengths.end;
            });
            total += longest;
            // A run of a colour is a pixel here.
            assert!(longest <= compared, "{longest} pixels of {compared}");
        }
        assert!(total > 0);
    }
}

/// **The colour cache is the size that costs least**, none among them.
#[test]
fn a_cache_is_as_large_as_pays() {
    let log = Log::table();
    let price = |alphabets: Alphabets, counts: &[u32]| group_price(log, alphabets, counts);
    let best = |picture: &Picture| {
        let moves = vec![LITERAL; picture.pixels.len()];
        let best = best_cache(&picture.pixels, &moves, price);
        let of = |bits: u32| {
            let alphabets = Alphabets::new(bits);
            let mut counts = vec![0u32; alphabets.len()];
            walk(&picture.pixels, &moves, bits, |_, token| {
                alphabets.visit(token, |symbol, _, _| counts[symbol] += 1);
            });
            price(alphabets, &counts)
        };
        assert!((0..=MAX_CACHE_BITS).all(|bits| of(bits) >= of(best)));
        best
    };
    let mut draw = Draw(81);
    let of: Vec<u32> = (0..60).map(|_| draw.argb()).collect();
    let few = Picture::new(80, 80, |_, _| of[draw.below(60)]);
    assert!(best(&few) >= 5);
    let noise = Picture::new(80, 80, |_, _| draw.argb());
    assert_eq!(best(&noise), 0);
}

/// **Every size of colour cache reads back**, with one group of codes and with
/// some.
#[test]
fn every_size_of_cache_reads_back() {
    let encoder = Encoder::new(WebpEffort::Ratio);
    let mut draw = Draw(91);
    let of: Vec<u32> = (0..300).map(|_| draw.argb()).collect();
    // Two halves with colours of their own.
    let picture = Picture::new(64, 64, |x, _| {
        let own = draw.below(150);
        of[if x < 32 { own } else { 150 + own }]
    });
    let parting = Parting {
        tiles: 64,
        groups: 4,
        rounds: 2,
    };
    for cache_bits in 0..=MAX_CACHE_BITS {
        let hits = Hits::new(&picture.pixels, cache_bits);
        let alphabets = Alphabets::new(cache_bits);
        let mut counts = vec![0u32; alphabets.len()];
        walk(
            &picture.pixels,
            &vec![LITERAL; picture.pixels.len()],
            cache_bits,
            |_, token| alphabets.visit(token, |symbol, _, _| counts[symbol] += 1),
        );
        let prices = Prices::new(Log::table(), alphabets, &counts);
        let finder = Finder::new(picture.raster(), SEARCH);
        let moves = finder.cheapest(&[prices], &Groups::one(), &hits);
        let sent = Sent {
            raster: picture.raster(),
            moves: &moves,
            cache_bits,
        };
        for groups in [Groups::one(), part(Log::table(), &sent, &parting)] {
            let mut to = Sink::default();
            // No transforms.
            to.put(0, 1);
            encoder.entropy_coded(&sent, Some(&groups), &mut to);
            let read = read(&to, &picture);
            assert_eq!(read, picture.pixels, "{cache_bits} bits, {}", groups.count);
        }
    }
}

// ---- the codes --------------------------------------------------------------

/// **Every prefix code reads back**, simple and normal, of no symbol to all of
/// them, as it is and evened out; and one picked over more is no longer.
#[test]
fn prefix_codes_read_back() {
    let log = Log::table();
    let mut draw = Draw(0x9e37);
    for case in 0..240 {
        let size = [256, 280, 40, 280 + 2_048, 280 + 16][case % 5];
        let used = match case % 6 {
            0 => case / 6 % 4,
            1 => size,
            _ => draw.below(size.min(400)),
        };
        let mut counts = vec![0u32; size];
        for _ in 0..used {
            counts[draw.below(size)] = match case % 4 {
                0 => 1,
                1 => 1 + draw.below(50) as u32,
                2 => 1 << draw.below(18),
                // Neighbours that are alike.
                _ => 1_000 + draw.below(30) as u32,
            };
        }
        if case % 6 == 1 {
            counts.fill(7);
        }
        let mut last = u64::MAX;
        for evened in [0, 1, 4] {
            let mut sink = Sink::default();
            let words = write_code(log, &counts, evened, &mut sink);
            let of = counts.iter().zip(&words);
            let of = of.map(|(&count, word)| u64::from(count) * u64::from(word.1));
            let bits = sink.len() + of.sum::<u64>();
            assert!(bits <= last, "case {case}: {bits} bits, of {evened} more");
            last = bits;

            let sent = (0..size).filter(|&symbol| counts[symbol] > 0);
            for symbol in sent.clone() {
                sink.code(words[symbol]);
            }
            sink.align();
            let mut bits = Bits::new(&sink.out);
            let read = read_code(&mut bits, size);
            let read = read.unwrap_or_else(|error| panic!("case {case}: {error}"));
            for symbol in sent {
                let is = read.decode(&mut bits).map(usize::from);
                assert_eq!(is, Some(symbol), "case {case}, {size} symbols");
            }
            assert!(!bits.overrun());
        }
    }
}

/// **A code's price is about what it costs**, header and all: within a tenth, or
/// a few bytes, of what is written.
#[test]
fn a_code_is_priced_about_right() {
    let log = Log::table();
    let mut draw = Draw(101);
    for case in 0..200 {
        let size = [256, 280, 40, 280 + 256][case % 4];
        let mut counts = vec![0u32; size];
        for _ in 0..1 + draw.below(4_000) {
            // More of the low values, as what predictors leave has.
            let value = draw.below(size) * draw.below(size) / size;
            counts[value * draw.below(1 + case % 3) / 2] += 1;
        }
        let mut sink = Sink::default();
        let words = write_code(log, &counts, 0, &mut sink);
        let sent = counts.iter().zip(&words);
        let sent = sent.map(|(&count, word)| u64::from(count) * u64::from(word.1));
        let bits = sink.len() + sent.sum::<u64>();
        let price = code_price(log, &counts) / BIT;
        assert!(
            price.abs_diff(bits) <= bits / 10 + 40,
            "case {case}: priced at {price} bits, and {bits} long"
        );
    }
}

/// **Runs of code lengths expand to what they stand for**, of every length up to
/// an alphabet's, by §3.7.2.1.2's rules.
#[test]
fn code_lengths_are_sent_in_runs() {
    let expand = |sent: &[(u8, u8)]| -> Vec<u8> {
        let mut out = Vec::new();
        let mut before = 8;
        for &(symbol, extra) in sent {
            let (length, run) = match symbol {
                16 => (before, 3 + usize::from(extra)),
                17 => (0, 3 + usize::from(extra)),
                18 => (0, 11 + usize::from(extra)),
                length => (length, 1),
            };
            assert!(match symbol {
                16 => extra < 4,
                17 => extra < 8,
                18 => extra < 128,
                _ => extra == 0,
            });
            before = if length > 0 { length } else { before };
            out.extend(std::iter::repeat_n(length, run));
        }
        out
    };
    for run in 1..700 {
        for (length, before) in [(0, 3), (5, 5), (5, 0), (8, 8), (8, 2)] {
            let lengths = [vec![before], vec![length; run], vec![2]].concat();
            assert_eq!(expand(&length_symbols(&lengths)), lengths);
            assert_eq!(expand(&length_symbols(&lengths[1..])), lengths[1..]);
        }
    }
    // A run of the length that was read last needs no more than repeats of it,
    // noughts between or not, and of eight none was read.
    assert_eq!(length_symbols(&[8; 12]), [(16, 3), (16, 3)]);
    assert_eq!(length_symbols(&[4, 0, 4, 4, 4]), [(4, 0), (0, 0), (16, 0)]);
}

/// **Tiles share codes where they are alike and have their own where not**, and
/// an image that is all alike has one group.
#[test]
fn tiles_that_differ_have_codes_of_their_own() {
    let log = Log::table();
    let mut draw = Draw(111);
    let parting = Parting {
        tiles: 256,
        groups: 8,
        rounds: 2,
    };
    let mut groups = |kinds: usize| {
        let picture = Picture::new(128, 128, |x, y| {
            let kind = (x / 32 + y / 32) % kinds;
            OPAQUE | ((kind * 80 + draw.below(20)) as u32) << 8
        });
        let moves = vec![LITERAL; picture.pixels.len()];
        let sent = Sent {
            raster: picture.raster(),
            moves: &moves,
            cache_bits: 0,
        };
        let groups = part(log, &sent, &parting);
        for at in 0..128 * 128 {
            let (x, y) = (at % 128, at / 128);
            let expect = (x / 32 + y / 32) % kinds;
            assert_eq!(groups.row(y).of(x), expect, "{kinds} kinds at {x}, {y}");
        }
        let counts = groups.counts(&sent);
        assert_eq!(counts.len(), kinds);
        groups.count
    };
    assert_eq!(groups(1), 1);
    assert_eq!(groups(2), 2);
    assert_eq!(groups(3), 3);
}
