//! **Picture files taken into a document** (`PictureFile`,
//! `docs/features/creation.md`): what of a file a document holds, and that what
//! it draws of it is what the file has.
//!
//! Most of the pictures here are coded from samples this file wrote, so a
//! document's stream is compared with the file's own coded bytes, and what it
//! decodes to with those samples (ruling 13).

mod cbz_support;
mod written_support;

use cbz_support::{distinct_pixels, rgb_png};
use tinker_pdf::{
    Document, DocumentBuilder, ImageData, ObjRef, PictureFile, PictureFormat, SampleCodec,
    WriteOptions,
};
use tinker_pdf_filters::{
    ccitt_g4_encode, jbig2_file, jbig2_page, jpeg_decode, jpeg_encode, jpx_encode, CcittSource,
    Jbig2PageCoding, Jbig2Raster, JpegOptions, JpegProcess, JpegSource, JpegSourceColour,
    JpxColour, JpxContainer, JpxOptions, JpxSource,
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
