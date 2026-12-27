//! The encoder: held to another's files, and then to the decoder beside it.
//!
//! # What each half is worth
//!
//! The decoder and the encoder share their code tables, the state that adapts
//! and the headers' types, so a file read back says that nothing is lost and
//! that the two agree. It says nothing of T.832. What does is
//! [`the_fixtures_come_out_as_their_own_bytes`]: the platform's encoder wrote
//! the fixtures, a lossless codestream leaves an encoder no choice below its
//! headers, and this one's tile packets are the platform's, byte for byte, in
//! every pixel format, at every overlap mode, in one tile and in four, and in
//! both orders. A wrong step of a pre-filter, of the transform, of a prediction
//! or of a code would change them.
//!
//! What no fixture has — an overlap of both levels over soft tiles, hard tiles,
//! sides that are no multiple of 16 — is held by the round trips alone, with
//! the forward filters taken from Annex D's text and the inverse from clause
//! 9's.

use std::path::Path;

use crate::exif::ImageOrientation;
use crate::jxr::bitstream::BitReader;
use crate::jxr::container::{self, JxrChannels};
use crate::jxr::headers::{BandsPresent, CodedImageHeaders};
use crate::jxr::{
    jxr_decode, jxr_encode, JxrBandQuantizers, JxrCoding, JxrEncodeError, JxrImage, JxrOptions,
    JxrOrder, JxrOverlap, JxrQuantizers, JxrSource, JxrTiles,
};
use crate::Limits;

const OVERLAPS: [JxrOverlap; 3] = [
    JxrOverlap::None,
    JxrOverlap::Samples,
    JxrOverlap::SamplesAndMeans,
];
const ORDERS: [JxrOrder; 2] = [JxrOrder::Spatial, JxrOrder::Frequency];
const CHANNELS: [JxrChannels; 5] = [
    JxrChannels::Gray,
    JxrChannels::Rgb,
    JxrChannels::Bgr,
    JxrChannels::Rgba,
    JxrChannels::Bgra,
];

fn decoded(file: &[u8]) -> JxrImage {
    let image = jxr_decode(file, &Limits::new(1 << 26)).expect("it decodes");
    assert!(image.complete, "{:?}", image.warnings);
    assert_eq!(image.warnings, []);
    image
}

/// A decode as a source again.
fn source_of(image: &JxrImage) -> JxrSource<'_> {
    JxrSource {
        width: image.width,
        height: image.height,
        channels: image.format.channels,
        bits_per_component: image.format.bits_per_component,
        stride: image.data.len() / image.height as usize,
        data: &image.data,
    }
}

/// The coded images of a file, the primary one and the alpha's.
fn coded_images(file: &[u8]) -> Vec<&[u8]> {
    let container = container::read(file).expect("an Annex A file");
    assert_eq!(container.warnings, []);
    let ranges = [Some(container.image), container.alpha];
    ranges.into_iter().flatten().map(|at| &file[at]).collect()
}

fn headers_of(codestream: &[u8]) -> CodedImageHeaders {
    let mut warnings = Vec::new();
    let mut r = BitReader::new(codestream);
    let headers = CodedImageHeaders::read(&mut r, &mut warnings).expect("headers");
    assert_eq!(warnings, []);
    headers
}

/// The tile packets, in the order of the index table.
fn packets<'a>(codestream: &'a [u8], headers: &CodedImageHeaders) -> Vec<&'a [u8]> {
    let from = &codestream[headers.tile_base as usize..];
    let offsets = &headers.index_offsets;
    let of = |&at: &u64| {
        let end = offsets.iter().copied().filter(|&next| next > at).min();
        &from[at as usize..end.map_or(from.len(), |end| end as usize)]
    };
    offsets.iter().map(of).collect()
}

