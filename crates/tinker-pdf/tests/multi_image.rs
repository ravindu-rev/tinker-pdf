//! Files of more than one picture, opened as documents by `Document::open`: each
//! frame of an animated GIF and of an animated WebP a page, as the animation
//! shows it.
//!
//! The files are written here, block by block and chunk by chunk, and what each
//! page should show is composited here too, from the same clauses the decoders
//! are written from — GIF89a §18 and §23, RFC 9649 §2.7.1.1 — and by none of
//! their code. A page's own samples are read out of the document, so that a
//! colour under a translucent pixel is compared and not only what it looks like
//! on paper; and the page is rendered, so that it is the page that has them.

#![cfg(feature = "comics")]

mod cbz_support;
mod written_support;

use std::path::Path;

use cbz_support::{zip, Damage, ZipFile};
use tinker_pdf::{ArchiveWarning, Document, PageDefect, RenderOptions};
use tinker_pdf_cos::Object;
use written_support::synthesised;

/// Red, green, blue and alpha.
type Pixel = [u8; 4];

const NOTHING: Pixel = [0; 4];

const fn opaque([r, g, b]: [u8; 3]) -> Pixel {
    [r, g, b, 255]
}

// ---- reading a page back -----------------------------------------------------

#[track_caller]
fn open(bytes: Vec<u8>) -> Document {
    synthesised(
        "an animated picture",
        Document::open(bytes).expect("the picture opens"),
    )
}

/// The pixels of the one image a page has, out of the document: its samples in
/// its own colour space, and its alpha from its `/SMask` or its colour-key
/// `/Mask`. A pixel of no alpha has no colour, since nothing shows it.
fn image_of(document: &Document, page: u32) -> Vec<Pixel> {
    let cos = document.cos();
    let pages = tinker_pdf_cos::pages::collect(cos);
    let resources = pages[page as usize].resources.as_ref();
    let xobjects = cos.resolve_key(resources.expect("/Resources"), cos.intern(b"XObject"));
    let xobjects = xobjects.as_dict().expect("/XObject");
    let (_, Object::Ref(image)) = xobjects.iter().next().expect("one image") else {
        panic!("an indirect image");
    };
    let object = cos.get(*image).expect("the image");
    let dict = &object.as_stream().expect("a stream").dict;
    let samples = cos.stream_decoded(*image).expect("it decodes");
    let space = cos.resolve_key(dict, cos.intern(b"ColorSpace"));
    let (colours, key): (Vec<[u8; 3]>, Vec<bool>) = match space.as_array() {
        Some(indexed) => {
            let Object::String(table) = &*cos.resolve(&indexed[3]) else {
                panic!("a lookup string");
            };
            let mask = cos.resolve_key(dict, cos.intern(b"Mask"));
            let keyed = mask.as_array().map(|mask| mask[0].as_int());
            let entry = |&i: &u8| {
                let at = usize::from(i) * 3;
                [table.bytes[at], table.bytes[at + 1], table.bytes[at + 2]]
            };
            let shown = |&i: &u8| keyed != Some(Some(i64::from(i)));
            (
                samples.iter().map(entry).collect(),
                samples.iter().map(shown).collect(),
            )
        }
        None => {
            let colours: Vec<_> = samples
                .chunks_exact(3)
                .map(|c| [c[0], c[1], c[2]])
                .collect();
            let shown = vec![true; colours.len()];
            (colours, shown)
        }
    };
    let alpha = match dict.get(cos.intern(b"SMask")) {
        Some(Object::Ref(mask)) => cos.stream_decoded(*mask).expect("it decodes"),
        _ => key
            .iter()
            .map(|&shown| if shown { 255 } else { 0 })
            .collect(),
    };
    assert_eq!(colours.len(), alpha.len());
    let pixels = colours.into_iter().zip(alpha);
    pixels
        .map(|([r, g, b], a)| if a == 0 { NOTHING } else { [r, g, b, a] })
        .collect()
}

