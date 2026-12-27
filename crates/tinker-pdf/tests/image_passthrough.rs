//! **Picture files taken into a document** (`PictureFile`,
//! `docs/features/creation.md`): what of a file a document holds, and that what
//! it draws of it is what the file has.
//!
//! Most of the pictures here are coded from samples this file wrote, so a
//! document's stream is compared with the file's own coded bytes, and what it
//! decodes to with those samples (ruling 13).

mod cbz_support;
mod pdfa_support;
mod written_support;

use cbz_support::{distinct_pixels, rgb_png};
use tinker_pdf::{
    ArchivalLevel, ArchivalPart, ArchivalProfile, ArchivalRefusal, DeviceSpace, Document,
    DocumentBuilder, ImageData, ImagePages, ImagePagesError, ImagePagesProblem, ImageSamples,
    ObjRef, Page, PictureError, PictureFile, PictureFormat, RenderOptions, SampleCodec, Tag,
    WriteOptions,
};
use tinker_pdf_filters::{
    ccitt_g4_encode, crc32, jbig2_file, jbig2_page, jpeg_decode, jpeg_encode, jpx_encode,
    png_encode_samples, zlib_compress, CcittSource, Jbig2PageCoding, Jbig2Raster, JpegOptions,
    JpegProcess, JpegSource, JpegSourceColour, JpxColour, JpxContainer, JpxOptions, JpxSource,
    PngFormat, PngTransparency,
};
use written_support::{authored, rewritten};

// ---- files ---------------------------------------------------------------------

/// The fields of a TIFF directory, each its tag and its numbers.
type Fields<'a> = [(u16, &'a [u32])];

/// A little-endian TIFF of the directories given, each its fields, but for where
/// its strips are and how long, and its strips.
fn tiff(directories: &[(&Fields<'_>, &[Vec<u8>])]) -> Vec<u8> {
    let mut out = b"II\x2A\0".to_vec();
    let mut next = out.len();
    out.extend_from_slice(&[0; 4]);
    for (fields, strips) in directories {
        let mut offsets = Vec::new();
        for strip in *strips {
            offsets.push(out.len() as u32);
            out.extend_from_slice(strip);
            out.resize(out.len().next_multiple_of(2), 0);
        }
        let lengths: Vec<u32> = strips.iter().map(|strip| strip.len() as u32).collect();
        let mut fields = fields.to_vec();
        fields.extend([(273, &offsets[..]), (279, &lengths[..])]);
        fields.sort_by_key(|(tag, _)| *tag);
        let mut entries = Vec::new();
        for (tag, numbers) in &fields {
            // TIFF 6.0 p.15: 4 is a LONG, 5 a RATIONAL of two of them, 3 a SHORT.
            let (kind, size) = match tag {
                254 | 256 | 257 | 273 | 278 | 279 => (4u16, 4),
                282 | 283 => (5, 4),
                _ => (3, 2),
            };
            let of = numbers
                .iter()
                .flat_map(|number| number.to_le_bytes().into_iter().take(size));
            let mut value: Vec<u8> = of.collect();
            let count = numbers.len() / if kind == 5 { 2 } else { 1 };
            if value.len() > 4 {
                let at = out.len() as u32;
                out.extend_from_slice(&value);
                out.resize(out.len().next_multiple_of(2), 0);
                value = at.to_le_bytes().to_vec();
            }
            value.resize(4, 0);
            entries.extend_from_slice(&tag.to_le_bytes());
            entries.extend_from_slice(&kind.to_le_bytes());
            entries.extend_from_slice(&(count as u32).to_le_bytes());
            entries.extend_from_slice(&value);
        }
        let directory = out.len() as u32;
        out[next..next + 4].copy_from_slice(&directory.to_le_bytes());
        out.extend_from_slice(&(fields.len() as u16).to_le_bytes());
        out.extend_from_slice(&entries);
        next = out.len();
        out.extend_from_slice(&[0; 4]);
    }
    out
}

/// The data of a PNG's `IDAT` chunks, end to end (ISO/IEC 15948 11.2.4).
fn idat(png: &[u8]) -> Vec<u8> {
    let mut data = Vec::new();
    let mut at = 8;
    while let Some(head) = png.get(at..at + 8) {
        let length = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
        if &head[4..] == b"IDAT" {
            data.extend_from_slice(&png[at + 8..at + 8 + length]);
        }
        at += length + 12;
    }
    data
}

fn jpeg(width: u32, height: u32, pixels: &[u8], process: JpegProcess) -> Vec<u8> {
    let source = JpegSource {
        width,
        height,
        colour: JpegSourceColour::Rgb,
        stride: width as usize * 3,
        data: pixels,
    };
    let options = JpegOptions {
        process,
        ..JpegOptions::default()
    };
    jpeg_encode(&source, &options).expect("it encodes")
}

/// Without loss, in the container asked for.
fn jpeg_2000(width: u32, height: u32, pixels: &[u8], container: JpxContainer) -> Vec<u8> {
    let source = JpxSource {
        width,
        height,
        components: 3,
        precision: 8,
        signed: false,
        colour: JpxColour::Srgb,
        stride: width as usize * 3,
        data: pixels,
    };
    let options = JpxOptions {
        container,
        ..JpxOptions::default()
    };
    jpx_encode(&source, &options).expect("it encodes")
}

// ---- documents -----------------------------------------------------------------

/// A document of the first picture of `file` on a page of its size, and the
/// image it holds.
fn built(label: &str, file: &[u8]) -> (Document, ObjRef) {
    let picture = PictureFile::read(file).and_then(|file| file.picture(0));
    let picture = picture.unwrap_or_else(|error| panic!("{label}: {error}"));
    let (width, height) = picture.size();
    let (width, height) = (f64::from(width), f64::from(height));
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_image(b"Im0", &picture.image()), "{label}");
    builder.add_page(width, height, |page| {
        page.image(b"Im0", 0.0, 0.0, width, height);
    });
    let document = authored(label, builder.finish());
    let images = document.page(0).expect("a page").images();
    assert_eq!(images.len(), 1, "{label}");
    let image = images[0].reference.expect("an XObject");
    (document, image)
}

/// The image an editor holds of the same picture, put into a document that is
/// there already.
fn added(label: &str, file: &[u8]) -> (Document, ObjRef) {
    let mut builder = DocumentBuilder::new();
    builder.add_page(10.0, 10.0, |_| {});
    let input = builder.finish();
    let picture = PictureFile::read(file).and_then(|file| file.picture(0));
    let picture = picture.unwrap_or_else(|error| panic!("{label}: {error}"));
    let document = Document::open(input.clone()).expect("it opens");
    let mut editor = document.editor();
    let image = editor.add_image(&picture.image()).expect("an image");
    let saved = editor.save(&WriteOptions::default());
    rewritten(label, &input, &saved);
    (Document::open(saved).expect("it opens"), image)
}

/// The rows of a bilevel picture 24 across and 7 down, a black sample 1.
const ROWS: [[u8; 3]; 7] = [
    [0x00, 0x00, 0x00],
    [0x3F, 0xFF, 0xFC],
    [0x20, 0x81, 0x04],
    [0x2E, 0xDB, 0x74],
    [0x20, 0x18, 0x04],
    [0x3F, 0xFF, 0xFC],
    [0xFF, 0x00, 0x01],
];

/// The rows of a picture with a black run and a white one in each and no more,
/// coded by themselves (T.4 Tables 2 and 3a), each on a byte boundary: how many
/// of eight are white, and the bits of it.
const MODIFIED_HUFFMAN: [(u8, u32); 5] = [
    // 2 white `0111`, 6 black `0010`.
    (2, 0b0111_0010_0000_0000),
    // 4 white `1011`, 4 black `011`.
    (4, 0b1011_0110_0000_0000),
    // 5 white `1100`, 3 black `10`.
    (5, 0b1100_1000_0000_0000),
    // None white `00110101`, 8 black `000101`.
    (0, 0b0011_0101_0001_0100),
    // 7 white `1111`, 1 black `010`.
    (7, 0b1111_0100_0000_0000),
];

/// **An image stream is the file's own coded bytes, and decodes to its
/// samples**: a JPEG, a PNG's `IDAT` data, a JPEG 2000 file, and a codestream in
/// the file it needs; a TIFF's fax, in one strip and in strips that follow each
/// other; and a page of a JBIG2 file, its shared segments beside it.
#[test]
fn coded_bytes_pass_through() {
    let (width, height) = (29, 17);
    let pixels = distinct_pixels(width, height);
    let packed: Vec<u8> = ROWS.concat();
    let white = |rows: &[u8]| rows.iter().map(|row| !row).collect::<Vec<u8>>();

    let photograph = include_bytes!("cbz/source/page3.jpg").to_vec();
    let progressive = jpeg(width, height, &pixels, JpegProcess::Progressive);
    let png = rgb_png(width, height, &pixels);
    let file = jpeg_2000(width, height, &pixels, JpxContainer::Jp2);
    let codestream = jpeg_2000(width, height, &pixels, JpxContainer::Codestream);

    let source = CcittSource {
        columns: 24,
        rows: 7,
        black_is_1: true,
        stride: 3,
        end_of_block: false,
        data: &packed,
    };
    let strip = ccitt_g4_encode(&source).expect("it encodes");
    // `Compression` 4, and a sample of 0 is white.
    let fax = tiff(&[(
        &[
            (256, &[24]),
            (257, &[7]),
            (258, &[1]),
            (259, &[4]),
            (262, &[0]),
            (277, &[1]),
            (278, &[7]),
        ],
        std::slice::from_ref(&strip),
    )]);
    let strips: Vec<Vec<u8>> = MODIFIED_HUFFMAN
        .chunks(2)
        .map(|rows| {
            let row = |&(white, bits): &(u8, u32)| {
                let bytes = (bits as u16).to_be_bytes();
                // The row of none is the only one of more than eight bits.
                bytes[..if white == 0 { 2 } else { 1 }].to_vec()
            };
            rows.iter().flat_map(row).collect()
        })
        .collect();
    let modified = tiff(&[(
        &[
            (256, &[8]),
            (257, &[5]),
            (258, &[1]),
            (259, &[2]),
            (262, &[0]),
            (277, &[1]),
            (278, &[2]),
        ],
        &strips,
    )]);
    let runs: Vec<u8> = MODIFIED_HUFFMAN
        .iter()
        .map(|&(white, _)| !(0xFFu32 >> white) as u8)
        .collect();

    let raster = Jbig2Raster {
        width: 24,
        height: 7,
        stride: 3,
        data: &packed,
    };
    let page = jbig2_page(&raster, Jbig2PageCoding::Generic).expect("it encodes");
    let jbig2 = jbig2_file(&page.stream, &page.globals).expect("it frames");

    let decoded = |file: &[u8]| jpeg_decode(file, 1 << 20).expect("it decodes").data;
    type Coded<'a> = (
        &'a str,
        PictureFormat,
        &'a [u8],
        SampleCodec,
        Vec<u8>,
        Vec<u8>,
    );
    let cases: [Coded<'_>; 8] = [
        (
            "a JPEG",
            PictureFormat::Jpeg,
            &photograph,
            SampleCodec::Dct,
            photograph.clone(),
            decoded(&photograph),
        ),
        (
            "a progressive JPEG",
            PictureFormat::Jpeg,
            &progressive,
            SampleCodec::Dct,
            progressive.clone(),
            decoded(&progressive),
        ),
        (
            "a PNG",
            PictureFormat::Png,
            &png,
            SampleCodec::Stream,
            idat(&png),
            pixels.clone(),
        ),
        (
            "a JPEG 2000 file",
            PictureFormat::Jpeg2000,
            &file,
            SampleCodec::Jpx,
            file.clone(),
            pixels.clone(),
        ),
        (
            "a JPEG 2000 codestream",
            PictureFormat::Jpeg2000,
            &codestream,
            SampleCodec::Jpx,
            codestream.clone(),
            pixels.clone(),
        ),
        (
            "a fax of one strip",
            PictureFormat::Tiff,
            &fax,
            SampleCodec::CcittFax,
            strip.clone(),
            white(&packed),
        ),
        (
            "a fax of three strips",
            PictureFormat::Tiff,
            &modified,
            SampleCodec::CcittFax,
            strips.concat(),
            runs,
        ),
        (
            "a page of a JBIG2 file",
            PictureFormat::Jbig2,
            &jbig2,
            SampleCodec::Jbig2,
            page.stream.clone(),
            white(&packed),
        ),
    ];
    for (label, format, file, codec, coded, samples) in cases {
        let opened = PictureFile::read(file).expect("it opens");
        assert_eq!((opened.format(), opened.pictures()), (format, 1), "{label}");
        assert!(opened.picture(0).expect("it reads").passed_through());
        for (document, image) in [built(label, file), added(label, file)] {
            let mut held = document.cos().stream_raw(image).expect("its data");
            if label == "a JPEG 2000 codestream" {
                // 7.4.9 has the filter read a whole file: the smallest there is, of
                // the signature, the file type, the header and the codestream.
                assert!(held.starts_with(b"\0\0\0\x0CjP  \r\n\x87\n"), "{label}");
                held = held.split_off(held.len() - coded.len());
            }
            assert_eq!(held, coded, "{label}");
            let read = document.image_samples(image).expect("its samples");
            assert_eq!(read.codec, codec, "{label}");
            assert_eq!(read.samples, samples, "{label}");
            assert!(read.warnings.is_empty(), "{label}: {:?}", read.warnings);
        }
    }
}