/// **The encoder's packets are the platform's.** Each lossless fixture, decoded
/// and coded again as it was coded, comes to the same bytes in every tile
/// packet, the alpha plane's among them.
#[test]
fn the_fixtures_come_out_as_their_own_bytes() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/jxr");
    let mut compared = 0;
    for name in [
        "gray8",
        "gray16",
        "rgb24",
        "bgr24",
        "bgr32",
        "bgra32",
        "rgb48",
        "rgba64",
        "overlap0",
        "overlap1",
        "overlap2",
        "tiled",
        "tiled_gray",
        "frequency",
        "frequency_tiled",
    ] {
        let file = std::fs::read(dir.join(format!("{name}.jxr"))).expect("a committed fixture");
        let image = decoded(&file);
        let theirs = coded_images(&file);
        let of = headers_of(theirs[0]).image;
        let first = |of: &[u32]| of[1] - of[0];
        let options = JxrOptions {
            coding: JxrCoding::Lossless,
            overlap: OVERLAPS[usize::from(of.overlap_mode)],
            order: ORDERS[usize::from(of.frequency_mode)],
            tiles: of.tiling.then(|| JxrTiles {
                size: (first(&of.left_mb_of_tile), first(&of.top_mb_of_tile)),
                hard: of.hard_tiling,
            }),
            orientation: image.orientation,
            resolution: image.resolution,
        };
        let ours = jxr_encode(&source_of(&image), &options).expect("the raster encodes");
        assert_eq!(decoded(&ours).data, image.data, "{name}");
        let ours = coded_images(&ours);
        assert_eq!(ours.len(), theirs.len(), "{name}");
        for (ours, theirs) in ours.into_iter().zip(theirs) {
            let (our, their) = (headers_of(ours), headers_of(theirs));
            assert_eq!(our.image, their.image, "{name}");
            let (ours, theirs) = (packets(ours, &our), packets(theirs, &their));
            assert_eq!(ours.len(), theirs.len(), "{name}");
            for (n, (ours, theirs)) in ours.iter().zip(&theirs).enumerate() {
                // 8.7.10.2: the byte after the start code "may have any value",
                // and the platform's says which tile and which band this is.
                let but_one = |of: &[u8]| [&of[..3], &of[4..]].concat();
                let (ours, theirs) = (but_one(ours), but_one(theirs));
                let same = ours.iter().zip(&theirs).take_while(|(a, b)| a == b);
                let same = same.count();
                assert!(
                    ours == theirs,
                    "{name}: packet {n} is another from byte {same} of {} and {}",
                    ours.len(),
                    theirs.len()
                );
                compared += 1;
            }
        }
    }
    // Eleven single-tile spatial files, two of them with an alpha plane, two of
    // four tiles, and two in frequency order of four bands to a tile.
    assert_eq!(compared, 13 + 2 * 4 + 4 + 16);
}

// --- pictures no fixture has ----------------------------------------------

/// Numbers below a bound, one after another.
struct Draw(u32);

impl Draw {
    fn below(&mut self, bound: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) % bound
    }
}

/// What a picture is made of.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Content {
    /// One value a channel.
    Flat,
    /// Every sample on its own, over the whole range.
    Noise,
    /// Slopes with something on them, as a photo is.
    Slopes,
    /// Black shapes on white, as a page is.
    Page,
    /// The least and the most there is, turn about in fours: the most that any
    /// coefficient comes to.
    Extremes,
}

const CONTENTS: [Content; 5] = [
    Content::Flat,
    Content::Noise,
    Content::Slopes,
    Content::Page,
    Content::Extremes,
];

/// A picture, its samples in the layout of [`JxrSource`] with a few bytes of
/// something else after each row.
struct Picture {
    width: u32,
    height: u32,
    channels: JxrChannels,
    bits: u8,
    stride: usize,
    data: Vec<u8>,
}

impl Picture {
    fn new(
        (width, height): (u32, u32),
        channels: JxrChannels,
        bits: u8,
        content: Content,
    ) -> Picture {
        let mut draw = Draw(0x9E37_79B9 ^ width << 8 ^ height);
        let most = (1u32 << bits) - 1;
        let count = u32::from(channels.count());
        let mut data = Vec::new();
        for y in 0..height {
            for x in 0..width {
                for c in 0..count {
                    let value = match content {
                        Content::Flat => most / 5 * (c + 1),
                        Content::Noise => draw.below(most + 1),
                        Content::Slopes => {
                            let slope = most / 7 * c + most / 200 * (2 * x + y);
                            slope % most + draw.below(most / 40 + 1)
                        }
                        Content::Page => {
                            if (x / 3 * 5 + y / 5 * 3) % 7 < 2 && y % 9 < 6 {
                                most / 9 * c
                            } else {
                                most
                            }
                        }
                        Content::Extremes => most * ((x / 4 + y / 4 + c) % 2),
                    };
                    let value = value.min(most);
                    let bytes = (value as u16).to_le_bytes();
                    data.extend_from_slice(&bytes[..usize::from(bits / 8)]);
                }
            }
            data.extend([0xA5; 3]);
        }
        let stride = data.len() / height as usize;
        Picture {
            width,
            height,
            channels,
            bits,
            stride,
            data,
        }
    }