/// Holds the document of `bytes` to `frames`, a page each: the page as wide and
/// as high as the canvas, its image the frame, and its render the frame on white.
#[track_caller]
fn assert_pages(what: &str, bytes: Vec<u8>, (width, height): (u32, u32), frames: &[Vec<Pixel>]) {
    let document = open(bytes);
    assert_eq!(document.page_count() as usize, frames.len(), "{what}");
    let report = document.archive().expect("a report");
    assert!(
        report.warnings().is_empty(),
        "{what}: {:?}",
        report.warnings()
    );
    for (number, frame) in (0u32..).zip(frames) {
        let page = document.page(number).expect("a page");
        assert_eq!(page.size(), (f64::from(width), f64::from(height)), "{what}");
        assert_eq!(
            &image_of(&document, number),
            frame,
            "{what}: frame {number}"
        );
        let bitmap = page.render(&RenderOptions::default());
        assert_eq!((bitmap.width, bitmap.height), (width, height));
        for (at, pixel) in frame.iter().enumerate() {
            let (x, y) = (at % width as usize, at / width as usize);
            let own = &bitmap.data[y * bitmap.stride + x * bitmap.components()..][..3];
            for (c, &drawn) in own.iter().enumerate() {
                let alpha = f64::from(pixel[3]) / 255.0;
                let expect = f64::from(pixel[c]) * alpha + 255.0 * (1.0 - alpha);
                // To a level where the alpha is between, since the renderer has
                // its own rounding, and exactly where it is not.
                let apart = if matches!(pixel[3], 0 | 255) {
                    0.0
                } else {
                    1.0
                };
                let off = (f64::from(drawn) - expect).abs();
                assert!(off <= apart, "{what}: frame {number} ({x}, {y}): {own:?}");
            }
        }
    }
}

// ---- GIF ---------------------------------------------------------------------

/// An image of a GIF and the graphic control extension before it.
struct Image {
    at: (u32, u32),
    size: (u32, u32),
    local: Option<Vec<[u8; 3]>>,
    transparent: Option<u8>,
    disposal: u8,
    indices: Vec<u8>,
}

struct Gif {
    screen: (u32, u32),
    global: Option<Vec<[u8; 3]>>,
    background: u8,
    images: Vec<Image>,
}

/// A colour table of `2^(n + 1)` entries (§19), and `n`.
fn table(colours: &[[u8; 3]]) -> (Vec<u8>, u8) {
    let n = colours.len().next_power_of_two().max(2).ilog2() as u8 - 1;
    let mut out = colours.concat();
    out.resize((2 << n) * 3, 0);
    (out, n)
}

impl Gif {
    fn write(&self) -> Vec<u8> {
        let mut out = b"GIF89a".to_vec();
        let short = |out: &mut Vec<u8>, v: u32| out.extend_from_slice(&(v as u16).to_le_bytes());
        short(&mut out, self.screen.0);
        short(&mut out, self.screen.1);
        let global = self.global.as_deref().map(table);
        out.push(global.as_ref().map_or(0, |(_, n)| 0x80 | n));
        out.extend_from_slice(&[self.background, 0]);
        out.extend(global.map(|(bytes, _)| bytes).unwrap_or_default());
        // A comment, which is no part of the picture.
        out.extend_from_slice(b"\x21\xFE\x05frame\0");
        for image in &self.images {
            // §23: the disposal in bits 2 to 4, and the transparency flag.
            let packed = image.disposal << 2 | u8::from(image.transparent.is_some());
            let index = image.transparent.unwrap_or(0);
            out.extend_from_slice(&[0x21, 0xF9, 4, packed, 10, 0, index, 0]);
            // §20.
            out.push(0x2C);
            for v in [image.at.0, image.at.1, image.size.0, image.size.1] {
                short(&mut out, v);
            }
            let local = image.local.as_deref().map(table);
            out.push(local.as_ref().map_or(0, |(_, n)| 0x80 | n));
            out.extend(local.map(|(bytes, _)| bytes).unwrap_or_default());
            // Appendix F at a code size of seven: a code is a byte for as long
            // as the table has no more than 256 entries, which a clear code
            // before every hundredth index sees to.
            let mut codes = Vec::new();
            for run in image.indices.chunks(100) {
                codes.push(128);
                codes.extend_from_slice(run);
            }
            codes.push(129);
            out.push(7);
            for block in codes.chunks(255) {
                out.push(block.len() as u8);
                out.extend_from_slice(block);
            }
            out.push(0);
        }
        out.push(0x3B);
        out
    }