/// **What a page of a JBIG2 file shares with others stands beside it** (7.4.7):
/// the symbols of a page coded by the shapes it repeats are the stream that
/// `/JBIG2Globals` names, and two images of the page name one.
#[test]
fn a_jbig2_page_names_the_segments_it_shares() {
    // Sixteen letters in no order, each a stem with a stroke of its own length beside
    // every row, so that which letter it is costs less to say than what it looks like.
    let mut state = 0x2545_F491u32;
    let mut next = |bound: u32| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        (state >> 8) % bound
    };
    let letters: Vec<Vec<u8>> = (0..16)
        .map(|_| (0..10).map(|_| 0xFF << next(8)).collect())
        .collect();
    let (across, down) = (320u32, 172u32);
    let stride = across as usize / 8;
    let mut rows = vec![0u8; stride * down as usize];
    for top in (3..down as usize - 10).step_by(14) {
        for column in (1..stride).step_by(2) {
            let letter = &letters[next(16) as usize];
            for (row, bits) in letter.iter().enumerate() {
                rows[(top + row) * stride + column] = *bits;
            }
        }
    }
    let raster = Jbig2Raster {
        width: across,
        height: down,
        stride,
        data: &rows,
    };
    let coding = Jbig2PageCoding::Symbols { overhead: 0 };
    let page = jbig2_page(&raster, coding).expect("it encodes");
    assert!(!page.globals.is_empty(), "a page of its symbols");
    let file = jbig2_file(&page.stream, &page.globals).expect("it frames");

    let picture = PictureFile::read(&file).and_then(|file| file.picture(0));
    let picture = picture.expect("it reads");
    let ImageData::Jbig2(held) = picture.image() else {
        panic!("another coding");
    };
    assert_eq!(
        (held.data, held.globals),
        (&page.stream[..], &page.globals[..])
    );

    let mut builder = DocumentBuilder::new();
    for name in [&b"Im0"[..], b"Im1"] {
        assert!(builder.add_image(name, &picture.image()));
    }
    let (width, height) = (f64::from(across), f64::from(down));
    builder.add_page(width, height * 2.0, |page| {
        page.image(b"Im0", 0.0, 0.0, width, height);
        page.image(b"Im1", 0.0, height, width, height);
    });
    let document = authored("two images of one JBIG2 page", builder.finish());
    let images = document.page(0).expect("a page").images();
    let shared: Vec<ObjRef> = images
        .iter()
        .map(|image| {
            let cos = document.cos();
            let object = cos
                .get(image.reference.expect("an XObject"))
                .expect("it reads");
            let dict = &object.as_stream().expect("a stream").dict;
            let parms = dict.get_dict(cos.intern(b"DecodeParms")).expect("its own");
            parms
                .get_ref(cos.intern(b"JBIG2Globals"))
                .expect("a stream")
        })
        .collect();
    assert_eq!(shared.len(), 2);
    assert_eq!(shared[0], shared[1]);
    let globals = document.cos().stream_raw(shared[0]).expect("its data");
    assert_eq!(globals, page.globals);
    let black: Vec<u8> = rows.iter().map(|row| !row).collect();
    for image in images {
        let read = document.image_samples(image.reference.expect("an XObject"));
        assert_eq!(read.expect("its samples").samples, black);
    }
}