    fn source(&self) -> JxrSource<'_> {
        JxrSource {
            width: self.width,
            height: self.height,
            channels: self.channels,
            bits_per_component: self.bits,
            stride: self.stride,
            data: &self.data,
        }
    }

    fn encoded(&self, options: &JxrOptions) -> Vec<u8> {
        jxr_encode(&self.source(), options).expect("a picture there is")
    }

    /// The samples, each pixel's in the order `channels` has them.
    fn samples(&self, channels: JxrChannels) -> Vec<u8> {
        let of = |channels| match channels {
            JxrChannels::Gray => &[0usize][..],
            JxrChannels::Rgb => &[0, 1, 2],
            JxrChannels::Bgr => &[2, 1, 0],
            JxrChannels::Rgba => &[0, 1, 2, 3],
            JxrChannels::Bgra => &[2, 1, 0, 3],
        };
        let (from, to) = (of(self.channels), of(channels));
        let sample = usize::from(self.bits / 8);
        let mut out = Vec::new();
        for row in self.data.chunks(self.stride) {
            let row = &row[..self.width as usize * from.len() * sample];
            for pixel in row.chunks(from.len() * sample) {
                for channel in to {
                    let at = from.iter().position(|of| of == channel).expect("it has it");
                    out.extend_from_slice(&pixel[at * sample..(at + 1) * sample]);
                }
            }
        }
        out
    }
}

/// `file` gives back every sample of `picture`.
fn gives_back(picture: &Picture, file: &[u8], what: &dyn core::fmt::Debug) {
    let image = decoded(file);
    assert_eq!((image.width, image.height), (picture.width, picture.height));
    assert_eq!(image.bits_per_component(), picture.bits);
    let same = image.data == picture.samples(image.format.channels);
    assert!(
        same,
        "{what:?}: another picture of {} by {} in {:?} at {} bits",
        picture.width, picture.height, picture.channels, picture.bits
    );
}

fn tiles(size: (u32, u32), hard: bool) -> Option<JxrTiles> {
    Some(JxrTiles { size, hard })
}

/// **A lossless file gives back every sample**, of every kind of samples and of
/// every kind of picture.
#[test]
fn a_lossless_file_gives_back_every_sample() {
    for channels in CHANNELS {
        for bits in [8, 16] {
            for (n, content) in CONTENTS.into_iter().enumerate() {
                let picture = Picture::new((37, 21), channels, bits, content);
                let options = JxrOptions {
                    overlap: OVERLAPS[n % 3],
                    order: ORDERS[n % 2],
                    ..JxrOptions::default()
                };
                gives_back(&picture, &picture.encoded(&options), &(content, options));
            }
        }
    }
}

/// **Whatever the tiles, the overlap and the order**, soft tiles lapped over at
/// both levels and tiles of one macroblock among them.
#[test]
fn a_lossless_file_gives_back_every_sample_in_any_tiles() {
    for content in [Content::Noise, Content::Slopes] {
        let picture = Picture::new((71, 52), JxrChannels::Rgb, 8, content);
        for overlap in OVERLAPS {
            for order in ORDERS {
                for (size, hard) in [
                    ((1, 1), false),
                    ((1, 1), true),
                    ((2, 3), false),
                    ((3, 1), true),
                    ((2, 2), true),
                    ((9, 9), false),
                ] {
                    let options = JxrOptions {
                        overlap,
                        order,
                        tiles: tiles(size, hard),
                        ..JxrOptions::default()
                    };
                    gives_back(&picture, &picture.encoded(&options), &options);
                }
            }
        }
    }
}