    /// The screen with each image, by §18 and §23: an image's pixels over what is
    /// there, none where its index is the transparent one, and before the next
    /// the area of it left, restored to the background colour, or to what was
    /// there. The first is the still picture, which has the background beside its
    /// image and nothing under it.
    fn frames(&self) -> Vec<Vec<Pixel>> {
        let (width, height) = self.screen;
        // An index that is not drawn is no colour, the background's too, and the
        // still picture is what says so.
        let still = &self.images[0];
        let clear = match &self.global {
            _ if still.local.is_none() && still.transparent == Some(self.background) => NOTHING,
            Some(table) => opaque(table[usize::from(self.background)]),
            None => NOTHING,
        };
        let mut screen = vec![clear; (width * height) as usize];
        let mut frames = Vec::new();
        for (number, image) in self.images.iter().enumerate() {
            let before = screen.clone();
            let table = image
                .local
                .as_ref()
                .or(self.global.as_ref())
                .expect("a table");
            let area = (0..image.size.1).flat_map(|y| (0..image.size.0).map(move |x| (x, y)));
            let area: Vec<_> = area
                .map(|(x, y)| (image.at.0 + x, image.at.1 + y))
                .map(|(x, y)| (x < width && y < height).then(|| (y * width + x) as usize))
                .collect();
            if number == 0 {
                area.iter().flatten().for_each(|&at| screen[at] = NOTHING);
            }
            for (at, &index) in area.iter().zip(&image.indices) {
                if let Some(at) = at.filter(|_| image.transparent != Some(index)) {
                    screen[at] = opaque(table[usize::from(index)]);
                }
            }
            frames.push(screen.clone());
            for at in area.into_iter().flatten() {
                screen[at] = match image.disposal {
                    2 => clear,
                    3 => before[at],
                    _ => screen[at],
                };
            }
        }
        frames
    }
}

/// Four colours that no channel confuses.
fn four() -> Vec<[u8; 3]> {
    vec![[250, 240, 10], [20, 30, 200], [190, 10, 30], [0, 160, 90]]
}

/// An image over (`x`, `y`) whose indices count up from `first`, round `table`.
fn counting(at: (u32, u32), size: (u32, u32), first: u8, disposal: u8) -> Image {
    Image {
        at,
        size,
        local: None,
        transparent: None,
        disposal,
        indices: (0..size.0 * size.1)
            .map(|n| ((n + u32::from(first)) % 4) as u8)
            .collect(),
    }
}

/// **Each page of an animated GIF is the screen with that image on it**: over
/// what the images before it left, by each disposal there is and by one that is
/// "to be defined"; through a transparent index; with tables of their own; off
/// the edge of the screen; and on a screen with a background colour, with none,
/// and with one that is the index that is not drawn.
#[test]
fn each_page_of_a_gif_is_the_screen_with_that_image() {
    let through = |index: u8, image: Image| Image {
        transparent: Some(index),
        ..image
    };
    let own = |image: Image| Image {
        local: Some(vec![[1, 2, 3], [200, 201, 202], [90, 0, 90], [7, 77, 177]]),
        ..image
    };
    let images = |t: u8| {
        vec![
            // Smaller than the screen, so that the background shows beside it,
            // and with pixels that are not drawn.
            through(t, counting((1, 0), (4, 3), 0, 1)),
            through(t, counting((0, 1), (3, 3), 1, 2)),
            counting((2, 1), (3, 2), 2, 3),
            through(t, own(counting((0, 0), (5, 4), 3, 3))),
            own(counting((3, 2), (4, 4), 0, 2)),
            through(t, counting((0, 0), (5, 4), 1, 0)),
            counting((4, 3), (1, 1), 2, 5),
            through(t, counting((0, 0), (2, 2), 0, 2)),
            counting((1, 1), (1, 1), 3, 0),
        ]
    };
    for (what, global, background, transparent) in [
        ("a background colour", Some(four()), 2, 1),
        ("a background that is not drawn", Some(four()), 1, 1),
    ] {
        let gif = Gif {
            screen: (5, 4),
            global,
            background,
            images: images(transparent),
        };
        let frames = gif.frames();
        assert_eq!(frames.len(), 9);
        // Every frame is unlike the one before it, or the file proves nothing.
        assert!(frames.windows(2).all(|pair| pair[0] != pair[1]), "{what}");
        assert_pages(what, gif.write(), (5, 4), &frames);
    }
    // Without a global table every image has one, and the screen has no colour.
    let gif = Gif {
        screen: (5, 4),
        global: None,
        background: 3,
        images: images(1).into_iter().map(own).collect(),
    };
    assert!(gif.frames()[0].contains(&NOTHING));
    assert_pages("no global table", gif.write(), (5, 4), &gif.frames());
}