/// **What a filter would read otherwise is coded again and says so**: a fax whose
/// strips are each coded from a white row of their own, which one stream of them
/// is not, is a fax still, and its samples are the file's.
#[test]
fn a_fax_no_one_stream_is_goes_in_coded_again() {
    let strips: Vec<Vec<u8>> = ROWS
        .chunks(3)
        .map(|rows| {
            let source = CcittSource {
                columns: 24,
                rows: rows.len() as u32,
                black_is_1: true,
                stride: 3,
                end_of_block: false,
                data: rows.as_flattened(),
            };
            ccitt_g4_encode(&source).expect("it encodes")
        })
        .collect();
    let file = tiff(&[(
        &[
            (256, &[24]),
            (257, &[7]),
            (258, &[1]),
            (259, &[4]),
            (262, &[0]),
            (277, &[1]),
            (278, &[3]),
        ],
        &strips,
    )]);
    let picture = PictureFile::read(&file).and_then(|file| file.picture(0));
    assert!(!picture.expect("it reads").passed_through());
    let (document, image) = built("a fax of three strips", &file);
    let held = document.cos().stream_raw(image).expect("its data");
    assert_ne!(held, strips.concat());
    let read = document.image_samples(image).expect("its samples");
    assert_eq!(read.codec, SampleCodec::CcittFax);
    let white: Vec<u8> = ROWS.concat().iter().map(|row| !row).collect();
    assert_eq!(read.samples, white);
}

// ---- the variants of a PNG -----------------------------------------------------

/// A PNG's samples: `across` by `down` pixels, `channels` numbers to each, a
/// number of `depth` bits.
struct Samples {
    across: usize,
    down: usize,
    channels: usize,
    depth: u8,
    numbers: Vec<u32>,
}

impl Samples {
    /// Numbers that take in the least a depth holds, the most and some between,
    /// no row like the one above it.
    fn of(colour: u8, depth: u8) -> Samples {
        let (across, down) = (13, 11);
        let channels = [1, 0, 3, 1, 2, 0, 4][usize::from(colour)];
        let top = (1u32 << depth) - 1;
        let numbers = (0..(across * down * channels) as u32).map(|at| match at % 7 {
            0 => top,
            1 => 0,
            _ => ((at * 40_503) >> 3) & top,
        });
        let mut numbers: Vec<u32> = numbers.collect();
        if colour == 2 {
            // A pixel of the colour that `png_variants_embed` has transparent.
            numbers[60..63].copy_from_slice(&[1, 2, 3]);
        }
        Samples {
            across,
            down,
            channels,
            depth,
            numbers,
        }
    }

    /// Channels `which` of every pixel, by themselves.
    fn only(&self, which: std::ops::Range<usize>) -> Samples {
        let pixels = self.numbers.chunks(self.channels);
        let numbers = pixels.flat_map(|pixel| pixel[which.clone()].to_vec());
        Samples {
            channels: which.len(),
            numbers: numbers.collect(),
            ..*self
        }
    }

    /// Each number as `to` has it, `channels` to a pixel and of `depth` bits.
    fn through(&self, channels: usize, depth: u8, to: impl Fn(u32) -> Vec<u32>) -> Samples {
        Samples {
            channels,
            depth,
            numbers: self.numbers.iter().flat_map(|number| to(*number)).collect(),
            ..*self
        }
    }

    /// The rows as a PNG and a PDF have them, a row from a byte (7.2, 8.9.3), of
    /// the pixels of every `step`th column and row from `from`.
    fn rows(&self, from: (usize, usize), step: (usize, usize)) -> Vec<Vec<u8>> {
        let rows = (from.1..self.down).step_by(step.1).map(|row| {
            let mut bits = Vec::new();
            for column in (from.0..self.across).step_by(step.0) {
                let pixel = (row * self.across + column) * self.channels;
                for number in &self.numbers[pixel..pixel + self.channels] {
                    bits.extend((0..self.depth).rev().map(|bit| ((number >> bit) & 1) as u8));
                }
            }
            let byte = |byte: &[u8]| {
                let held = byte.iter().fold(0, |held, bit| (held << 1) | bit);
                held << (8 - byte.len())
            };
            bits.chunks(8).map(byte).collect::<Vec<u8>>()
        });
        rows.filter(|row| !row.is_empty()).collect()
    }

    fn whole(&self) -> Vec<u8> {
        self.rows((0, 0), (1, 1)).concat()
    }

    /// A PNG of them, in Adam7's seven images (8.2) where it is `interlaced`,
    /// with no row filtered there.
    fn png(
        &self,
        colour: u8,
        palette: &[u8],
        transparency: Option<&PngTransparency>,
        interlaced: bool,
    ) -> Vec<u8> {
        let format = PngFormat {
            width: self.across as u32,
            height: self.down as u32,
            colour_type: colour,
            bit_depth: self.depth,
            palette,
            transparency,
            profile: None,
        };
        let whole = self.whole();
        let plain = png_encode_samples(&format, whole.len() / self.down, &whole);
        let plain = plain.expect("it encodes");
        if !interlaced {
            return plain;
        }
        // Each image's first column and row, and how far apart they are.
        let passes = [
            ((0, 0), (8, 8)),
            ((4, 0), (8, 8)),
            ((0, 4), (4, 8)),
            ((2, 0), (4, 4)),
            ((0, 2), (2, 4)),
            ((1, 0), (2, 2)),
            ((0, 1), (1, 2)),
        ];
        let rows = passes
            .iter()
            .flat_map(|&(from, step)| self.rows(from, step));
        let raw: Vec<u8> = rows.flat_map(|row| [vec![0], row].concat()).collect();
        // The chunks of the plain file, but for the interlace method that its
        // header states and for its image data.
        let mut out = plain[..8].to_vec();
        let mut at = 8;
        while let Some(head) = plain.get(at..at + 8) {
            let length = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
            let mut data = plain[at + 8..at + 8 + length].to_vec();
            match &head[4..] {
                b"IHDR" => data[12] = 1,
                b"IDAT" => data = zlib_compress(&raw),
                _ => {}
            }
            out.extend_from_slice(&(data.len() as u32).to_be_bytes());
            let typed = [&head[4..], &data[..]].concat();
            out.extend_from_slice(&typed);
            out.extend_from_slice(&crc32(&typed).to_be_bytes());
            at += length + 12;
        }
        out
    }
}

/// The object `key` of an image's dictionary refers to.
fn beside(document: &Document, image: ObjRef, key: &[u8]) -> Option<ObjRef> {
    let cos = document.cos();
    let object = cos.get(image).expect("it reads");
    let stream = object.as_stream().expect("a stream");
    stream.dict.get_ref(cos.intern(key))
}