/// **Sides of any length there is**, from one pixel, and past the 65 536 that a
/// short header has room for.
#[test]
fn a_side_is_of_any_length() {
    let options = JxrOptions {
        overlap: JxrOverlap::SamplesAndMeans,
        ..JxrOptions::default()
    };
    for size in [
        (1, 1),
        (1, 40),
        (40, 1),
        (15, 17),
        (16, 16),
        (17, 15),
        (33, 48),
        (300, 2),
    ] {
        let picture = Picture::new(size, JxrChannels::Rgba, 8, Content::Slopes);
        gives_back(&picture, &picture.encoded(&options), &size);
    }
    for (width, short) in [(1 << 16, true), ((1 << 16) + 1, false)] {
        for size in [(width, 1), (1, width)] {
            let picture = Picture::new(size, JxrChannels::Gray, 8, Content::Page);
            let file = picture.encoded(&JxrOptions::default());
            assert_eq!(headers_of(coded_images(&file)[0]).image.short_header, short);
            gives_back(&picture, &file, &size);
        }
    }
    // A tile's own side has eight bits in a short header.
    let picture = Picture::new((4801, 9), JxrChannels::Gray, 8, Content::Page);
    for (across, short) in [(255, true), (256, false)] {
        let options = JxrOptions {
            tiles: tiles((across, 1), false),
            ..JxrOptions::default()
        };
        let file = picture.encoded(&options);
        let image = headers_of(coded_images(&file)[0]).image;
        assert_eq!((image.short_header, image.num_ver_tiles), (short, 2));
        gives_back(&picture, &file, &across);
    }
}

/// **One picture is one file, whatever it is held in**: the order of its
/// channels, and how far apart its rows are.
#[test]
fn a_picture_is_one_file_whatever_it_is_held_in() {
    let options = JxrOptions {
        coding: JxrCoding::Lossy(JxrQuantizers::uniform(20)),
        ..JxrOptions::default()
    };
    for bits in [8, 16] {
        for (one, other) in [
            (JxrChannels::Rgba, JxrChannels::Bgra),
            (JxrChannels::Rgb, JxrChannels::Bgr),
        ] {
            let picture = Picture::new((30, 18), one, bits, Content::Slopes);
            let turned = Picture {
                channels: other,
                stride: picture.samples(other).len() / 18,
                data: picture.samples(other),
                ..picture
            };
            let images = [&picture, &turned].map(|of| of.encoded(&options));
            let [a, b] = images.each_ref().map(|file| coded_images(file));
            assert_eq!(a, b, "{one:?} and {other:?} at {bits} bits");
            // Table A.6 has both orders of three channels at eight bits alone.
            let formats = images.each_ref().map(|file| decoded(file).format.channels);
            let both = !one.has_alpha() && bits == 8;
            assert_eq!(formats[0] != formats[1], both, "{formats:?}");
        }
    }
}

// --- what is lost, and what is not ----------------------------------------

fn lossy(by: JxrQuantizers) -> JxrOptions {
    JxrOptions {
        coding: JxrCoding::Lossy(by),
        overlap: JxrOverlap::Samples,
        ..JxrOptions::default()
    }
}

/// The squares of the differences of two pictures' samples, and the largest
/// difference.
fn differences(picture: &Picture, image: &JxrImage) -> (u64, u32) {
    let want = picture.samples(image.format.channels);
    let sample = usize::from(picture.bits / 8);
    let of = |bytes: &[u8]| match *bytes {
        [low, high] => u32::from(u16::from_le_bytes([low, high])),
        _ => u32::from(bytes[0]),
    };
    let pairs = image.data.chunks(sample).zip(want.chunks(sample));
    pairs.fold((0, 0), |(sum, most), (a, b)| {
        let apart = of(a).abs_diff(of(b));
        (sum + u64::from(apart).pow(2), most.max(apart))
    })
}