// ---- WebP --------------------------------------------------------------------

/// Bits least significant first, as RFC 9649 §3.3 packs them.
#[derive(Default)]
struct Bits {
    out: Vec<u8>,
    count: usize,
}

impl Bits {
    fn put(&mut self, value: u32, bits: u32) {
        for bit in 0..bits {
            if self.count % 8 == 0 {
                self.out.push(0);
            }
            let last = self.out.len() - 1;
            self.out[last] |= ((value >> bit & 1) as u8) << (self.count % 8);
            self.count += 1;
        }
    }
}

/// A lossless bitstream (§3) of any pixels: no transform, no cache, and the four
/// channels in codes of eight bits each, every one of a channel's 256 values the
/// same length, so that a value's code is the value.
fn lossless((width, height): (u32, u32), pixels: &[Pixel]) -> Vec<u8> {
    let mut bits = Bits::default();
    bits.put(0x2F, 8);
    bits.put(width - 1, 14);
    bits.put(height - 1, 14);
    bits.put(1, 1); // alpha is used
    bits.put(0, 3); // version
    bits.put(0, 3); // no transform, no colour cache, no meta prefix codes
    for alphabet in [256 + 24, 256, 256, 256] {
        // §3.7.2.1.2: the lengths of a code, themselves in a code of two
        // symbols: 0 for a length of nought, 1 for a length of eight.
        bits.put(0, 1);
        bits.put(12 - 4, 4);
        for symbol in [17, 18, 0, 1, 2, 3, 4, 5, 16, 6, 7, 8] {
            bits.put(u32::from(symbol == 0 || symbol == 8), 3);
        }
        bits.put(0, 1); // every symbol of the alphabet has a length
        for symbol in 0..alphabet {
            bits.put(u32::from(symbol < 256), 1);
        }
    }
    // The distances: a code of one symbol, which no pixel here uses.
    bits.put(0b0001, 4);
    for &[r, g, b, a] in pixels {
        for value in [g, r, b, a] {
            bits.put(u32::from(value.reverse_bits()), 8);
        }
    }
    bits.out
}

fn chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = [&kind[..], &(data.len() as u32).to_le_bytes(), data].concat();
    out.resize(out.len().next_multiple_of(2), 0);
    out
}

/// A frame of an animation (§2.7.1.1), at even coordinates.
struct Frame {
    at: (u32, u32),
    size: (u32, u32),
    /// Whether it overwrites its rectangle, or is blended over it.
    overwrites: bool,
    /// Whether its rectangle is cleared before the next.
    clears: bool,
    pixels: Vec<Pixel>,
}

fn webp(canvas: (u32, u32), frames: &[Frame]) -> Vec<u8> {
    let three = |v: u32| v.to_le_bytes()[..3].to_vec();
    let mut header = vec![0x12, 0, 0, 0];
    header.extend(three(canvas.0 - 1));
    header.extend(three(canvas.1 - 1));
    // A background of an opaque colour, which is a hint, and any number of loops.
    let mut chunks = vec![
        chunk(b"VP8X", &header),
        chunk(b"ANIM", &[9, 99, 199, 255, 0, 0]),
    ];
    for frame in frames {
        let mut data = Vec::new();
        for field in [
            frame.at.0 / 2,
            frame.at.1 / 2,
            frame.size.0 - 1,
            frame.size.1 - 1,
            100,
        ] {
            data.extend(three(field));
        }
        data.push(u8::from(frame.overwrites) << 1 | u8::from(frame.clears));
        data.extend(chunk(b"VP8L", &lossless(frame.size, &frame.pixels)));
        chunks.push(chunk(b"ANMF", &data));
    }
    let body = [b"WEBP".to_vec(), chunks.concat()].concat();
    [
        b"RIFF".to_vec(),
        (body.len() as u32).to_le_bytes().to_vec(),
        body,
    ]
    .concat()
}

/// IEC 61966-2-1, which §2.7.1.1 has a blend undo first.
fn light(byte: u8) -> f64 {
    let value = f64::from(byte) / 255.0;
    match value <= 0.040_45 {
        true => value / 12.92,
        false => ((value + 0.055) / 1.055).powf(2.4),
    }
}