/// **Every PNG there is, and its samples in the document**: grey, colour and a
/// palette at each depth, with and without an alpha channel, a colour that is
/// transparent and a palette whose entries have alphas, whole and interlaced.
/// What needs no more than a filter's word for it goes in as its own bytes, and
/// the alpha of the rest is a soft mask.
#[test]
fn png_variants_embed() {
    let depths: [(u8, &[u8]); 5] = [
        (0, &[1, 2, 4, 8, 16]),
        (2, &[8, 16]),
        (3, &[1, 2, 4, 8]),
        (4, &[8, 16]),
        (6, &[8, 16]),
    ];
    let mut seen = 0;
    for (colour, depths) in depths {
        for depth in depths {
            let source = Samples::of(colour, *depth);
            let entries = 1u32 << depth.min(&8);
            let entry = |index: u32| vec![index * 5 % 251, 255 - index, index * 3 % 256];
            let palette: Vec<u8> = match colour {
                3 => (0..entries).flat_map(entry).map(|c| c as u8).collect(),
                _ => Vec::new(),
            };
            let alpha = |index: u32| (index * 77 + 9) % 256;
            // What `tRNS` may say of each, and whether that is a colour key.
            let transparent = match colour {
                0 => vec![(PngTransparency::Grey(1), true)],
                2 => vec![(PngTransparency::Rgb(1, 2, 3), true)],
                3 => vec![
                    (PngTransparency::Palette(vec![255, 0]), true),
                    (
                        PngTransparency::Palette((0..entries).map(|at| alpha(at) as u8).collect()),
                        false,
                    ),
                ],
                _ => Vec::new(),
            };
            let transparent = transparent.iter().map(Some).chain([None]);
            for (interlaced, transparent) in transparent.flat_map(|t| [(false, t), (true, t)]) {
                let transparency = transparent.map(|(transparency, _)| transparency);
                let keyed = transparent.is_some_and(|(_, keyed)| *keyed);
                let label = format!("{colour} at {depth}, {transparency:?}, {interlaced}");
                let file = source.png(colour, &palette, transparency, interlaced);
                let (document, image) = built(&label, &file);
                let picture = PictureFile::read(&file).and_then(|file| file.picture(0));
                let passed = picture.expect("it reads").passed_through();
                assert_eq!(
                    passed,
                    !interlaced && matches!(colour, 0 | 2 | 3),
                    "{label}"
                );
                assert_eq!(beside(&document, image, b"SMask").is_some(), {
                    let looked_up = transparency.is_some() && !keyed;
                    matches!(colour, 4 | 6) || looked_up || interlaced && transparency.is_some()
                });

                let read = document.image_samples(image).expect("its samples");
                assert!(read.warnings.is_empty(), "{label}: {:?}", read.warnings);
                assert_eq!((read.width, read.height), (13, 11), "{label}");
                // A decoded picture is of eight bits or sixteen, and in colour
                // where its palette is.
                let of_a_byte = (*depth).max(8);
                let top = (1u32 << depth) - 1;
                let expected = match colour {
                    _ if passed => source.only(0..source.channels),
                    3 => source.through(3, 8, entry),
                    0 if *depth < 8 => source.through(1, 8, |n| vec![n * 255 / top]),
                    0 | 4 => source.only(0..1),
                    _ => source.only(0..3),
                };
                assert_eq!(read.samples, expected.whole(), "{label}");
                assert_eq!(read.bits_per_component, expected.depth, "{label}");
                if passed {
                    let held = document.cos().stream_raw(image).expect("its data");
                    assert_eq!(held, idat(&file), "{label}");
                }

                // Opaque, but for the pixels the file says are not.
                let whole = (1u32 << of_a_byte) - 1;
                let opaque = |shown: bool| if shown { whole } else { 0 };
                let mask = match (colour, transparency) {
                    (4 | 6, _) => source.only(source.channels - 1..source.channels),
                    (3, Some(PngTransparency::Palette(alphas))) => source.through(1, 8, |n| {
                        vec![alphas.get(n as usize).map_or(255, |alpha| (*alpha).into())]
                    }),
                    (0, Some(PngTransparency::Grey(key))) => {
                        source.through(1, of_a_byte, |n| vec![opaque(n != u32::from(*key))])
                    }
                    (2, Some(PngTransparency::Rgb(red, green, blue))) => {
                        let key = [*red, *green, *blue].map(u32::from);
                        let pixels = source.numbers.chunks(3);
                        Samples {
                            channels: 1,
                            numbers: pixels.map(|pixel| opaque(pixel != key)).collect(),
                            ..source.only(0..1)
                        }
                    }
                    _ => {
                        assert_eq!(beside(&document, image, b"SMask"), None, "{label}");
                        continue;
                    }
                };
                seen += 1;
                if let Some(held) = beside(&document, image, b"SMask") {
                    let read = document.image_samples(held).expect("its samples");
                    assert_eq!(read.samples, mask.whole(), "{label}");
                    assert_eq!(read.bits_per_component, mask.depth, "{label}");
                    continue;
                }
                // 8.9.6.4's ranges: a pixel is masked out where every number of
                // it is in its own.
                let cos = document.cos();
                let object = cos.get(image).expect("it reads");
                let dict = &object.as_stream().expect("a stream").dict;
                let ranges = dict.get_array(cos.intern(b"Mask")).expect("a colour key");
                let ranges: Vec<i64> = ranges.iter().filter_map(|n| n.as_int()).collect();
                assert_eq!(ranges.len(), source.channels * 2, "{label}");
                let shown = source.numbers.chunks(source.channels).map(|pixel| {
                    let mut within = pixel.iter().zip(ranges.chunks(2));
                    !within.all(|(n, range)| (range[0]..=range[1]).contains(&i64::from(*n)))
                });
                let shown: Vec<u32> = shown.map(|shown| u32::from(shown) * whole).collect();
                assert_eq!(shown, mask.numbers, "{label}");
            }
        }
    }
    assert_eq!(seen, 2 * (5 + 2 + 4 * 2 + 2 + 2));
}

// ---- pages ---------------------------------------------------------------------

/// Where the sample `(column, row)` of a picture is when it is shown, in columns
/// and rows of it as it is shown, which are `size`: the words of the tag's values
/// 1 to 8 (TIFF 6.0 p.36), the side that row 0 is and the side column 0 is.
fn shown_at(tag: u32, (column, row): (u32, u32), size: (u32, u32)) -> (u32, u32) {
    let (right, bottom) = (size.0 - 1, size.1 - 1);
    match tag {
        1 => (column, row),
        2 => (right - column, row),
        3 => (right - column, bottom - row),
        4 => (column, bottom - row),
        5 => (row, column),
        6 => (right - row, column),
        7 => (right - row, bottom - column),
        8 => (row, bottom - column),
        _ => panic!("no orientation is {tag}"),
    }
}

/// The document of a page for each picture of `file`.
fn paged(label: &str, file: &[u8], pages: &ImagePages) -> Document {
    let mut builder = DocumentBuilder::new();
    let file = PictureFile::read(file).unwrap_or_else(|error| panic!("{label}: {error}"));
    let added = builder.add_image_pages(&file, pages);
    assert_eq!(added, Ok(file.pictures()), "{label}");
    let document = authored(label, builder.finish());
    assert_eq!(document.page_count() as usize, file.pictures(), "{label}");
    document
}