/// **How far a lossy file is off is set by its quantizers**, `Q` being the one
/// that is all of them: the mean of the squares of the samples' errors is no more
/// than a quarter of `Q`'s square and a twelfth.
///
/// A coefficient rounded to the nearest of its multiples is off by a twelfth of
/// that square in the mean. The transform keeps the sum of squares, and its
/// overlap nearly so. Undone, the colour transform gives each channel all of the
/// luma's, a quarter of one chroma's and a sixth of the other's in the mean, and
/// what the highpass coefficients lose besides, for not being rounded to the
/// nearest, is under half as much again. The twelfth at the end is the samples'
/// own rounding.
#[test]
fn what_is_lost_is_set_by_the_quantizers() {
    for (channels, bits) in [
        (JxrChannels::Gray, 8),
        (JxrChannels::Rgb, 8),
        (JxrChannels::Rgb, 16),
    ] {
        for content in [Content::Noise, Content::Slopes, Content::Extremes] {
            let picture = Picture::new((53, 38), channels, bits, content);
            let count = picture.samples(channels).len() as u64;
            for overlap in OVERLAPS {
                let (mut before, mut bytes) = (u64::MAX, 0);
                for (parameter, by) in [(96, 128), (64, 32), (32, 8), (16, 4), (4, 1)] {
                    let options = JxrOptions {
                        overlap,
                        ..lossy(JxrQuantizers::uniform(parameter))
                    };
                    let file = picture.encoded(&options);
                    let (squares, _) = differences(&picture, &decoded(&file));
                    let what = format!("{channels:?} {bits} {content:?} {overlap:?} {parameter}");
                    assert!(
                        squares * 12 <= count * (3 * by * by + 1),
                        "{what}: {squares} over {count} samples"
                    );
                    // Blocks of nothing but the least and the most are all but a
                    // coefficient or two, which any quantizer may happen to hit.
                    let falls = content == Content::Extremes || squares < before;
                    assert!(falls, "{what}: {squares} after {before}");
                    assert!(file.len() > bytes, "{what}: {} after {bytes}", file.len());
                    (before, bytes) = (squares, file.len());
                }
            }
        }
    }
}

/// **The least there is to lose is next to nothing**: at parameters of 0 no
/// sample is off by more than one.
#[test]
fn the_finest_quantizers_are_within_a_value() {
    for (channels, bits) in [(JxrChannels::Rgb, 8), (JxrChannels::Gray, 16)] {
        for content in CONTENTS {
            let picture = Picture::new((40, 33), channels, bits, content);
            let image = decoded(&picture.encoded(&lossy(JxrQuantizers::uniform(0))));
            let (_, most) = differences(&picture, &image);
            assert!(most <= 1, "{channels:?} {content:?}: off by {most}");
        }
    }
}

/// **A flat picture stays flat**, to one value, however coarse its quantizers,
/// and its colour as near as the mean's quantizer has it: that is a sixteenth of
/// it, there being sixteen by sixteen samples to a mean.
#[test]
fn a_flat_picture_stays_flat() {
    for overlap in OVERLAPS {
        for (parameter, by) in [(16, 4), (64, 32), (96, 128), (128, 512)] {
            let picture = Picture::new((50, 40), JxrChannels::Rgb, 8, Content::Flat);
            let options = JxrOptions {
                overlap,
                ..lossy(JxrQuantizers::uniform(parameter))
            };
            let image = decoded(&picture.encoded(&options));
            let first = &image.data[..3];
            let near = |pixel: &[u8]| pixel.iter().zip(first).all(|(a, b)| a.abs_diff(*b) < 2);
            assert!(image.data.chunks(3).all(near), "{options:?}");
            let (_, most) = differences(&picture, &image);
            // Half of the quantizer in each of three channels, and a rounding.
            assert!(most <= by * 3 / 2 / 16 + 1, "{options:?}: off by {most}");
        }
    }
}