fn encoded(light: f64) -> u8 {
    let value = match light <= 0.003_130_8 {
        true => light * 12.92,
        false => 1.055 * light.powf(1.0 / 2.4) - 0.055,
    };
    (value * 255.0).round() as u8
}

/// §2.7.1.1's formula, as it is printed, with the colours in light.
fn blended(src: Pixel, dst: Pixel) -> Pixel {
    let (src_a, dst_a) = (f64::from(src[3]), f64::from(dst[3]));
    let blend_a = src_a + dst_a * (1.0 - src_a / 255.0);
    if blend_a == 0.0 {
        return NOTHING;
    }
    let rgb = |c: usize| {
        let sum = light(src[c]) * src_a + light(dst[c]) * dst_a * (1.0 - src_a / 255.0);
        encoded(sum / blend_a)
    };
    [rgb(0), rgb(1), rgb(2), blend_a.round() as u8]
}

/// The canvas with each frame, by §2.7.2's assembly.
fn assembled((width, height): (u32, u32), frames: &[Frame]) -> Vec<Vec<Pixel>> {
    let mut canvas = vec![NOTHING; (width * height) as usize];
    let mut out = Vec::new();
    for frame in frames {
        let area = (0..frame.size.1).flat_map(|y| (0..frame.size.0).map(move |x| (x, y)));
        let area: Vec<_> = area
            .map(|(x, y)| ((frame.at.1 + y) * width + frame.at.0 + x) as usize)
            .collect();
        for (&at, &pixel) in area.iter().zip(&frame.pixels) {
            canvas[at] = match frame.overwrites {
                true => pixel,
                false => blended(pixel, canvas[at]),
            };
        }
        let shown = canvas.iter().map(|p| if p[3] == 0 { NOTHING } else { *p });
        out.push(shown.collect());
        if frame.clears {
            for at in area {
                canvas[at] = NOTHING;
            }
        }
    }
    out
}

/// Pixels of every alpha there is a rule for, in colours a mix can be told by.
fn mixed(size: (u32, u32), seed: u32) -> Vec<Pixel> {
    (0..size.0 * size.1)
        .map(|n| {
            let n = n * 7 + seed;
            let alpha = [255, 0, 128, 64, 255, 200, 1][(n % 7) as usize];
            [
                (n * 37) as u8,
                (n * 91 + 40) as u8,
                (n * 13 + 200) as u8,
                alpha,
            ]
        })
        .collect()
}

/// **Each page of an animated WebP is the canvas with that frame on it**: blended
/// over what is there or in its place, and its rectangle cleared before the next
/// or left.
#[test]
fn each_page_of_a_webp_is_the_canvas_with_that_frame() {
    let canvas = (8, 6);
    let frame = |at, size, seed, overwrites, clears| Frame {
        at,
        size,
        overwrites,
        clears,
        pixels: mixed(size, seed),
    };
    let frames = [
        frame((2, 0), (6, 5), 1, false, false),
        frame((0, 2), (5, 4), 2, false, true),
        frame((2, 2), (4, 3), 3, true, false),
        frame((0, 0), (8, 6), 4, false, false),
        frame((4, 0), (3, 6), 5, true, true),
        frame((0, 0), (8, 6), 6, false, true),
        frame((6, 4), (2, 2), 7, false, false),
    ];
    let expect = assembled(canvas, &frames);
    assert!(expect.windows(2).all(|pair| pair[0] != pair[1]));
    // The second frame has pixels that are translucent over translucent ones.
    let translucent = |frame: &[Pixel]| frame.iter().filter(|p| !matches!(p[3], 0 | 255)).count();
    assert!(translucent(&expect[1]) > 4);
    assert_pages("an animated WebP", webp(canvas, &frames), canvas, &expect);
}

// ---- files other encoders wrote ----------------------------------------------

fn fixture(path: &str) -> Vec<u8> {
    let full = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../tinker-pdf-filters/tests/images")
        .join(path);
    std::fs::read(&full).unwrap_or_else(|e| panic!("{}: {e}", full.display()))
}