/// **A TIFF of three pages is three pages, each as large as its own resolution has
/// it and the way up its own tag has it**, which is as wide as it is shown: the
/// copies a scanner writes beside its pages are none. A directory that says
/// nothing of its resolution is of the one the caller gives.
#[test]
fn tiff_pages_sizes_and_orientation() {
    let (across, down) = (13u32, 7u32);
    let pixels = distinct_pixels(across, down);
    let strips = [pixels.clone()];
    let base: [(u16, &[u32]); 8] = [
        (254, &[0]),
        (256, &[13]),
        (257, &[7]),
        (258, &[8, 8, 8]),
        (259, &[1]),
        (262, &[2]),
        (277, &[3]),
        (278, &[7]),
    ];
    // What a directory says of its samples across and down, and how large 13 by 7
    // of them are then: 144 to an inch and 36; 72 and 144, to a centimetre; and
    // the caller's 36 both ways.
    let resolutions: [(&Fields<'_>, (f64, f64)); 3] = [
        (
            &[(282, &[144, 1]), (283, &[36, 1]), (296, &[2])],
            (6.5, 14.0),
        ),
        (
            &[(282, &[7200, 254]), (283, &[7200, 127]), (296, &[3])],
            (13.0, 3.5),
        ),
        (&[], (26.0, 14.0)),
    ];
    let pages = ImagePages {
        dpi: 36.0,
        ..ImagePages::default()
    };
    for tags in [[1u32, 6, 3], [2, 5, 8], [4, 7, 1]] {
        let tag = tags.map(|tag| [tag]);
        let mut directories: Vec<Vec<(u16, &[u32])>> = resolutions
            .iter()
            .zip(&tag)
            .map(|((resolution, _), tag)| [&base[..], resolution, &[(274, &tag[..])]].concat())
            .collect();
        // A page's own copy of itself, which says so (`NewSubfileType` 1).
        let mut copy = base.to_vec();
        copy[0] = (254, &[1]);
        directories.insert(1, copy);
        let directories: Vec<(&Fields<'_>, &[Vec<u8>])> = directories
            .iter()
            .map(|fields| (&fields[..], &strips[..]))
            .collect();
        let label = format!("a TIFF of the orientations {tags:?}");
        let document = paged(&label, &tiff(&directories), &pages);
        assert_eq!(document.page_count(), 3, "{label}");
        for ((index, tag), (_, stored)) in (0u32..).zip(tags).zip(&resolutions) {
            let label = format!("{label}, page {index}");
            let turned = tag >= 5;
            let shown = |(one, other)| if turned { (other, one) } else { (one, other) };
            let page = document.page(index).expect("a page");
            assert_eq!(page.size(), shown(*stored), "{label}");

            // Two pixels to a unit, at which each sample is a block of whole ones.
            draws_every_sample(&label, &page, 2.0, ((across, down), &pixels), tag);
        }
    }
}

/// That `page`, at a scale at which each of the samples is a block of whole pixels,
/// has each of them over all of its block, where the orientation `tag` puts it: the
/// samples as they are stored, three bytes each, so many across and down.
#[track_caller]
fn draws_every_sample(
    label: &str,
    page: &Page,
    scale: f64,
    ((across, down), pixels): ((u32, u32), &[u8]),
    tag: u32,
) {
    let drawn = page.render(&RenderOptions {
        scale,
        ..RenderOptions::default()
    });
    let size = if tag >= 5 {
        (down, across)
    } else {
        (across, down)
    };
    let block = (drawn.width / size.0, drawn.height / size.1);
    assert!(block.0 > 0 && block.1 > 0, "{label}");
    assert_eq!(
        (drawn.width, drawn.height),
        (block.0 * size.0, block.1 * size.1),
        "{label}"
    );
    for (at, sample) in (0u32..).zip(pixels.chunks_exact(3)) {
        let place = shown_at(tag, (at % across, at / across), size);
        for corner in 0..block.0 * block.1 {
            let (x, y) = (corner % block.0, corner / block.0);
            let (x, y) = (place.0 * block.0 + x, place.1 * block.1 + y);
            let from = y as usize * drawn.stride + x as usize * drawn.components();
            let pixel = &drawn.data[from..from + 3];
            assert_eq!(pixel, sample, "{label}, sample {at}, pixel {x}, {y}");
        }
    }
}

/// **A page past 14 400 units a side is one of larger units** (ISO 32000-1 14.11.2 and
/// C.2): as large on paper as its picture's resolution has it, within the limit in its
/// own units, and the picture over all of it, the way up it is shown. Each picture of a
/// file has its own, and one within the limit has points, as it always had. It is so in
/// a PDF/A of every part whose PDF has such units: what parts 2 and 3 say of a page's
/// sides (6.1.13) they say of units, and part 4 says nothing.
#[test]
fn a_page_past_the_limit_is_one_of_larger_units() {
    let size = (13u32, 7u32);
    let pixels = distinct_pixels(size.0, size.1);
    let strips = [pixels.clone()];
    let base: [(u16, &[u32]); 7] = [
        (256, &[13]),
        (257, &[7]),
        (258, &[8, 8, 8]),
        (259, &[1]),
        (262, &[2]),
        (277, &[3]),
        (278, &[7]),
    ];
    // What a directory says, which has a sample of 2048 points by 2048, one of 2048 by
    // 8192 that is shown turned, and one of a point; how large its page is, of how many
    // points a unit, and pixels to a point at which a sample is a block of whole ones.
    type Stated<'a> = (&'a Fields<'a>, u32, (f64, f64), f64, f64);
    let directories: [Stated<'_>; 3] = [
        (
            &[(282, &[9, 256]), (283, &[9, 256])],
            1,
            (26_624.0, 14_336.0),
            2.0,
            1.0 / 1024.0,
        ),
        (
            &[(274, &[6]), (282, &[9, 256]), (283, &[9, 1024])],
            6,
            (57_344.0, 26_624.0),
            4.0,
            1.0 / 1024.0,
        ),
        (&[], 1, (13.0, 7.0), 1.0, 2.0),
    ];
    let all: Vec<Vec<(u16, &[u32])>> = directories
        .iter()
        .map(|(stated, ..)| [&base[..], stated].concat())
        .collect();
    let all: Vec<(&Fields<'_>, &[Vec<u8>])> = all
        .iter()
        .map(|fields| (&fields[..], &strips[..]))
        .collect();
    let file = tiff(&all);
    let some = ImagePages::default();

    let holds = |label: &str, document: &Document| {
        assert_eq!(document.page_count(), 3, "{label}");
        for (index, (_, tag, points, unit, scale)) in (0u32..).zip(directories) {
            let label = format!("{label}, page {index}");
            let page = document.page(index).expect("a page");
            assert_eq!(page.size(), points, "{label}");
            assert_eq!(page.user_unit(), unit, "{label}");
            for side in [points.0 / unit, points.1 / unit] {
                assert!((3.0..=14_400.0).contains(&side), "{label}: {side} units");
            }
            draws_every_sample(&label, &page, scale, (size, &pixels), tag);
        }
    };
    holds("a PDF", &paged("a PDF", &file, &some));
    for (part, level) in [
        (ArchivalPart::Two, Some(ArchivalLevel::B)),
        (ArchivalPart::Three, Some(ArchivalLevel::B)),
        (ArchivalPart::Four, None),
    ] {
        let label = format!("PDF/A, {part:?}");
        let mut builder = DocumentBuilder::archival(profile(part, level));
        let opened = PictureFile::read(&file).expect("it opens");
        assert_eq!(builder.add_image_pages(&opened, &some), Ok(3), "{label}");
        let bytes = builder.finish_archival().expect("its profile is met");
        let document = authored(&label, bytes);
        let verdict = document.validate_pdfa();
        assert!(verdict.findings.is_empty(), "{:?}", verdict.findings);
        holds(&label, &document);
    }

    // A document of pages of points alone says nothing of units.
    let document = paged("a page of points", &tiff(&all[2..]), &some);
    assert!(document.cos().names_table().lookup(b"UserUnit").is_none());
}

/// A JPEG 2000 file with a `res ` box after the others of its header (T.800
/// I.5.3.7), of the resolution it was taken at and the one it is to be shown at,
/// down and then across, to a metre.
fn with_a_resolution(file: &[u8], taken: Grid, shown: Grid) -> Vec<u8> {
    let boxed = |name: &[u8; 4], body: &[u8]| {
        let length = (body.len() + 8) as u32;
        [&length.to_be_bytes()[..], name, body].concat()
    };
    let grid = |name: &[u8; 4], (down, across): Grid| {
        let parts = [down.0, down.1, across.0, across.1];
        let mut body: Vec<u8> = parts.into_iter().flat_map(u16::to_be_bytes).collect();
        body.extend([down.2, across.2].map(|power| power as u8));
        boxed(name, &body)
    };
    let both = [grid(b"resc", taken), grid(b"resd", shown)].concat();
    let stated = boxed(b"res ", &both);
    let named = file.windows(4).position(|four| four == b"jp2h");
    let from = named.expect("its header") - 4;
    let length = u32::from_be_bytes([file[from], file[from + 1], file[from + 2], file[from + 3]]);
    let end = from + length as usize;
    let mut out = file.to_vec();
    out[from..from + 4].copy_from_slice(&(length + stated.len() as u32).to_be_bytes());
    out.splice(end..end, stated);
    out
}

/// A numerator, a denominator and a power of ten, down and across.
type Grid = ((u16, u16, i8), (u16, u16, i8));

/// A JPEG XR file with `fields` in its directory, each a tag, a type and four bytes
/// (T.832 A.7): the directory is written again after everything else.
fn with_fields(file: &[u8], fields: &[(u16, u16, [u8; 4])]) -> Vec<u8> {
    let long = |at: usize| {
        let four = [file[at], file[at + 1], file[at + 2], file[at + 3]];
        u32::from_le_bytes(four) as usize
    };
    let directory = long(4);
    let count = usize::from(u16::from_le_bytes([file[directory], file[directory + 1]]));
    let mut entries: Vec<[u8; 12]> = file[directory + 2..directory + 2 + count * 12]
        .chunks_exact(12)
        .map(|entry| entry.try_into().expect("twelve bytes"))
        .filter(|entry: &[u8; 12]| {
            let tag = u16::from_le_bytes([entry[0], entry[1]]);
            fields.iter().all(|(own, ..)| *own != tag)
        })
        .collect();
    for (tag, kind, value) in fields {
        let mut entry = [0; 12];
        entry[..2].copy_from_slice(&tag.to_le_bytes());
        entry[2..4].copy_from_slice(&kind.to_le_bytes());
        entry[4..8].copy_from_slice(&1u32.to_le_bytes());
        entry[8..].copy_from_slice(value);
        entries.push(entry);
    }
    entries.sort_by_key(|entry| u16::from_le_bytes([entry[0], entry[1]]));
    let mut out = file.to_vec();
    out.resize(out.len().next_multiple_of(2), 0);
    let at = out.len() as u32;
    out[4..8].copy_from_slice(&at.to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(entries.as_flattened());
    out.extend_from_slice(&[0; 4]);
    out
}

/// A Windows bitmap of three bytes a pixel, its rows from the bottom, and
/// `resolution` samples to a metre.
fn bitmap((width, height): (u32, u32), pixels: &[u8], resolution: (i32, i32)) -> Vec<u8> {
    let mut rows = Vec::new();
    for row in pixels.chunks_exact(width as usize * 3).rev() {
        rows.extend(row.chunks_exact(3).flat_map(|p| [p[2], p[1], p[0]]));
        rows.resize(rows.len().next_multiple_of(4), 0);
    }
    let mut out = b"BM".to_vec();
    for field in [54 + rows.len() as u32, 0, 54, 40, width, height] {
        out.extend_from_slice(&field.to_le_bytes());
    }
    out.extend_from_slice(&[1, 0, 24, 0, 0, 0, 0, 0]);
    out.extend_from_slice(&(rows.len() as u32).to_le_bytes());
    out.extend_from_slice(&resolution.0.to_le_bytes());
    out.extend_from_slice(&resolution.1.to_le_bytes());
    out.extend_from_slice(&[0; 8]);
    out.extend_from_slice(&rows);
    out
}

/// A PNG of the samples with a `pHYs` chunk of so many to a metre (11.3.4.3).
fn png_of(size: (u32, u32), pixels: &[u8], (x, y): (u32, u32)) -> Vec<u8> {
    let mut file = rgb_png(size.0, size.1, pixels);
    let named = [&b"pHYs"[..], &x.to_be_bytes(), &y.to_be_bytes(), &[1]].concat();
    let check = crc32(&named).to_be_bytes();
    let chunk = [&9u32.to_be_bytes()[..], &named, &check].concat();
    file.splice(33..33, chunk);
    file
}

/// **A page is as large as the resolution its picture's file states**, in the
/// format's own way of stating one: a JFIF segment, a `pHYs` chunk, a bitmap's
/// header, a JPEG 2000 file's `res ` box, a JPEG XR's container and a JBIG2 page's
/// own information; and it is of the caller's where that is what the caller asks
/// for.
#[test]
fn a_page_is_as_large_as_its_picture_says() {
    let size = (13u32, 7u32);
    let pixels = distinct_pixels(size.0, size.1);
    let to_a_metre = |inch: f64| inch / 0.0254;

    let mut jfif = jpeg(size.0, size.1, &pixels, JpegProcess::Baseline);
    assert_eq!(&jfif[2..11], b"\xFF\xE0\0\x10JFIF\0", "the encoder's own");
    jfif[13..18].copy_from_slice(&[1, 1, 44, 0, 150]);
    let plain = jpeg_2000(size.0, size.1, &pixels, JpxContainer::Jp2);
    // Taken at 100 to a metre, and to be shown at 5000 across and 2500 down.
    let taken = ((1, 1, 2), (1, 1, 2));
    let jpx = with_a_resolution(&plain, taken, ((25, 10, 3), (5, 1, 3)));
    let jpx_taken = with_a_resolution(&plain, ((3, 1, 3), (60_000, 3, -1)), ((0, 1, 0), (1, 1, 0)));
    let jxr = include_bytes!("../../tinker-pdf-filters/tests/jxr/rgb24.jxr");
    let floats = [
        (0xBC82, 11, 192f32.to_le_bytes()),
        (0xBC83, 11, 96f32.to_le_bytes()),
    ];
    // T.832 Table 21: 4 is a quarter turn clockwise, TIFF's 6.
    let turned = [&floats[..], &[(0xBC02, 4, 4u32.to_le_bytes())]].concat();
    let raster = Jbig2Raster {
        width: 24,
        height: 7,
        stride: 3,
        data: ROWS.as_flattened(),
    };
    let page = jbig2_page(&raster, Jbig2PageCoding::Generic).expect("it encodes");
    let mut stream = page.stream.clone();
    let shape = [24u32.to_be_bytes(), 7u32.to_be_bytes()].concat();
    let at = stream.windows(8).position(|eight| eight == shape);
    let at = at.expect("its page information") + 8;
    stream[at..at + 4].copy_from_slice(&4000u32.to_be_bytes());
    stream[at + 4..at + 8].copy_from_slice(&2000u32.to_be_bytes());
    let jbig2 = jbig2_file(&stream, &page.globals).expect("it frames");

    // What each is, its samples across and down, and how many a metre has of them.
    type Stated = (&'static str, Vec<u8>, (u32, u32), (f64, f64));
    let files: [Stated; 9] = [
        ("JFIF", jfif, size, (to_a_metre(300.0), to_a_metre(150.0))),
        (
            "pHYs",
            png_of(size, &pixels, (5000, 2500)),
            size,
            (5000.0, 2500.0),
        ),
        (
            "a bitmap",
            bitmap(size, &pixels, (4000, 6000)),
            size,
            (4000.0, 6000.0),
        ),
        ("a JPEG 2000 file", jpx, size, (5000.0, 2500.0)),
        (
            "one that says how it was taken",
            jpx_taken,
            size,
            (2000.0, 3000.0),
        ),
        (
            "a JPEG XR",
            with_fields(jxr, &floats),
            (48, 32),
            (to_a_metre(192.0), to_a_metre(96.0)),
        ),
        (
            "one that is turned",
            with_fields(jxr, &turned),
            (32, 48),
            (to_a_metre(96.0), to_a_metre(192.0)),
        ),
        ("a JBIG2 file", jbig2, (24, 7), (4000.0, 2000.0)),
        // Less than nothing is no resolution, and the caller's is 72.
        (
            "a bitmap of none",
            bitmap(size, &pixels, (-4000, 6000)),
            size,
            (to_a_metre(72.0), to_a_metre(72.0)),
        ),
    ];
    for (what, file, samples, per_metre) in files {
        let document = paged(what, &file, &ImagePages::default());
        let (width, height) = document.page(0).expect("a page").size();
        // Metres of it, in seventy-seconds of an inch.
        let expected = (
            f64::from(samples.0) / per_metre.0 / 0.0254 * 72.0,
            f64::from(samples.1) / per_metre.1 / 0.0254 * 72.0,
        );
        let near = |one: f64, other: f64| (one - other).abs() < 1e-6;
        assert!(
            near(width, expected.0) && near(height, expected.1),
            "{what}: {width} by {height}, not {expected:?}"
        );

        let own = ImagePages {
            dpi: 36.0,
            stated: false,
            ..ImagePages::default()
        };
        let document = paged(what, &file, &own);
        let size = document.page(0).expect("a page").size();
        let twice = (f64::from(samples.0) * 2.0, f64::from(samples.1) * 2.0);
        assert_eq!(size, twice, "{what}, at the caller's");
    }
}

/// **A file goes in whole or not at all**: where one of its pictures is no page,
/// the document is what it was, and the error says which picture and what of it.
#[test]
fn a_file_with_a_picture_that_is_no_page_adds_none() {
    let pixels = distinct_pixels(13, 7);
    let (whole, short) = ([pixels.clone()], [pixels[..100].to_vec()]);
    let base: [(u16, &[u32]); 7] = [
        (256, &[13]),
        (257, &[7]),
        (258, &[8, 8, 8]),
        (259, &[1]),
        (262, &[2]),
        (277, &[3]),
        (278, &[7]),
    ];
    let small = [&base[..], &[(282, &[400, 1]), (283, &[72, 1])]].concat();
    let good = tiff(&[(&base, &whole), (&base, &whole)]);
    let cut = tiff(&[(&base, &whole), (&base, &short)]);
    let narrow = tiff(&[(&small, &whole)]);
    let wide = rgb_png(13, 7, &pixels);
    let some = ImagePages::default();
    let at = |dpi: f64| ImagePages { dpi, ..some };
    let within = |most: usize| ImagePages { most, ..some };

    type Begun = fn() -> DocumentBuilder;
    let untouched_in = |begun: Begun, file: &[u8], pages: &ImagePages| {
        let twin = |_: &mut DocumentBuilder| {};
        let build = |add: &mut dyn FnMut(&mut DocumentBuilder)| {
            let mut builder = begun();
            builder.add_page(20.0, 20.0, |page| page.fill_rect(1.0, 1.0, 5.0, 5.0, 0.5));
            add(&mut builder);
            builder.add_page(30.0, 30.0, |_| {});
            builder.finish()
        };
        let mut error = None;
        let with = build(&mut |builder| {
            let file = PictureFile::read(file).expect("it opens");
            error = builder.add_image_pages(&file, pages).err();
        });
        assert_eq!(with, build(&mut { twin }), "{error:?}");
        let ImagePagesError { picture, problem } = error.expect("an error");
        (picture, problem)
    };
    let untouched =
        |file: &[u8], pages: &ImagePages| untouched_in(DocumentBuilder::new, file, pages);
    assert_eq!(
        untouched(&cut, &some),
        (1, ImagePagesProblem::Picture(PictureError::Damaged))
    );
    let side = |width: f64, height: f64| ImagePagesProblem::PageSize { width, height };
    assert_eq!(untouched(&narrow, &some), (0, side(2.34, 7.0)));
    // A page has larger units than points from PDF 1.6 on (Table 30), which PDF/A-1
    // is before; and they are none of a page's with a side that is under three.
    let before: Begun = || DocumentBuilder::with_version(1, 5);
    let first: Begun =
        || DocumentBuilder::archival(profile(ArchivalPart::One, Some(ArchivalLevel::B)));
    for begun in [before, first] {
        let refused = untouched_in(begun, &wide, &at(0.05));
        assert_eq!(refused, (0, side(18_720.0, 10_080.0)));
    }
    let long = tiff(&[(
        &[&base[..], &[(282, &[1, 100]), (283, &[72, 3])]].concat(),
        &whole,
    )]);
    assert_eq!(untouched(&long, &some), (0, side(93_600.0, 21.0)));
    for dpi in [0.0, -72.0, f64::NAN, f64::INFINITY, 1e-12, 1e-320] {
        let (picture, problem) = untouched(&wide, &at(dpi));
        let of_a_page = matches!(problem, ImagePagesProblem::PageSize { .. });
        assert!(picture == 0 && of_a_page, "{dpi}: {problem:?}");
    }
    // Each picture is of 273 bytes as it stands.
    assert_eq!(
        untouched(&good, &within(400)),
        (1, ImagePagesProblem::TooLarge { most: 400 })
    );
    let mut builder = DocumentBuilder::new();
    let file = PictureFile::read(&good).expect("it opens");
    assert_eq!(builder.add_image_pages(&file, &within(546)), Ok(2));
}

/// **A page of a picture has that one image and no other page has it**: a name of
/// the document's own goes on naming what it named, before and after.
#[test]
fn the_image_of_a_page_is_of_no_other_page() {
    let (red, blue) = ([200u8, 0, 0].repeat(64), [0u8, 0, 200].repeat(64));
    let mut builder = DocumentBuilder::new();
    let image = |pixels| ImageData::Rgb8 {
        width: 8,
        height: 8,
        data: pixels,
    };
    assert!(builder.add_image(b"Im0", &image(&red)));
    let own = |page: &mut tinker_pdf::PageBuilder| page.image(b"Im0", 0.0, 0.0, 8.0, 8.0);
    builder.add_page(8.0, 8.0, own);
    let png = rgb_png(8, 8, &blue);
    let file = PictureFile::read(&png).expect("it opens");
    let some = ImagePages::default();
    assert_eq!(builder.add_image_pages(&file, &some), Ok(1));
    builder.add_page(8.0, 8.0, own);
    let document = authored("a page of a picture among others", builder.finish());
    for (index, colour) in (0..).zip([&red, &blue, &red]) {
        let page = document.page(index).expect("a page");
        let drawn = page.render(&RenderOptions::default());
        assert_eq!(drawn.data[..3], colour[..3], "page {index}");
        assert_eq!(page.images().len(), 1, "page {index}");
    }
    let references: Vec<_> = (0..3)
        .map(|index| document.page(index).expect("a page").images()[0].reference)
        .collect();
    assert!(references[0] == references[2] && references[0] != references[1]);
}

// ---- PDF/A ---------------------------------------------------------------------

/// `rows` behind a TIFF's `Compression` 5 (TIFF 6.0 p.57), each byte a code of its
/// own and the table cleared before a code is of more than nine bits.
fn lzw(rows: &[u8]) -> Vec<u8> {
    let codes = rows.chunks(200).flat_map(|run| {
        let run = run.iter().map(|&byte| u32::from(byte));
        [256].into_iter().chain(run)
    });
    let nine = |code: u32| (0..9).rev().map(move |bit| ((code >> bit) & 1) as u8);
    let mut bits: Vec<u8> = codes.chain([257]).flat_map(nine).collect();
    bits.resize(bits.len().next_multiple_of(8), 0);
    let byte = |bits: &[u8]| bits.iter().fold(0, |held, bit| (held << 1) | bit);
    bits.chunks(8).map(byte).collect()
}

fn profile(part: ArchivalPart, level: Option<ArchivalLevel>) -> ArchivalProfile {
    ArchivalProfile {
        part,
        level,
        destination_profile: tinker_pdf::SRGB_PROFILE.to_vec(),
        destination_space: DeviceSpace::Rgb,
        output_condition: "sRGB IEC 61966-2-1".to_owned(),
        language: Some("en".to_owned()),
    }
}

/// The image of each page of a document of pictures and the soft mask it has, by
/// their samples.
fn images_of(document: &Document) -> Vec<(ImageSamples, Option<ImageSamples>)> {
    let samples = |image| document.image_samples(image).expect("its samples");
    let pages = 0..document.page_count();
    pages
        .map(|index| {
            let images = document.page(index).expect("a page").images();
            assert_eq!(images.len(), 1, "page {index}");
            let image = images[0].reference.expect("an XObject");
            let mask = beside(document, image, b"SMask");
            (samples(image), mask.map(samples))
        })
        .collect()
}

/// **A document of pictures is the PDF/A its profile says, whatever they were
/// coded in**: the validator finds nothing of it under any part, no image of it is
/// behind a filter or of a depth that the part has not, and every sample is the
/// one that the same file has in a document of no profile. A picture that a part
/// cannot have is refused by the clause, and nothing of its file is in the
/// document.
#[test]
fn images_to_pdf_a_validate() {
    let (width, height) = (29, 17);
    let pixels = distinct_pixels(width, height);
    let palette: Vec<u8> = (0..48).map(|at| (at * 5) as u8).collect();
    let keyed = PngTransparency::Palette(vec![255, 0]);
    let looked_up = PngTransparency::Palette(vec![0, 90, 255]);

    // Three pages: a fax, colours behind LZW and what undoes them, and grey.
    let source = CcittSource {
        columns: 24,
        rows: 7,
        black_is_1: true,
        stride: 3,
        end_of_block: false,
        data: ROWS.as_flattened(),
    };
    let fax = [ccitt_g4_encode(&source).expect("it encodes")];
    let row = |row: &[u8]| {
        let before = |at: usize| at.checked_sub(3).map_or(0, |at| row[at]);
        let less = row.iter().enumerate();
        let less = less.map(|(at, byte)| byte.wrapping_sub(before(at)));
        less.collect::<Vec<u8>>()
    };
    let colours: Vec<u8> = pixels.chunks(width as usize * 3).flat_map(row).collect();
    let colours = [lzw(&colours)];
    let grey = [lzw(&pixels[..width as usize * height as usize])];
    let (wide, high) = ([width], [height]);
    let pages = tiff(&[
        (
            &[
                (256, &[24]),
                (257, &[7]),
                (258, &[1]),
                (259, &[4]),
                (262, &[0]),
                (277, &[1]),
                (278, &[7]),
            ],
            &fax,
        ),
        (
            &[
                (256, &wide),
                (257, &high),
                (258, &[8, 8, 8]),
                (259, &[5]),
                (262, &[2]),
                (274, &[6]),
                (277, &[3]),
                (278, &high),
                (317, &[2]),
            ],
            &colours,
        ),
        (
            &[
                (256, &wide),
                (257, &high),
                (258, &[8]),
                (259, &[5]),
                (262, &[1]),
                (277, &[1]),
                (278, &high),
            ],
            &grey,
        ),
    ]);
    let raster = Jbig2Raster {
        width: 24,
        height: 7,
        stride: 3,
        data: ROWS.as_flattened(),
    };
    let page = jbig2_page(&raster, Jbig2PageCoding::Generic).expect("it encodes");

    // Each with what part 1 refuses it by.
    let depth = ArchivalRefusal::SampleDepth { bits: 16 };
    let opacity = ArchivalRefusal::Transparency { feature: "SMask" };
    let palette = |transparency| Samples::of(3, 4).png(3, &palette, transparency, false);
    let files: [(&str, Vec<u8>, Option<&ArchivalRefusal>); 12] = [
        ("a PNG", rgb_png(width, height, &pixels), None),
        ("a palette", palette(None), None),
        ("a palette with a colour key", palette(Some(&keyed)), None),
        (
            "a palette with an alpha",
            palette(Some(&looked_up)),
            Some(&opacity),
        ),
        (
            "a PNG with an alpha channel",
            Samples::of(6, 8).png(6, &[], None, true),
            Some(&opacity),
        ),
        (
            "a PNG of sixteen bits",
            Samples::of(2, 16).png(2, &[], None, false),
            Some(&depth),
        ),
        (
            "a JPEG",
            jpeg(width, height, &pixels, JpegProcess::Progressive),
            None,
        ),
        (
            "a JPEG 2000 file",
            jpeg_2000(width, height, &pixels, JpxContainer::Jp2),
            None,
        ),
        (
            "a JPEG 2000 codestream",
            jpeg_2000(width, height, &pixels, JpxContainer::Codestream),
            None,
        ),
        ("a TIFF of three pages", pages, None),
        (
            "a JBIG2 file",
            jbig2_file(&page.stream, &page.globals).expect("it frames"),
            None,
        ),
        (
            "a bitmap",
            bitmap((width, height), &pixels, (4000, 4000)),
            None,
        ),
    ];
    for (part, level, flavour) in [
        (ArchivalPart::One, Some(ArchivalLevel::B), "PDF/A-1B"),
        (ArchivalPart::Two, Some(ArchivalLevel::B), "PDF/A-2B"),
        (ArchivalPart::Two, Some(ArchivalLevel::U), "PDF/A-2U"),
        (ArchivalPart::Three, Some(ArchivalLevel::B), "PDF/A-3B"),
        (ArchivalPart::Four, None, "PDF/A-4"),
    ] {
        let first = part == ArchivalPart::One;
        let mut builder = DocumentBuilder::archival(profile(part, level));
        let mut expected = Vec::new();
        for (what, file, refusal) in &files {
            let label = format!("{what}, {flavour}");
            let opened = PictureFile::read(file).expect("it opens");
            let added = builder.add_image_pages(&opened, &ImagePages::default());
            if let Some(refusal) = refusal.filter(|_| first) {
                let problem = ImagePagesProblem::Refused(refusal.clone());
                let error = ImagePagesError {
                    picture: 0,
                    problem,
                };
                assert_eq!(added, Err(error), "{label}");
                assert_eq!(builder.refusals().last(), Some(refusal), "{label}");
                continue;
            }
            assert_eq!(added, Ok(opened.pictures()), "{label}");
            let plain = images_of(&paged(&label, file, &ImagePages::default()));
            expected.extend(plain.into_iter().map(|image| (label.clone(), image)));
        }
        assert_eq!(builder.refusals().len(), if first { 3 } else { 0 });

        let bytes = builder.finish_archival().expect("its profile is met");
        let document = authored(flavour, bytes);
        let verdict = document.validate_pdfa();
        assert!(verdict.findings.is_empty(), "{:?}", verdict.findings);
        assert!(verdict.coverage.is_complete(), "{flavour}");
        let claimed = verdict.flavour.map(|flavour| flavour.to_string());
        assert_eq!(claimed.as_deref(), Some(flavour));

        let images = images_of(&document);
        assert_eq!(images.len(), expected.len(), "{flavour}");
        for ((image, mask), (label, (plain, plain_mask))) in images.iter().zip(&expected) {
            assert_eq!(mask.is_some(), plain_mask.is_some(), "{label}");
            let masks = mask.iter().zip(plain_mask);
            for (image, plain) in masks.chain([(image, plain)]) {
                assert_eq!(
                    (image.width, image.height, image.components),
                    (plain.width, plain.height, plain.components),
                    "{label}"
                );
                assert_eq!(image.bits_per_component, plain.bits_per_component);
                assert_eq!(image.samples, plain.samples, "{label}");
                assert_eq!(image.opacity, plain.opacity, "{label}");
                // PDF 1.4, which part 1 is of, has neither.
                let later = image.codec == SampleCodec::Jpx || image.bits_per_component > 8;
                assert!(!(first && later), "{label}");
            }
        }
    }

    // The device that a document is for has the colours of its pictures.
    let inks = [distinct_pixels(4, 4)];
    let inks = tiff(&[(
        &[
            (256, &[4]),
            (257, &[3]),
            (258, &[8, 8, 8, 8]),
            (259, &[1]),
            (262, &[5]),
            (277, &[4]),
            (278, &[3]),
        ],
        &inks,
    )]);
    let photograph = jpeg(width, height, &pixels, JpegProcess::Baseline);
    let print = ArchivalProfile {
        destination_profile: pdfa_support::cmyk_like(),
        destination_space: DeviceSpace::Cmyk,
        output_condition: "Custom".to_owned(),
        ..profile(ArchivalPart::Two, Some(ArchivalLevel::B))
    };
    let screen = profile(ArchivalPart::Two, Some(ArchivalLevel::B));
    for (profile, held, refused, space) in [
        (print, &inks, &photograph, DeviceSpace::Rgb),
        (screen, &photograph, &inks, DeviceSpace::Cmyk),
    ] {
        let mut builder = DocumentBuilder::archival(profile);
        let mut add = |file: &[u8]| {
            let file = PictureFile::read(file).expect("it opens");
            builder.add_image_pages(&file, &ImagePages::default())
        };
        assert_eq!(add(held), Ok(1));
        let refusal = ArchivalRefusal::DeviceColour { space };
        assert_eq!(
            add(refused).map_err(|error| error.problem),
            Err(ImagePagesProblem::Refused(refusal))
        );
        let bytes = builder.finish_archival().expect("its profile is met");
        let document = authored("pictures for one device", bytes);
        assert_eq!(document.page_count(), 1);
    }

    // Level A asks for what a picture shows, which no file says: its page is one
    // that the caller tags.
    let archive = profile(ArchivalPart::Two, Some(ArchivalLevel::A));
    let mut builder = DocumentBuilder::archival(archive);
    let picture = PictureFile::read(&photograph).and_then(|file| file.picture(0));
    let picture = picture.expect("it reads");
    assert!(builder.add_image(b"Im0", &picture.image()));
    let size = (f64::from(width), f64::from(height));
    builder.add_page(size.0, size.1, |page| {
        let figure = Tag::new(b"Figure").alt("Every colour there is a name for");
        page.tagged_with(&figure, |page| {
            page.image(b"Im0", 0.0, 0.0, size.0, size.1);
        });
    });
    let bytes = builder.finish_archival().expect("its profile is met");
    let document = authored("a picture that is told of", bytes);
    let claimed = document.validate_pdfa().flavour;
    let claimed = claimed.map(|flavour| flavour.to_string());
    assert_eq!(claimed.as_deref(), Some("PDF/A-2A"));
}