/// **Each parameter is its own band's and its own channel's**: made coarse by
/// itself, each leaves a picture of its own, and an alpha is kept whole unless it
/// is given one.
#[test]
fn each_quantizer_is_its_bands_and_its_channels() {
    let picture = Picture::new((64, 48), JxrChannels::Rgba, 8, Content::Slopes);
    let fine = JxrQuantizers::uniform(4);
    let alpha =
        |image: &JxrImage| -> Vec<u8> { image.data.iter().skip(3).step_by(4).copied().collect() };
    let colours = |image: &JxrImage| -> Vec<u8> {
        let pixels = image.data.chunks(4);
        pixels.flat_map(|pixel| pixel[..3].to_vec()).collect()
    };
    let first = decoded(&picture.encoded(&lossy(fine)));
    let given = picture.samples(first.format.channels);
    let given: Vec<u8> = given.into_iter().skip(3).step_by(4).collect();
    assert_eq!(alpha(&first), given, "the alpha is coded without loss");
    let mut seen = vec![colours(&first)];
    let bands: [fn(&mut JxrBandQuantizers) -> &mut u8; 3] =
        [|of| &mut of.dc, |of| &mut of.lowpass, |of| &mut of.highpass];
    let channels: [fn(&mut JxrQuantizers) -> &mut JxrBandQuantizers; 3] = [
        |of| &mut of.luma,
        |of| &mut of.chroma[0],
        |of| &mut of.chroma[1],
    ];
    for channel in channels {
        for band in bands {
            let mut by = fine;
            *band(channel(&mut by)) = 72;
            let image = decoded(&picture.encoded(&lossy(by)));
            assert_eq!(alpha(&image), given);
            assert!(!seen.contains(&colours(&image)), "{by:?}");
            seen.push(colours(&image));
        }
    }
    let mut by = fine;
    by.alpha = Some(JxrBandQuantizers::uniform(60));
    let image = decoded(&picture.encoded(&lossy(by)));
    assert_eq!(colours(&image), colours(&first));
    assert_ne!(alpha(&image), given);
}

// --- tiles and packets -----------------------------------------------------

/// **A hard tile is coded by itself**: whatever becomes of another, its packets
/// are what they were. Lapped over, those beside it change.
#[test]
fn a_hard_tile_is_coded_by_itself() {
    let picture = Picture::new((96, 64), JxrChannels::Rgb, 8, Content::Slopes);
    let mut other = Picture::new((96, 64), JxrChannels::Rgb, 8, Content::Slopes);
    // Up to the first tile's right and bottom edges.
    for row in other.data.chunks_mut(picture.stride).take(32) {
        row[..48 * 3].iter_mut().for_each(|sample| *sample ^= 0x55);
    }
    for overlap in [JxrOverlap::Samples, JxrOverlap::SamplesAndMeans] {
        for hard in [true, false] {
            let options = JxrOptions {
                overlap,
                tiles: tiles((3, 2), hard),
                ..JxrOptions::default()
            };
            let files = [&picture, &other].map(|of| of.encoded(&options));
            let [a, b] = files.each_ref().map(|file| {
                let image = coded_images(file)[0];
                packets(image, &headers_of(image))
            });
            let same: Vec<bool> = a.iter().zip(&b).map(|(a, b)| a == b).collect();
            assert_eq!(same, [false, hard, hard, hard], "{options:?}");
        }
    }
}

/// **In frequency order a file is a smaller picture first**: the means of every
/// tile, then what they lack, and the packets are where the index table has them
/// with nothing between.
#[test]
fn frequency_order_puts_the_means_first() {
    let picture = Picture::new((96, 64), JxrChannels::Rgb, 8, Content::Slopes);
    let options = JxrOptions {
        order: JxrOrder::Frequency,
        tiles: tiles((3, 2), false),
        ..JxrOptions::default()
    };
    let file = picture.encoded(&options);
    let image = coded_images(&file)[0];
    let headers = headers_of(image);
    let packets = packets(image, &headers);
    assert_eq!(packets.len(), 16);
    let mut at = 0;
    for band in 0..4 {
        for tile in 0..4 {
            assert_eq!(headers.index_offsets[tile * 4 + band], at);
            at += packets[tile * 4 + band].len() as u64;
        }
    }
    assert_eq!(headers.tile_base + at, image.len() as u64);
    // One tile's in spatial order is what the four bands' are, but for their
    // start codes and what fills their last bytes.
    let spatial = JxrOptions {
        order: JxrOrder::Spatial,
        ..options
    };
    let file = picture.encoded(&spatial);
    let image = coded_images(&file)[0];
    let whole = self::packets(image, &headers_of(image));
    for (tile, whole) in whole.iter().enumerate() {
        let bands: usize = packets[tile * 4..][..4].iter().map(|of| of.len() - 4).sum();
        let whole = whole.len() - 4;
        assert!((whole..whole + 4).contains(&bands), "{whole} and {bands}");
    }
}