/// **There are as many pages as the container has frames**, and the first is the
/// page that the file is in a comic, where it is one entry and so one page.
#[test]
fn a_page_a_frame_by_itself_and_one_page_in_a_comic() {
    for (path, frames, size) in [
        ("gif/pillow-animated-13x7.gif", 2, (13.0, 7.0)),
        ("webp/pillow-animated-lossless-13x7.webp", 2, (13.0, 7.0)),
        ("webp/pillow-animated-lossy-61x45.webp", 2, (61.0, 45.0)),
    ] {
        let bytes = fixture(path);
        let comic = zip(&[ZipFile::stored("page", &bytes)], Damage::None);
        // `ANMF` chunks, or the images of the GIF.
        let counted = match path.starts_with("gif") {
            true => tinker_pdf_filters::gif_frame_count(&bytes),
            false => bytes.windows(4).filter(|w| w == b"ANMF").count(),
        };
        assert_eq!(counted, frames, "{path}");
        let (alone, comic) = (open(bytes), open(comic));
        assert_eq!(alone.page_count() as usize, frames, "{path}");
        assert_eq!(comic.page_count(), 1, "{path}");
        for page in 0..alone.page_count() {
            assert_eq!(alone.page(page).expect("a page").size(), size, "{path}");
        }
        assert_eq!(image_of(&alone, 0), image_of(&comic, 0), "{path}");
        assert_ne!(image_of(&alone, 0), image_of(&alone, 1), "{path}");
        let report = alone.archive().expect("a report");
        assert_eq!(report.pages().len(), frames, "{path}");
        assert!(report.warnings().is_empty(), "{path}");
    }
}

// ---- what is wrong with a file -----------------------------------------------

/// A frame that cannot be decoded keeps its page, as a placeholder that says so,
/// and the frames after it are drawn without it, each saying that it is not whole
/// for as long as some of it is missing.
#[test]
fn a_frame_that_cannot_be_decoded_keeps_its_page() {
    let gif = Gif {
        screen: (3, 2),
        global: Some(four()),
        background: 0,
        images: vec![
            counting((0, 0), (3, 2), 0, 1),
            counting((0, 0), (3, 2), 1, 1),
            counting((1, 0), (1, 1), 1, 1),
            counting((0, 0), (3, 2), 2, 1),
        ],
    };
    let mut bytes = gif.write();
    // The code size of the second image: the byte before its one block of
    // indices.
    let block = [8, 128, 1, 2, 3, 0, 1, 2, 129];
    let at = bytes
        .windows(9)
        .position(|w| w == block)
        .expect("its block");
    assert_eq!(bytes[at - 1], 7);
    bytes[at - 1] = 12;

    let document = open(bytes);
    let report = document.archive().expect("a report");
    let defects: Vec<_> = report.pages().iter().map(|page| page.defect).collect();
    assert_eq!(defects, [None, Some(PageDefect::Undecodable), None, None]);
    let expect = [
        ArchiveWarning::PlaceholderPage {
            page: 1,
            defect: PageDefect::Undecodable,
        },
        ArchiveWarning::DegradedImage { page: 2 },
    ];
    assert_eq!(report.warnings(), expect);
    for page in 0..4 {
        assert_eq!(document.page(page).expect("a page").size(), (3.0, 2.0));
    }
    // The third is over the first, as if the second were not there.
    let without = Gif {
        images: vec![
            counting((0, 0), (3, 2), 0, 1),
            counting((1, 0), (1, 1), 1, 1),
        ],
        ..gif
    };
    let whole = counting((0, 0), (3, 2), 2, 1);
    let last: Vec<Pixel> = whole
        .indices
        .iter()
        .map(|&i| opaque(four()[usize::from(i)]))
        .collect();
    let without = without.frames();
    assert_eq!(image_of(&document, 0), without[0]);
    assert_eq!(image_of(&document, 2), without[1]);
    assert_eq!(image_of(&document, 3), last);
}

/// A document has [`tinker_pdf::cbz::MAX_CBZ_PAGES`] pages at most, and says how
/// many frames are on none of them.
#[test]
fn the_frames_past_a_bound_are_counted_and_not_drawn() {
    let most = tinker_pdf::cbz::MAX_CBZ_PAGES;
    let gif = Gif {
        screen: (1, 1),
        global: Some(four()),
        background: 0,
        images: (0..most + 3)
            .map(|n| counting((0, 0), (1, 1), (n % 4) as u8, 1))
            .collect(),
    };
    let document = Document::open(gif.write()).expect("it opens");
    assert_eq!(document.page_count() as usize, most);
    let report = document.archive().expect("a report");
    assert_eq!(
        report.warnings(),
        [ArchiveWarning::FramesLeftOut { frames: 3 }]
    );
}