// --- the headers and the container ----------------------------------------

/// **The headers say what was asked**, and a grey image of one parameter says it
/// once.
#[test]
fn the_headers_say_what_was_asked() {
    let picture = Picture::new((70, 41), JxrChannels::Rgb, 16, Content::Slopes);
    let mut by = JxrQuantizers::uniform(9);
    by.luma.dc = 5;
    by.chroma[1].highpass = 90;
    let options = JxrOptions {
        coding: JxrCoding::Lossy(by),
        overlap: JxrOverlap::SamplesAndMeans,
        order: JxrOrder::Frequency,
        tiles: tiles((2, 2), true),
        orientation: ImageOrientation::RightTop,
        resolution: Some((300.0, 150.5)),
    };
    let file = picture.encoded(&options);
    let image = decoded(&file);
    assert_eq!(image.orientation, options.orientation);
    assert_eq!(image.resolution, options.resolution);
    let headers = headers_of(coded_images(&file)[0]);
    let of = &headers.image;
    assert!(of.hard_tiling && of.tiling && of.frequency_mode && of.index_table_present);
    assert_eq!((of.overlap_mode, of.spatial_xfrm_subordinate), (2, 4));
    assert_eq!(of.left_mb_of_tile, [0, 2, 4, 5]);
    assert_eq!(of.top_mb_of_tile, [0, 2, 3]);
    assert_eq!((of.bottom_margin, of.right_margin), (7, 10));
    let plane = &headers.primary;
    assert!(plane.scaled && plane.bands_present == BandsPresent::All);
    let sets = |of: &Option<crate::jxr::headers::QpSets>| of.clone().expect("a set").sets;
    let dc = plane.dc_qp.clone().expect("a set").per_component;
    assert_eq!(dc, [5, 9, 9]);
    assert_eq!(sets(&plane.lp_qp)[0].per_component, [9, 9, 9]);
    assert_eq!(sets(&plane.hp_qp)[0].per_component, [9, 9, 90]);

    // Without loss there is nothing to scale and every quantizer is 1.
    let file = picture.encoded(&JxrOptions::default());
    let headers = headers_of(coded_images(&file)[0]);
    assert!(!headers.primary.scaled && !headers.image.index_table_present);
    assert_eq!(sets(&headers.primary.lp_qp)[0].per_component, [0, 0, 0]);
    assert_eq!(headers.index_offsets, [0]);
}

/// **Every orientation there is comes back**, from the container and from a
/// codestream without one.
#[test]
fn every_orientation_comes_back() {
    let picture = Picture::new((9, 7), JxrChannels::Gray, 8, Content::Page);
    for orientation in ImageOrientation::ALL {
        let options = JxrOptions {
            orientation,
            ..JxrOptions::default()
        };
        let file = picture.encoded(&options);
        assert_eq!(decoded(&file).orientation, orientation);
        assert_eq!(decoded(coded_images(&file)[0]).orientation, orientation);
        assert_eq!(
            crate::picture_shown(&file).orientation,
            (orientation != ImageOrientation::TopLeft).then_some(orientation)
        );
    }
}

/// Annex B's level and profile, which [`CodedImageHeaders`] does not keep: the
/// four bytes before the tiles.
fn conformance(codestream: &[u8]) -> [u8; 4] {
    let base = headers_of(codestream).tile_base as usize;
    codestream[base - 4..base].try_into().expect("four bytes")
}

/// **The level is the lowest whose bounds an image keeps** (Table B.1): each of
/// them by one more than the last allows.
#[test]
fn an_image_says_the_lowest_level_it_keeps_to() {
    let level = |size, bits, by: Option<JxrTiles>| {
        let picture = Picture::new(size, JxrChannels::Gray, bits, Content::Flat);
        let options = JxrOptions {
            tiles: by,
            ..JxrOptions::default()
        };
        let [profile, level, reserved, last] =
            conformance(coded_images(&picture.encoded(&options))[0]);
        assert_eq!((profile, reserved, last), (55, 0, 1));
        level
    };
    assert_eq!(level((16, 16), 8, None), 4);
    // A side: under 2^10 for the tile that is the whole image, so 1 008 of them.
    assert_eq!(level((1008, 16), 8, None), 4);
    assert_eq!(level((1009, 16), 8, None), 8);
    assert_eq!(level((1009, 16), 8, tiles((32, 1), false)), 4);
    assert_eq!(level((1025, 16), 8, tiles((32, 1), false)), 8);
    // Tiles in a row: sixteen of them.
    assert_eq!(level((256, 16), 8, tiles((1, 1), false)), 4);
    assert_eq!(level((257, 16), 8, tiles((1, 1), false)), 8);
    // A tile of a side of 4 096 is in no level that has a bound on it.
    assert_eq!(level((4080, 16), 8, None), 16);
    assert_eq!(level((4081, 16), 8, None), 255);
    assert_eq!(level((4097, 16), 8, tiles((128, 1), false)), 32);
    assert_eq!(level(((1 << 16) + 1, 1), 8, tiles((128, 1), false)), 255);
}

/// **What is no picture is refused by name**, and so is what T.832 has no room
/// to say.
#[test]
fn what_is_no_picture_is_refused_by_name() {
    let picture = Picture::new((20, 10), JxrChannels::Rgb, 16, Content::Flat);
    let of = |change: &dyn Fn(&mut JxrSource<'_>, &mut JxrOptions)| {
        let (mut source, mut options) = (picture.source(), JxrOptions::default());
        change(&mut source, &mut options);
        jxr_encode(&source, &options).expect_err("a refusal")
    };
    for (width, height) in [(0, 10), (20, 0), (u32::MAX - 14, 10), (20, u32::MAX)] {
        let error = of(&|source, _| (source.width, source.height) = (width, height));
        assert_eq!(error, JxrEncodeError::BadDimensions { width, height });
    }
    for bits in [0, 1, 10, 32] {
        let error = of(&|source, _| source.bits_per_component = bits);
        assert_eq!(error, JxrEncodeError::BadDepth(bits));
    }
    assert_eq!(
        of(&|source, _| source.stride = 119),
        JxrEncodeError::ShortStride {
            stride: 119,
            row_bytes: 120
        }
    );
    let need = 9 * picture.stride as u64 + 120;
    assert_eq!(
        of(&|source, _| source.data = &source.data[..need as usize - 1]),
        JxrEncodeError::ShortData {
            have: need as usize - 1,
            need
        }
    );
    // The last row may end where its pixels do.
    let short = JxrSource {
        data: &picture.data[..need as usize],
        ..picture.source()
    };
    let whole = jxr_encode(&picture.source(), &JxrOptions::default());
    assert_eq!(jxr_encode(&short, &JxrOptions::default()), whole);
    for size in [(0, 1), (1, 0)] {
        let (width, height) = size;
        let error = of(&|_, options| options.tiles = tiles(size, false));
        assert_eq!(error, JxrEncodeError::BadTileSize { width, height });
    }
    for resolution in [
        (0.0, 96.0),
        (96.0, -1.0),
        (f32::NAN, 96.0),
        (96.0, f32::INFINITY),
    ] {
        let error = of(&|_, options| options.resolution = Some(resolution));
        assert!(matches!(error, JxrEncodeError::BadResolution { .. }));
        assert!(!error.to_string().is_empty());
    }
    // 8.3.23 has room for 4 096 tiles in a row, and the decoder reads 65 535.
    let wide = Picture::new((65_552, 1), JxrChannels::Gray, 8, Content::Flat);
    let options = JxrOptions {
        tiles: tiles((1, 1), false),
        ..JxrOptions::default()
    };
    assert_eq!(
        jxr_encode(&wide.source(), &options),
        Err(JxrEncodeError::TooManyTiles {
            across: 4097,
            down: 1
        })
    );
    let many = Picture::new((4096, 4096), JxrChannels::Gray, 8, Content::Flat);
    assert_eq!(
        jxr_encode(&many.source(), &options),
        Err(JxrEncodeError::TooManyTiles {
            across: 256,
            down: 256
        })
    );
}
