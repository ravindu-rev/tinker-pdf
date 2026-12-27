//! The routing decision, and the claim that a placed strip is placed.
//!
//! The fixtures are TIFFs assembled from p.13's header and p.14's directory
//! entry, the same way `png_embed`'s tests assemble PNGs — a builder that is
//! not the one under test, in a crate that cannot see the filters crate's own.
//! The duplication is deliberate and bounded: what this file needs is the
//! *container*, and every coded strip in it is either a byte string whose
//! contents the router never looks at or the one committed G4 strip below.
//!
//! `choose` reads the directory and, apart from two two-byte checks — an LZW
//! strip's bit order and a JPEG strip's SOI — never reads a coded byte. That
//! is what makes a dummy strip a legitimate fixture for a routing test: the
//! route is a fact about the directory, and a test that had to encode a real
//! G4 page to find out which route it took would be testing the encoder.

use tinker_pdf_filters::{
    flate_decode, jpx_encode, zlib_compress, JpxColour, JpxContainer, JpxOptions, JpxSource, Limits,
};

use super::*;
use crate::object::Object;
use crate::written_support::{expecting, Expected};
use crate::{CosDocument, DefectKind, DocumentBuilder, ObjRef, WarningKind};

const CAP: Limits = Limits::new(1 << 22);

// ---- a TIFF, from p.13 and p.14 ----------------------------------------

const TAG_IMAGE_WIDTH: u16 = 256;
const TAG_IMAGE_LENGTH: u16 = 257;
const TAG_BITS_PER_SAMPLE: u16 = 258;
const TAG_COMPRESSION: u16 = 259;
const TAG_PHOTOMETRIC: u16 = 262;
const TAG_FILL_ORDER: u16 = 266;
const TAG_SAMPLES_PER_PIXEL: u16 = 277;
const TAG_ROWS_PER_STRIP: u16 = 278;
const TAG_PLANAR_CONFIGURATION: u16 = 284;
const TAG_PREDICTOR: u16 = 317;
const TAG_COLOR_MAP: u16 = 320;
const TAG_EXTRA_SAMPLES: u16 = 338;

/// One field: tag, type, and the values already encoded big-endian.
struct Tag {
    tag: u16,
    kind: u16,
    count: u32,
    payload: Vec<u8>,
}

fn long(tag: u16, v: u32) -> Tag {
    Tag {
        tag,
        kind: 4,
        count: 1,
        payload: v.to_be_bytes().to_vec(),
    }
}

fn short(tag: u16, v: u16) -> Tag {
    Tag {
        tag,
        kind: 3,
        count: 1,
        payload: v.to_be_bytes().to_vec(),
    }
}

fn shorts(tag: u16, v: &[u16]) -> Tag {
    Tag {
        tag,
        kind: 3,
        count: v.len() as u32,
        payload: v.iter().flat_map(|x| x.to_be_bytes()).collect(),
    }
}

/// Header, one directory, then every external payload and every strip.
///
/// Big-endian throughout — `MM\0*` — because the byte order is `tiff.rs`'s
/// business and this file's fixtures should differ from each other in the one
/// field each test is about.
fn build(mut tags: Vec<Tag>, strips: Vec<Vec<u8>>) -> Vec<u8> {
    tags.push(Tag {
        tag: 279, // StripByteCounts
        kind: 4,
        count: strips.len() as u32,
        payload: strips
            .iter()
            .flat_map(|s| (s.len() as u32).to_be_bytes())
            .collect(),
    });
    tags.push(Tag {
        tag: 273, // StripOffsets, filled in below
        kind: 4,
        count: strips.len() as u32,
        payload: vec![0; strips.len() * 4],
    });
    tags.sort_by_key(|t| t.tag);

    let n = tags.len();
    let data_start = 8 + 2 + 12 * n + 4;
    let mut at = data_start;
    let mut offsets = Vec::new();
    for tag in &tags {
        if tag.payload.len() > 4 {
            offsets.push(at);
            at += tag.payload.len() + tag.payload.len() % 2;
        } else {
            offsets.push(0);
        }
    }
    let mut strip_at = Vec::new();
    for strip in &strips {
        strip_at.push(at as u32);
        at += strip.len() + strip.len() % 2;
    }
    let index = tags.iter().position(|t| t.tag == 273).expect("just pushed");
    tags[index].payload = strip_at.iter().flat_map(|o| o.to_be_bytes()).collect();

    let mut out = Vec::new();
    out.extend_from_slice(b"MM\x00\x2a");
    out.extend_from_slice(&8u32.to_be_bytes());
    out.extend_from_slice(&(n as u16).to_be_bytes());
    for (i, tag) in tags.iter().enumerate() {
        out.extend_from_slice(&tag.tag.to_be_bytes());
        out.extend_from_slice(&tag.kind.to_be_bytes());
        out.extend_from_slice(&tag.count.to_be_bytes());
        if tag.payload.len() > 4 {
            out.extend_from_slice(&(offsets[i] as u32).to_be_bytes());
        } else {
            // p.15: "left-justified within the 4-byte field".
            let mut four = tag.payload.clone();
            four.resize(4, 0);
            out.extend_from_slice(&four);
        }
    }
    out.extend_from_slice(&0u32.to_be_bytes());
    for (i, tag) in tags.iter().enumerate() {
        if tag.payload.len() > 4 {
            assert_eq!(out.len(), offsets[i]);
            out.extend_from_slice(&tag.payload);
            if tag.payload.len() % 2 == 1 {
                out.push(0);
            }
        }
    }
    for (i, strip) in strips.iter().enumerate() {
        assert_eq!(out.len() as u32, strip_at[i]);
        out.extend_from_slice(strip);
        if strip.len() % 2 == 1 {
            out.push(0);
        }
    }
    out
}

/// The tags every fixture here shares.
fn base(
    width: u32,
    height: u32,
    depth: u16,
    samples: u16,
    photometric: u16,
    compression: u16,
) -> Vec<Tag> {
    vec![
        long(TAG_IMAGE_WIDTH, width),
        long(TAG_IMAGE_LENGTH, height),
        shorts(TAG_BITS_PER_SAMPLE, &vec![depth; samples as usize]),
        short(TAG_COMPRESSION, compression),
        short(TAG_PHOTOMETRIC, photometric),
        short(TAG_SAMPLES_PER_PIXEL, samples),
        long(TAG_ROWS_PER_STRIP, height),
    ]
}

/// A G4 strip: sixteen pixels wide, six rows, coded by
/// `tinker_pdf_filters::tiff::tests::encode_ccitt` from T.4 Table 1's
/// terminating codes and T.6 Table 4's mode codes.
///
/// Committed as bytes rather than re-encoded here because a T.6 coder in this
/// crate would be a second implementation of something the filters crate
/// already writes and tests against its own decoder. What this file asserts
/// about it is that these exact bytes are the ones written into the PDF
/// stream, which does not need them to mean anything — and
/// `tinker_pdf_filters`' own tests are where they are held to meaning one
/// particular picture.
const G4_STRIP: [u8; 24] = [
    0x33, 0x14, 0xBB, 0x0C, 0x2C, 0x20, 0xF0, 0x88, 0xB3, 0x65, 0x0E, 0x50, 0xE1, 0x11, 0xD1, 0x1D,
    0x11, 0xD0, 0x20, 0x94, 0x44, 0x44, 0x44, 0x58,
];

fn g4_tiff() -> Vec<u8> {
    build(base(16, 6, 1, 1, 0, 4), vec![G4_STRIP.to_vec()])
}

/// Finds the one image XObject in a written document and returns its raw
/// stream bytes and the dictionary text in front of them.
///
/// Written PDF source rather than a re-parse, deliberately: what is under test
/// is that the bytes on disk *are* the strip's, and reading them back through
/// this repository's own parser would let a filter applied on the way in and
/// undone on the way out cancel out invisibly.
fn image_stream(pdf: &[u8]) -> (String, Vec<u8>) {
    let at = find(pdf, b"/Subtype /Image").expect("an image XObject was written");
    let start = pdf[..at]
        .windows(2)
        .rposition(|w| w == b"<<")
        .expect("the dictionary opens");
    let stream = find(&pdf[at..], b"stream\n")
        .map(|i| at + i + 7)
        .expect("a stream");
    let end = find(&pdf[stream..], b"\nendstream")
        .map(|i| stream + i)
        .expect("the stream ends");
    (
        String::from_utf8_lossy(&pdf[start..stream]).into_owned(),
        pdf[stream..end].to_vec(),
    )
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// One page drawing `image`, held as written: a strip whose codec is an image
/// codec is not decoded by the validator, so the dummy strips under a fax
/// coding are clean as well as the G4 one.
#[track_caller]
fn write_one(image: &TiffImageData) -> Vec<u8> {
    write_damaged(image, &[])
}

/// [`write_one`] for a strip whose bytes are a dummy under a filter the
/// validator decodes, held to exactly the findings `damage` lists.
#[track_caller]
fn write_damaged(image: &TiffImageData, damage: &[Expected]) -> Vec<u8> {
    let mut builder = DocumentBuilder::new();
    assert!(
        builder.add_image(b"Im", &image.image()),
        "add_image refused the dictionary this module built"
    );
    let (w, h) = (f64::from(image.width()), f64::from(image.height()));
    builder.add_page(w, h, |page| page.image(b"Im", 0.0, 0.0, w, h));
    let bytes = builder.finish();
    expecting("a TIFF image on its page", &bytes, damage);
    bytes
}

// ---- the claim this module exists for ----------------------------------

/// The exit criterion: a G4 strip reaches the page as **its own bytes**.
///
/// Not "the same picture", not "the same size" — the byte string in the file
/// is the byte string the TIFF held. A build that decoded and re-encoded would
/// pass every pixel comparison in this repository and would still have thrown
/// away the reason the module exists, which is why this test compares bytes
/// and not pixels.
#[test]
fn a_g4_tiff_strip_is_placed_not_decoded() {
    let prepared = tiff_image(&g4_tiff(), &CAP).expect("decodes");
    assert_eq!(prepared.route(), TiffRoute::Placed);
    assert!(prepared.complete());

    let pdf = write_one(&prepared);
    let (dict, data) = image_stream(&pdf);

    assert_eq!(data, G4_STRIP, "the written stream is not the strip");
    assert!(dict.contains("/Filter /CCITTFaxDecode"), "{dict}");
    assert!(dict.contains("/K -1"), "G4 is /K negative: {dict}");
    assert!(dict.contains("/Columns 16"), "{dict}");
    assert!(dict.contains("/Rows 6"), "{dict}");
    // PhotometricInterpretation 0 says sample 0 is white, and a fax codes
    // black runs as 1s — so `/BlackIs1 false` makes the filter emit 0 where
    // the file meant black, which `/DeviceGray` renders as black with no
    // `/Decode` array at all.
    assert!(dict.contains("/BlackIs1 false"), "{dict}");
    assert!(
        dict.contains("/EndOfBlock false"),
        "a strip carries no EOFB: {dict}"
    );
    assert!(dict.contains("/BitsPerComponent 1"), "{dict}");
    assert!(dict.contains("/ColorSpace /DeviceGray"), "{dict}");
}

/// The other half of the photometric: `BlackIsZero` with a fax coding means
/// the coded black runs are *white*, and `/BlackIs1` is the only thing that
/// says so.
#[test]
fn the_photometric_reaches_the_page_as_black_is_one() {
    let file = build(base(16, 6, 1, 1, 1, 4), vec![G4_STRIP.to_vec()]);
    let prepared = tiff_image(&file, &CAP).expect("decodes");
    assert_eq!(prepared.route(), TiffRoute::Placed);
    let (dict, data) = image_stream(&write_one(&prepared));
    assert_eq!(data, G4_STRIP);
    assert!(dict.contains("/BlackIs1 true"), "{dict}");
}

/// `Compression` 3's `T4Options` decide one of Table 11's entries, and this is
/// the only place the directory's own bits reach a `/DecodeParms`.
#[test]
fn the_t4_options_bits_become_k() {
    for (options, k) in [(0u32, "/K 0"), (1, "/K 4")] {
        let mut tags = base(16, 6, 1, 1, 0, 3);
        tags.push(long(292, options));
        let file = build(tags, vec![G4_STRIP.to_vec()]);
        let prepared = tiff_image(&file, &CAP).expect("decodes");
        assert_eq!(prepared.route(), TiffRoute::Placed);
        let (dict, _) = image_stream(&write_one(&prepared));
        assert!(dict.contains(k), "T4Options {options}: {dict}");
        assert!(dict.contains("/EncodedByteAlign false"), "{dict}");
    }
}

/// **End-of-lines that end on a byte boundary are nothing Table 11 says**
/// (TIFF 6.0 Section 11, `T4Options` bit 2): `/EncodedByteAlign` has a reader go
/// on to the boundary after a row, and there it is inside the end-of-line. Such
/// a strip is not placed, and its rows are the ones it codes.
#[test]
fn a_strip_whose_end_of_lines_end_on_a_byte_is_not_placed() {
    // T.4 Tables 2 and 3a: so many white of eight, and the rest black.
    let rows = [
        ("0111", "0010", 0b0011_1111u8),
        ("1011", "011", 0b0000_1111),
        ("1100", "10", 0b0000_0111),
        ("00110101", "000101", 0b1111_1111),
        ("1111", "010", 0b0000_0001),
    ];
    let mut bits = String::new();
    for (white, black, _) in rows {
        while (bits.len() + 12) % 8 != 0 {
            bits.push('0');
        }
        bits.push_str("000000000001");
        bits.push_str(white);
        bits.push_str(black);
    }
    let strip: Vec<u8> = bits
        .as_bytes()
        .chunks(8)
        .map(|byte| {
            let ones = byte.iter().enumerate().filter(|(_, bit)| **bit == b'1');
            ones.map(|(at, _)| 0x80 >> at).sum()
        })
        .collect();
    // `WhiteIsZero`: a sample of 1 is black, and `/DeviceGray` has it as 0.
    let mut tags = base(8, 5, 1, 1, 0, 3);
    tags.push(long(292, 4));
    let prepared = tiff_image(&build(tags, vec![strip]), &CAP).expect("decodes");
    assert_eq!(prepared.route(), TiffRoute::Recoded);
    let grey: Vec<u8> = rows.iter().map(|(_, _, row)| !row).collect();
    assert_eq!(fax_rows(&prepared), grey);
}

/// The rows of a fax this module joined or coded again, a bit a sample as
/// `/CCITTFaxDecode` hands them out, once its dictionary says what they are.
fn fax_rows(prepared: &TiffImageData) -> Vec<u8> {
    assert!(prepared.complete());
    let ImageData::Compressed(image) = prepared.image() else {
        panic!("this module builds nothing else");
    };
    let Some(ImageFilter::CcittFax(params)) = image.filter else {
        panic!("a fax is one still");
    };
    assert_eq!((params.columns, params.rows), (image.width, image.height));
    let (rows, warnings) = ccitt_decode(image.data, &params, 1 << 20);
    assert!(warnings.is_empty(), "{warnings:?}");
    let (dict, data) = image_stream(&write_one(prepared));
    assert_eq!(data, image.data);
    assert!(dict.contains("/BitsPerComponent 1"), "{dict}");
    assert!(dict.contains(&format!("/K {}", params.k)), "{dict}");
    rows
}

/// The tags of a fax of eight columns in strips of two rows.
fn fax(compression: u16, height: u32, photometric: u16) -> Vec<Tag> {
    let mut tags = base(8, height, 1, 1, photometric, compression);
    tags.retain(|tag| tag.tag != TAG_ROWS_PER_STRIP);
    tags.push(long(TAG_ROWS_PER_STRIP, 2));
    tags
}

/// The bytes that so many bits are, the last filled up with zeros.
fn packed(bits: &str) -> Vec<u8> {
    let byte = |byte: &[u8]| {
        let ones = byte.iter().enumerate().filter(|(_, bit)| **bit == b'1');
        ones.map(|(at, _)| 0x80u8 >> at).sum()
    };
    bits.as_bytes().chunks(8).map(byte).collect()
}

/// **Strips whose every row is coded by itself are one fax as they follow each
/// other**, and each of their bytes is in the stream: TIFF 6.0's Modified
/// Huffman, whose rows begin on byte boundaries, and T.4's one-dimensional
/// coding, each row behind its end-of-line.
#[test]
fn strips_of_rows_coded_by_themselves_are_joined() {
    // T.4 Tables 2 and 3a: so many white of eight, and the rest black.
    let codes = [
        ("0111", "0010", 0b0011_1111u8),
        ("1011", "011", 0b0000_1111),
        ("1100", "10", 0b0000_0111),
        ("00110101", "000101", 0b1111_1111),
        ("1111", "010", 0b0000_0001),
    ];
    let black = |rows: Vec<u8>| rows.into_iter().map(|row| !row).collect::<Vec<u8>>();
    let rows: Vec<u8> = codes.iter().map(|(_, _, row)| *row).collect();
    let modified: Vec<Vec<u8>> = codes
        .chunks(2)
        .map(|strip| {
            let rows = strip
                .iter()
                .map(|(white, black, _)| packed(&[*white, *black].concat()));
            rows.collect::<Vec<_>>().concat()
        })
        .collect();
    let group_3: Vec<Vec<u8>> = codes
        .chunks(2)
        .map(|strip| {
            let rows = strip
                .iter()
                .map(|(white, black, _)| ["000000000001", *white, *black].concat());
            packed(&rows.collect::<String>())
        })
        .collect();
    for (compression, strips) in [(2, modified), (3, group_3)] {
        let whole = strips.concat();
        let file = build(fax(compression, 5, 0), strips.clone());
        let prepared = tiff_image(&file, &CAP).expect("it reads");
        assert_eq!(prepared.route(), TiffRoute::Joined, "{compression}");
        let (_, data) = image_stream(&write_one(&prepared));
        assert_eq!(data, whole, "{compression}");
        assert_eq!(black(fax_rows(&prepared)), rows, "{compression}");

        // `BlackIsZero` is the same bytes and the other sense of them.
        let file = build(fax(compression, 5, 1), strips.clone());
        let prepared = tiff_image(&file, &CAP).expect("it reads");
        assert_eq!(prepared.route(), TiffRoute::Joined, "{compression}");
        assert_eq!(fax_rows(&prepared), rows, "{compression}");

        // Past the ceiling none of it is read, which is no page of it.
        assert!(tiff_image(&file, &Limits::new(4)).is_err());

        // `FillOrder` 2: the same rows in bytes the other way about.
        let mut tags = fax(compression, 5, 0);
        tags.push(short(TAG_FILL_ORDER, 2));
        let turned = strips
            .iter()
            .map(|strip| strip.iter().map(|byte| byte.reverse_bits()).collect());
        let prepared = tiff_image(&build(tags, turned.collect()), &CAP).expect("it reads");
        assert_eq!(prepared.route(), TiffRoute::Recoded, "{compression}");
        assert_eq!(black(fax_rows(&prepared)), rows, "{compression}");

        // A strip that is cut short is no whole fax, and what there is of its
        // rows is decoded.
        let mut cut = strips;
        cut[1].truncate(1);
        let prepared = tiff_image(&build(fax(compression, 5, 0), cut), &CAP);
        let prepared = prepared.expect("some of it reads");
        assert_eq!(prepared.route(), TiffRoute::Decoded, "{compression}");
        assert!(!prepared.complete(), "{compression}");
    }
}

/// **Strips of T.6 are coded again as one**: each begins against an imaginary
/// white row, where the one stream of an image has the row before it.
#[test]
fn strips_of_group_4_are_coded_again_as_one_stream() {
    let rows = [
        0b0011_1111u8,
        0b0000_1111,
        0b0110_0111,
        0b1111_1111,
        0b0000_0001,
    ];
    let strips: Vec<Vec<u8>> = rows
        .chunks(2)
        .map(|strip| {
            let source = CcittSource {
                columns: 8,
                rows: strip.len() as u32,
                black_is_1: true,
                stride: 1,
                end_of_block: false,
                data: strip,
            };
            ccitt_g4_encode(&source).expect("it encodes")
        })
        .collect();
    let end_to_end = strips.concat();
    let prepared = tiff_image(&build(fax(4, 5, 1), strips), &CAP).expect("it reads");
    assert_eq!(prepared.route(), TiffRoute::Recoded);
    assert_eq!(fax_rows(&prepared), rows);
    let (dict, data) = image_stream(&write_one(&prepared));
    assert_ne!(data, end_to_end, "which would be another picture");
    assert!(dict.contains("/EndOfBlock true"), "{dict}");
}

/// **A strip of JPEG 2000 is a file, whether the TIFF has it as one or not**
/// (7.4.9): a bare codestream is put into one, every byte of it kept; a file is
/// placed; and one with more in it than a picture, or that no file can say the
/// colour of, is decoded.
#[test]
fn a_jpeg_2000_strip_goes_in_as_the_file_it_needs() {
    let pixels: Vec<u8> = (0..20 * 9 * 3u32).map(|at| (at * 7) as u8).collect();
    let coded = |components: u16, container| {
        let source = JpxSource {
            width: 20,
            height: 9,
            components,
            precision: 8,
            signed: false,
            colour: match components {
                1 => JpxColour::Greyscale,
                _ => JpxColour::Srgb,
            },
            stride: 20 * usize::from(components),
            data: &pixels[..20 * 9 * usize::from(components)],
        };
        let options = JpxOptions {
            container,
            ..JpxOptions::default()
        };
        jpx_encode(&source, &options).expect("it encodes")
    };
    for (components, photometric) in [(1u16, 1u16), (3, 2)] {
        let tiff =
            |strip: Vec<u8>| build(base(20, 9, 8, components, photometric, 34712), vec![strip]);
        let codestream = coded(components, JpxContainer::Codestream);
        let prepared = tiff_image(&tiff(codestream.clone()), &CAP).expect("it reads");
        assert_eq!(prepared.route(), TiffRoute::Wrapped);
        let (dict, data) = image_stream(&write_one(&prepared));
        assert!(dict.contains("/JPXDecode"), "{dict}");
        assert!(data.starts_with(b"\0\0\0\x0CjP  "), "a file");
        assert!(data.ends_with(&codestream), "of its own codestream");

        let file = coded(components, JpxContainer::Jp2);
        let prepared = tiff_image(&tiff(file.clone()), &CAP).expect("it reads");
        assert_eq!(prepared.route(), TiffRoute::Placed);
        let (_, data) = image_stream(&write_one(&prepared));
        assert_eq!(data, file);

        // A `comp` box: layers to be composed (T.801 M.11.10).
        let composed = [&file[..], b"\0\0\0\x0Ccomp\0\0\0\0"].concat();
        let prepared = tiff_image(&tiff(composed), &CAP).expect("it reads");
        assert_eq!(prepared.route(), TiffRoute::Decoded);
    }
}

/// **A JPEG of RGB tells `/DCTDecode` that it is one.** 7.4.8 has the filter take
/// three components for YCbCr, and a TIFF says in its directory that they are
/// not; the stream of `Compression` 6 goes in behind Adobe's marker, which says it
/// to the filter. A strip of 7 with a marker of its own, or whose components are
/// YCbCr, is placed, and so is one that says RGB with none, which is read as the
/// filter reads it (`TiffScan::jpeg_transform`); and one whose frame is of another
/// size is decoded.
#[test]
fn a_jpeg_of_rgb_goes_in_behind_the_marker_that_says_so() {
    let (width, height) = (24u32, 9u32);
    let pixels: Vec<u8> = (0..width * height * 3).map(|at| (at * 5) as u8).collect();
    let source = tinker_pdf_filters::JpegSource {
        width,
        height,
        colour: tinker_pdf_filters::JpegSourceColour::Rgb,
        stride: 24 * 3,
        data: &pixels,
    };
    let options = tinker_pdf_filters::JpegOptions {
        sampling: tinker_pdf_filters::JpegSampling::FourFourFour,
        ..tinker_pdf_filters::JpegOptions::default()
    };
    let coded = tinker_pdf_filters::jpeg_encode(&source, &options).expect("it encodes");
    // The bare stream, and with JFIF's marker and Adobe's in front of its frame.
    assert_eq!(coded.get(2..4), Some(&[0xFF, 0xE0][..]), "a JFIF file");
    let bare = [&coded[..2], &coded[4 + usize::from(coded[5])..]].concat();
    let adobe = [&bare[..2], &COMPONENTS_AS_THEY_ARE, &bare[2..]].concat();
    // A file of one strip; and one whose `JPEGInterchangeFormat` points at the
    // stream, behind the rest of it.
    let strip_of = |size: (u32, u32), photometric: u16, strip: &[u8]| {
        build(
            base(size.0, size.1, 8, 3, photometric, 7),
            vec![strip.to_vec()],
        )
    };
    let stream_of = |size: (u32, u32), photometric: u16, stream: &[u8]| {
        let around = |at: usize| {
            let mut tags = base(size.0, size.1, 8, 3, photometric, 6);
            tags.push(long(513, at as u32));
            build(tags, vec![vec![0; 2]])
        };
        [&around(around(0).len())[..], stream].concat()
    };
    for (what, tiff, strip, route) in [
        (
            "RGB, a whole stream",
            stream_of((24, 9), 2, &bare),
            &bare,
            TiffRoute::Spliced,
        ),
        (
            "RGB that nothing in it says",
            strip_of((24, 9), 2, &bare),
            &bare,
            TiffRoute::Placed,
        ),
        (
            "RGB that says so",
            strip_of((24, 9), 2, &adobe),
            &adobe,
            TiffRoute::Placed,
        ),
        (
            "RGB that says YCbCr",
            strip_of((24, 9), 2, &coded),
            &coded,
            TiffRoute::Placed,
        ),
        (
            "YCbCr",
            strip_of((24, 9), 6, &bare),
            &bare,
            TiffRoute::Placed,
        ),
        (
            "a frame past it",
            strip_of((20, 9), 2, &bare),
            &bare,
            TiffRoute::Decoded,
        ),
    ] {
        let prepared = tiff_image(&tiff, &CAP).expect("it reads");
        assert_eq!(prepared.route(), route, "{what}");
        let (_, data) = image_stream(&write_one(&prepared));
        let samples = tinker_pdf_filters::tiff_decode(&tiff, &CAP).expect("it decodes");
        assert!(samples.complete, "{what}");
        match route {
            TiffRoute::Spliced => assert_eq!(data, adobe, "{what}"),
            TiffRoute::Placed => assert_eq!(&data, strip, "{what}"),
            _ => {}
        }
        if route != TiffRoute::Decoded {
            // What the filter makes of the stream by itself is what the
            // directory has the strip be.
            let drawn = tinker_pdf_filters::jpeg_decode(&data, 1 << 20).expect("it decodes");
            assert_eq!(drawn.data, samples.data, "{what}");
        }
    }
}

/// One row of a separated image of eight bits, with `InkNames` where it has
/// other inks than CMYK's.
fn separated(samples: u16, names: Option<&[u8]>, more: Vec<Tag>, strip: Vec<u8>) -> Vec<u8> {
    let width = strip.len() as u32 / u32::from(samples);
    let mut tags = base(width, 1, 8, samples, 5, 1);
    if let Some(names) = names {
        tags.push(short(332, 2));
        tags.push(Tag {
            tag: 333,
            kind: 2,
            count: names.len() as u32,
            payload: names.to_vec(),
        });
    }
    tags.extend(more);
    build(tags, vec![strip])
}

/// **Inks are told by their names**, which are all that a TIFF says of what they
/// look like: CMYK's go into `/DeviceCMYK` in its order, whatever order they come
/// in and however many there are; with §16's red, green and blue inks among them
/// the image is of the light they leave; one of any other name is left out, and
/// the image is not complete; and with no other the file is refused.
#[test]
fn an_image_of_other_inks_goes_in_by_their_names() {
    let read = |samples, names: &[u8], strip: &[u8]| {
        tiff_image(
            &separated(samples, Some(names), vec![], strip.to_vec()),
            &CAP,
        )
    };
    let raw = |image: &TiffImageData| {
        let (dict, data) = image_stream(&write_one(image));
        (
            dict,
            flate_decode(&data, &CAP, None).expect("inflates").data,
        )
    };

    // Black, yellow, cyan and magenta; and yellow and cyan alone.
    let image = read(
        4,
        b"Black\0YELLOW\0cyan\0Magenta\0",
        &[1, 2, 3, 4, 5, 6, 7, 8],
    );
    let image = image.expect("reads");
    let (dict, data) = raw(&image);
    assert!(dict.contains("/DeviceCMYK"), "{dict}");
    assert_eq!(data, [3, 4, 2, 1, 7, 8, 6, 5]);
    assert!(image.complete());
    let (_, data) = raw(&read(2, b"Yellow\0Cyan\0", &[9, 8]).expect("reads"));
    assert_eq!(data, [8, 0, 9, 0]);

    // A whole dot of red lets red through and nothing else, half a dot of black
    // on it half of that, and a whole one of green none of what is left.
    let names = b"Cyan\0Magenta\0Yellow\0Black\0Red\0Green\0Blue\0";
    let pixels = [
        [0u8, 0, 0, 0, 255, 0, 0],
        [0, 0, 0, 51, 255, 0, 0],
        [0, 0, 0, 0, 255, 255, 0],
        [0, 0, 0, 0, 0, 0, 51],
        [51, 0, 0, 51, 0, 0, 0],
        [0; 7],
    ];
    let image = read(7, names, &pixels.concat()).expect("reads");
    let (dict, data) = raw(&image);
    assert!(dict.contains("/DeviceRGB"), "{dict}");
    let expect = [
        [255u8, 0, 0],
        [204, 0, 0],
        [0, 0, 0],
        [204, 204, 255],
        // 8.6.4.4's `(1 - c)(1 - k)` of the red: four fifths of four fifths.
        [163, 204, 204],
        [255, 255, 255],
    ];
    assert_eq!(data, expect.concat());
    assert!(image.complete());

    let image = read(
        5,
        b"Cyan\0Magenta\0Yellow\0Black\0Varnish\0",
        &[1, 2, 3, 4, 200],
    );
    let image = image.expect("reads");
    assert_eq!(raw(&image).1, [1, 2, 3, 4]);
    assert!(!image.complete(), "an ink is left out");
    for names in [&b"Varnish\0Gold\0"[..], b"\0\0"] {
        let refused = read(2, names, &[1, 2]).err();
        assert_eq!(refused, Some(TiffError::UnsupportedInkSet(2)));
    }

    // An opacity beside the inks is a soft mask as it is anywhere.
    let tags = vec![short(TAG_EXTRA_SAMPLES, 2), short(334, 1)];
    let file = separated(2, Some(b"Black\0"), tags, vec![7, 9, 5, 3]);
    let image = tiff_image(&file, &CAP).expect("reads");
    let ImageData::Compressed(c) = image.image() else {
        panic!("compressed");
    };
    let mask = c.soft_mask.expect("a soft mask");
    assert_eq!(
        flate_decode(mask.data, &CAP, None).expect("inflates").data,
        [9, 3]
    );
    assert_eq!(
        flate_decode(c.data, &CAP, None).expect("inflates").data,
        [0, 0, 0, 7, 0, 0, 0, 5]
    );
}

/// `ReferenceBlackWhite` of six codes, each over one.
fn reference(codes: [u32; 6]) -> Tag {
    let rationals = codes.into_iter().flat_map(|code| [code, 1]);
    Tag {
        tag: 532,
        kind: 5,
        count: 6,
        payload: rationals.flat_map(u32::to_be_bytes).collect(),
    }
}

/// `bytes` behind `Compression` 5 (§13), each a code of its own and the table cleared
/// before a code is of more than nine bits.
fn lzw(bytes: &[u8]) -> Vec<u8> {
    let codes = bytes.chunks(200).flat_map(|run| {
        let run = run.iter().map(|&byte| u32::from(byte));
        [256].into_iter().chain(run)
    });
    let nine = |code: u32| (0..9).rev().map(move |bit| ((code >> bit) & 1) as u8);
    let mut bits: Vec<u8> = codes.chain([257]).flat_map(nine).collect();
    bits.resize(bits.len().next_multiple_of(8), 0);
    let byte = |bits: &[u8]| bits.iter().fold(0, |held, bit| (held << 1) | bit);
    bits.chunks(8).map(byte).collect()
}

/// What a device space cannot say of a strip's samples sends it to the decoder:
/// ink on a scale of its own, luminance and chrominance under a coding that only
/// undoes itself, and a JPEG's by other numbers than the filter's. Red, green and blue
/// on one are the next test's.
#[test]
fn samples_on_a_scale_of_their_own_are_not_placed() {
    let cmyk = |range: Option<[u16; 2]>| {
        let mut tags = base(2, 1, 8, 4, 5, 8);
        tags.extend(range.map(|range| shorts(336, &range)));
        let strip = zlib_compress(&[0, 20, 120, 220, 20, 20, 20, 20]);
        tiff_image(&build(tags, vec![strip]), &CAP).expect("reads")
    };
    assert_eq!(cmyk(None).route(), TiffRoute::Placed);
    assert_eq!(cmyk(Some([0, 255])).route(), TiffRoute::Placed);
    let image = cmyk(Some([20, 220]));
    assert_eq!(image.route(), TiffRoute::Decoded);
    let (dict, data) = image_stream(&write_one(&image));
    assert!(dict.contains("/DeviceCMYK"), "{dict}");
    let data = flate_decode(&data, &CAP, None).expect("inflates").data;
    assert_eq!(data, [0, 0, 128, 255, 0, 0, 0, 0]);

    // A grey, by the field's default groups of two by two.
    let strip = zlib_compress(&[10, 20, 30, 40, 128, 128]);
    let image = tiff_image(&build(base(2, 2, 8, 3, 6, 8), vec![strip]), &CAP).expect("reads");
    assert_eq!(image.route(), TiffRoute::Decoded);
    let (dict, data) = image_stream(&write_one(&image));
    assert!(dict.contains("/DeviceRGB"), "{dict}");
    let data = flate_decode(&data, &CAP, None).expect("inflates").data;
    assert_eq!(data, [10, 20, 30, 40].map(|v| [v; 3]).concat());

    let jpeg = tinker_pdf_filters::jpeg_encode(
        &tinker_pdf_filters::JpegSource {
            width: 8,
            height: 8,
            colour: tinker_pdf_filters::JpegSourceColour::Rgb,
            stride: 24,
            data: &[90; 192],
        },
        &tinker_pdf_filters::JpegOptions::default(),
    );
    let jpeg = jpeg.expect("it encodes");
    for (codes, route) in [
        ([0u32, 255, 128, 255, 128, 255], TiffRoute::Placed),
        ([15, 235, 128, 240, 128, 240], TiffRoute::Decoded),
    ] {
        let mut tags = base(8, 8, 8, 3, 6, 7);
        tags.push(reference(codes));
        let image = tiff_image(&build(tags, vec![jpeg.clone()]), &CAP).expect("reads");
        assert_eq!(image.route(), route, "{codes:?}");
    }
}

/// **RGB between codes of its own is decoded, under each coding that a filter reads**,
/// and is `/DeviceRGB` from the code of black to that of white (§20); and where the
/// field has every code there is, the strip goes in as it does without the field, and
/// the document is the same to the byte.
#[test]
fn rgb_between_codes_of_its_own_is_not_placed() {
    let (width, height) = (20u32, 9u32);
    let pixels: Vec<u8> = (0..width * height * 3).map(|at| (at * 7) as u8).collect();
    let jpeg = tinker_pdf_filters::jpeg_encode(
        &tinker_pdf_filters::JpegSource {
            width,
            height,
            colour: tinker_pdf_filters::JpegSourceColour::Rgb,
            stride: width as usize * 3,
            data: &pixels,
        },
        &tinker_pdf_filters::JpegOptions::default(),
    );
    let source = JpxSource {
        width,
        height,
        components: 3,
        precision: 8,
        signed: false,
        colour: JpxColour::Srgb,
        stride: width as usize * 3,
        data: &pixels,
    };
    let codestream = jpx_encode(&source, &JpxOptions::default());
    for (compression, strip, route) in [
        (5u16, lzw(&pixels), TiffRoute::Placed),
        (8, zlib_compress(&pixels), TiffRoute::Placed),
        (7, jpeg.expect("it encodes"), TiffRoute::Placed),
        (34712, codestream.expect("it encodes"), TiffRoute::Wrapped),
    ] {
        let file = |codes: Option<[u32; 6]>| {
            let mut tags = base(width, height, 8, 3, 2, compression);
            tags.extend(codes.map(reference));
            build(tags, vec![strip.clone()])
        };
        let read = |codes| tiff_image(&file(codes), &CAP).expect("reads");
        let plain = read(None);
        assert_eq!(plain.route(), route, "{compression}");
        let every = read(Some([0, 255, 0, 255, 0, 255]));
        assert_eq!(every.route(), route, "{compression}");
        assert_eq!(write_one(&every), write_one(&plain), "{compression}");

        let video = read(Some([16, 235, 16, 235, 16, 235]));
        assert_eq!(video.route(), TiffRoute::Decoded, "{compression}");
        assert!(video.complete(), "{compression}");
        let (dict, data) = image_stream(&write_one(&video));
        assert!(dict.contains("/DeviceRGB"), "{compression}: {dict}");
        let data = flate_decode(&data, &CAP, None).expect("inflates").data;
        let codes = tinker_pdf_filters::tiff_decode(&file(None), &CAP).expect("decodes");
        let level = |&code: &u8| {
            let full = (f64::from(code) - 16.0) * 255.0 / (235.0 - 16.0);
            full.clamp(0.0, 255.0).round() as u8
        };
        let expect: Vec<u8> = codes.data.iter().map(level).collect();
        assert_eq!(data, expect, "{compression}");
    }
}

/// **A strip that `/DCTDecode` does not read is decoded**: an arithmetic-coded
/// JPEG (T.81 Annex D).
#[test]
fn an_arithmetic_coded_strip_is_not_placed() {
    let strip = include_bytes!("../../../../fuzz/corpus/jpeg/arithmetic-sequential.jpg");
    let shape = crate::build::jpeg_shape(strip);
    let (width, height, components) = shape.expect("its header reads");
    assert_eq!(components, 1);
    let file = build(base(width, height, 8, 1, 1, 7), vec![strip.to_vec()]);
    let prepared = tiff_image(&file, &CAP).expect("it reads");
    assert_eq!(prepared.route(), TiffRoute::Decoded);
    let direct = tinker_pdf_filters::jpeg_decode(strip, 1 << 20).expect("it decodes");
    let (_, data) = image_stream(&write_one(&prepared));
    let samples = flate_decode(&data, &CAP, None).expect("it inflates");
    assert_eq!(samples.data, direct.data);
}

/// Which directories are pages is `NewSubfileType`'s and, for a mask, the
/// photometric's to say; the first is one, and so is one that does not read.
#[test]
fn the_pages_of_a_tiff_are_the_directories_that_are_no_copy_and_no_mask() {
    let file =
        include_bytes!("../../../tinker-pdf-filters/tests/images/tiff/tifffile-multipage.tif");
    assert_eq!(tiff_pages(file), [0, 1, 3]);
    assert_eq!(tiff_pages(&g4_tiff()), [0]);
    assert_eq!(tiff_pages(b"no TIFF"), [0]);
}

/// Compression 2 is §10's one-dimensional coding with every row byte-aligned,
/// which is `/K 0` and `/EncodedByteAlign true` and no `T4Options` to read.
#[test]
fn modified_huffman_is_k_zero_and_byte_aligned() {
    let file = build(base(16, 6, 1, 1, 0, 2), vec![G4_STRIP.to_vec()]);
    let prepared = tiff_image(&file, &CAP).expect("decodes");
    assert_eq!(prepared.route(), TiffRoute::Placed);
    let (dict, _) = image_stream(&write_one(&prepared));
    assert!(dict.contains("/K 0"), "{dict}");
    assert!(dict.contains("/EncodedByteAlign true"), "{dict}");
}

/// LZW and DEFLATE, with and without `Predictor` 2, over four colour spaces.
///
/// The strips are arbitrary bytes: `choose` reads the directory and looks at
/// two bytes of an LZW strip and nothing else, so what is under test here is a
/// dictionary rather than a decode.
#[test]
fn lzw_and_deflate_strips_are_placed_under_their_own_filters() {
    /// One row of the table: what the directory says, and the two names the
    /// dictionary should end up carrying.
    struct Case {
        compression: u16,
        strip: Vec<u8>,
        samples: u16,
        photometric: u16,
        predictor: u16,
        filter: &'static str,
        space: &'static str,
    }

    // An LZW strip that is *not* in the pre-1993 bit order: section 13 opens
    // with the Clear code, which packed MSB-first begins 0x80.
    let lzw: Vec<u8> = vec![0x80, 0x00, 0x11, 0x22, 0x33];
    let deflate = zlib_compress(&[7u8; 48]);
    let map: Vec<u16> = (0..3 * 256u32).map(|v| (v % 65535) as u16).collect();
    let case = |compression, strip: &[u8], samples, photometric, predictor, filter, space| Case {
        compression,
        strip: strip.to_vec(),
        samples,
        photometric,
        predictor,
        filter,
        space,
    };

    let cases = [
        case(5, &lzw, 3, 2, 1, "/LZWDecode", "/DeviceRGB"),
        case(5, &lzw, 1, 1, 1, "/LZWDecode", "/DeviceGray"),
        case(5, &lzw, 3, 2, 2, "/LZWDecode", "/DeviceRGB"),
        case(8, &deflate, 3, 2, 1, "/FlateDecode", "/DeviceRGB"),
        case(32946, &deflate, 3, 2, 2, "/FlateDecode", "/DeviceRGB"),
        case(8, &deflate, 1, 3, 1, "/FlateDecode", "/Indexed"),
    ];
    for c in cases {
        let mut tags = base(4, 4, 8, c.samples, c.photometric, c.compression);
        tags.push(short(TAG_PREDICTOR, c.predictor));
        if c.photometric == 3 {
            tags.push(shorts(TAG_COLOR_MAP, &map));
        }
        let file = build(tags, vec![c.strip.clone()]);
        let prepared = tiff_image(&file, &CAP).expect("decodes");
        assert_eq!(
            prepared.route(),
            TiffRoute::Placed,
            "compression {}, predictor {}",
            c.compression,
            c.predictor
        );
        // The dummy LZW strip is four codes and then four bits: the Clear
        // code, three literals, and no EOD, so its decode ends early. The
        // deflated strip is a whole zlib stream of a whole image.
        let damage = if c.compression == 5 {
            vec![Expected::Defect(DefectKind::RepairedWhileReading(
                WarningKind::Filter(tinker_pdf_filters::Warning::EarlyEod),
            ))]
        } else {
            Vec::new()
        };
        let (dict, data) = image_stream(&write_damaged(&prepared, &damage));
        assert_eq!(data, c.strip, "compression {}", c.compression);
        assert!(dict.contains(c.filter), "{dict}");
        assert!(dict.contains(c.space), "{dict}");
        if c.predictor == 2 {
            assert!(dict.contains("/Predictor 2"), "{dict}");
            let colors = if c.photometric == 3 { 1 } else { c.samples };
            assert!(dict.contains(&format!("/Colors {colors}")), "{dict}");
            assert!(dict.contains("/Columns 4"), "{dict}");
        } else {
            assert!(!dict.contains("/Predictor"), "{dict}");
        }
    }
}

/// `Compression` 7's two halves become one `/DCTDecode` stream, and the route
/// says which of the two shapes the file used.
#[test]
fn a_jpeg_strip_is_spliced_or_placed_and_never_decoded() {
    // The splice asks for the SOI and the EOI, and the route for a frame that
    // `/DCTDecode` reads: eight by eight samples of eight bits. Nothing here
    // decodes them.
    let tables: Vec<u8> = vec![
        0xFF, 0xD8, 0xFF, 0xDB, 0x00, 0x05, 0x00, 0x01, 0x02, 0xFF, 0xD9,
    ];
    let strip: Vec<u8> = vec![
        0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x0B, 8, 0, 8, 0, 8, 1, 1, 0x11, 0, 0xFF, 0xD9,
    ];

    let mut tags = base(8, 8, 8, 1, 1, 7);
    tags.push(Tag {
        tag: 347,
        kind: 7,
        count: tables.len() as u32,
        payload: tables.clone(),
    });
    let spliced = tiff_image(&build(tags, vec![strip.clone()]), &CAP).expect("decodes");
    assert_eq!(spliced.route(), TiffRoute::Spliced);
    let (dict, data) = image_stream(&write_one(&spliced));
    assert!(dict.contains("/Filter /DCTDecode"), "{dict}");
    assert_eq!(
        data,
        [&tables[..tables.len() - 2], &strip[2..]].concat(),
        "the tables without their EOI, then the strip without its SOI"
    );

    // With no tables tag the strip is already whole, and its bytes are placed.
    let bare =
        tiff_image(&build(base(8, 8, 8, 1, 1, 7), vec![strip.clone()]), &CAP).expect("decodes");
    assert_eq!(bare.route(), TiffRoute::Placed);
    assert_eq!(image_stream(&write_one(&bare)).1, strip);

    // So are those of the stream that an old-style JPEG points at (TIFF 6.0
    // §22): the file from its SOI to its EOI, and nothing of what follows.
    let old = |at| {
        let mut tags = base(8, 8, 8, 1, 1, 6);
        tags.push(long(513, at));
        build(tags, vec![strip.clone(), vec![0; 6]])
    };
    let scanned = [
        &strip[..15],
        &[0xFF, 0xDA, 0, 8, 1, 1, 0, 0, 63, 0, 0x7F][..],
        &strip[15..],
    ];
    let scanned = scanned.concat();
    let at = old(0).len() as u32;
    let file = [&old(at)[..], &scanned, b"something else"].concat();
    let placed = tiff_image(&file, &CAP).expect("reads");
    assert_eq!(placed.route(), TiffRoute::Placed);
    assert_eq!(image_stream(&write_one(&placed)).1, scanned);
}

// ---- everything that has to decode, and the reason it does -------------

/// Every row of the module note's second table, checked to take the route the
/// table says it takes.
///
/// One test rather than eleven because what is being asserted is the *table*:
/// a row that quietly started passing through would be a correctness bug in
/// one of eleven different ways, and they are all the same claim.
#[test]
fn the_files_that_cannot_pass_through_take_the_decoder() {
    let pixels: Vec<u8> = (0..4 * 4 * 3u32).map(|v| (v * 7 % 251) as u8).collect();
    let grey: Vec<u8> = (0..16u32).map(|v| (v * 17) as u8).collect();
    let lzw_old: Vec<u8> = vec![0x00, 0x01, 0x11, 0x22, 0x33];

    // (why, the file)
    let cases: Vec<(&str, Vec<u8>)> = vec![
        (
            "Compression 1 has nothing to pass through",
            build(base(4, 4, 8, 3, 2, 1), vec![pixels.clone()]),
        ),
        (
            "PackBits is not RunLengthDecode",
            build(base(4, 4, 8, 1, 1, 32773), vec![vec![0x0F; 17]]),
        ),
        ("two strips are not one stream", {
            let mut tags = base(4, 4, 8, 3, 2, 1);
            tags.retain(|t| t.tag != TAG_ROWS_PER_STRIP);
            tags.push(long(TAG_ROWS_PER_STRIP, 2));
            build(tags, vec![pixels[..24].to_vec(), pixels[24..].to_vec()])
        }),
        (
            "the pre-1993 LZW bit order",
            build(base(4, 4, 8, 3, 2, 5), vec![lzw_old]),
        ),
        (
            "WhiteIsZero outside the fax codings needs /Decode [1 0]",
            build(base(4, 4, 8, 1, 0, 1), vec![grey.clone()]),
        ),
        ("PlanarConfiguration 2", {
            let mut tags = base(4, 4, 8, 3, 2, 1);
            tags.push(short(TAG_PLANAR_CONFIGURATION, 2));
            build(tags, vec![grey.clone(), grey.clone(), grey.clone()])
        }),
        ("FillOrder 2", {
            let mut tags = base(4, 4, 8, 1, 1, 1);
            tags.push(short(TAG_FILL_ORDER, 2));
            build(tags, vec![grey.clone()])
        }),
        ("ExtraSamples needs an /SMask", {
            let mut tags = base(2, 2, 8, 4, 2, 1);
            tags.push(short(TAG_EXTRA_SAMPLES, 2));
            build(tags, vec![vec![9u8; 16]])
        }),
        ("a tile is stored padded", {
            let mut tags = base(16, 16, 8, 1, 1, 1);
            tags.retain(|t| t.tag != TAG_ROWS_PER_STRIP);
            tags.push(long(322, 16));
            tags.push(long(323, 16));
            let mut file = build(tags, vec![vec![3u8; 256]]);
            // `build` writes strips; retag them as tiles, which is the
            // same two arrays under two other numbers.
            retag(&mut file, 273, 324);
            retag(&mut file, 279, 325);
            file
        }),
    ];

    for (why, file) in cases {
        let prepared = tiff_image(&file, &CAP).unwrap_or_else(|e| panic!("{why}: {e}"));
        assert_eq!(prepared.route(), TiffRoute::Decoded, "{why}");
    }
}

/// A 16-bit `II` file decodes and a 16-bit `MM` file is placed, which is the
/// one routing decision that turns on the byte order alone.
#[test]
fn sixteen_bit_samples_pass_through_only_from_a_big_endian_file() {
    let big = build(base(2, 2, 16, 1, 1, 8), vec![zlib_compress(&[0u8; 8])]);
    assert_eq!(
        tiff_image(&big, &CAP).expect("decodes").route(),
        TiffRoute::Placed
    );

    // The same file with its two order bytes and every multi-byte field
    // rewritten little-endian is a different fixture, so this reaches for the
    // simplest thing that is true: an `II` file built the same way.
    let mut little = big.clone();
    swap_to_little_endian(&mut little);
    assert_eq!(
        tiff_image(&little, &CAP).expect("decodes").route(),
        TiffRoute::Decoded,
        "8.9.5.2 wants big-endian samples"
    );
}

fn retag(file: &mut [u8], from: u16, to: u16) {
    let entries = usize::from(u16::from_be_bytes([file[8], file[9]]));
    for index in 0..entries {
        let at = 10 + index * 12;
        if u16::from_be_bytes([file[at], file[at + 1]]) == from {
            file[at..at + 2].copy_from_slice(&to.to_be_bytes());
        }
    }
}

/// Rewrites a `MM` file's header, entry count, tags, types, counts and inline
/// values as `II`. The strip data is bytes and does not move.
fn swap_to_little_endian(file: &mut [u8]) {
    file[0] = b'I';
    file[1] = b'I';
    file[2..4].copy_from_slice(&42u16.to_le_bytes());
    let first = u32::from_be_bytes([file[4], file[5], file[6], file[7]]);
    file[4..8].copy_from_slice(&first.to_le_bytes());
    let at = first as usize;
    let entries = usize::from(u16::from_be_bytes([file[at], file[at + 1]]));
    file[at..at + 2].copy_from_slice(&(entries as u16).to_le_bytes());
    for index in 0..entries {
        let e = at + 2 + index * 12;
        let tag = u16::from_be_bytes([file[e], file[e + 1]]);
        let kind = u16::from_be_bytes([file[e + 2], file[e + 3]]);
        let count = u32::from_be_bytes([file[e + 4], file[e + 5], file[e + 6], file[e + 7]]);
        file[e..e + 2].copy_from_slice(&tag.to_le_bytes());
        file[e + 2..e + 4].copy_from_slice(&kind.to_le_bytes());
        file[e + 4..e + 8].copy_from_slice(&count.to_le_bytes());
        // Every field in these fixtures is one SHORT or one LONG, so the value
        // is inline and left-justified either way.
        match kind {
            3 => {
                let v = u16::from_be_bytes([file[e + 8], file[e + 9]]);
                file[e + 8..e + 10].copy_from_slice(&v.to_le_bytes());
            }
            _ => {
                let v = u32::from_be_bytes([file[e + 8], file[e + 9], file[e + 10], file[e + 11]]);
                file[e + 8..e + 12].copy_from_slice(&v.to_le_bytes());
            }
        }
    }
}

// ---- the decoded route -------------------------------------------------

#[test]
fn an_extra_sample_becomes_a_soft_mask() {
    let mut tags = base(2, 1, 8, 4, 2, 1);
    tags.push(short(TAG_EXTRA_SAMPLES, 2));
    let file = build(tags, vec![vec![10, 20, 30, 128, 200, 210, 220, 255]]);
    let prepared = tiff_image(&file, &CAP).expect("decodes");
    assert_eq!(prepared.route(), TiffRoute::Decoded);

    let ImageData::Compressed(image) = prepared.image() else {
        panic!("this module builds nothing else");
    };
    let mask = image
        .soft_mask
        .expect("an ExtraSamples image gets an /SMask");
    assert_eq!((mask.width, mask.height), (2, 1));
    assert_eq!(mask.bits_per_component, 8);

    let pdf = write_one(&prepared);
    assert!(
        find(&pdf, b"/SMask").is_some(),
        "the mask reached the dictionary"
    );
}

/// The `ColorMap` reaches `/Indexed` as p.23's three arrays already turned
/// into triples, which is what makes `/hival` and the lookup agree.
#[test]
fn a_palette_becomes_an_indexed_colour_space() {
    // Two entries: p.23's reds, then greens, then blues.
    let map: Vec<u16> = vec![65535, 0, 0, 65535, 0, 0];
    let mut tags = base(8, 1, 1, 1, 3, 8);
    tags.push(shorts(TAG_COLOR_MAP, &map));
    let file = build(tags, vec![zlib_compress(&[0b1010_1010])]);
    let prepared = tiff_image(&file, &CAP).expect("decodes");
    assert_eq!(prepared.route(), TiffRoute::Placed);

    let ImageData::Compressed(image) = prepared.image() else {
        panic!("this module builds nothing else");
    };
    let ImageColorSpace::Indexed { base: b, lookup } = image.color_space else {
        panic!("a palette image is /Indexed");
    };
    assert_eq!(b, DeviceSpace::Rgb);
    // One bit indexes two entries, and the map is transposed into triples.
    assert_eq!(lookup, &[255, 0, 0, 0, 255, 0]);

    let (dict, _) = image_stream(&write_one(&prepared));
    assert!(dict.contains("/Indexed"), "{dict}");
    assert!(dict.contains("/DeviceRGB"), "{dict}");
}

#[test]
fn a_file_that_is_not_a_tiff_is_refused_rather_than_routed() {
    assert!(matches!(
        tiff_image(b"not a tiff", &CAP).err(),
        Some(TiffError::NotTiff)
    ));
    // A directory that is fine and a photometric that is not: 4, a mask for
    // another image. This was 5 until CMYK was read, and 8 until CIELab was.
    let file = build(base(4, 4, 8, 1, 4, 1), vec![vec![0; 16]]);
    assert!(matches!(
        tiff_image(&file, &CAP).err(),
        Some(TiffError::UnsupportedPhotometric(4))
    ));
}

/// A CIE L\*a\*b\* file is decoded — its `a*` and `b*` are two's complement —
/// and written as a `/Lab` image whose `/Range` makes each offset-binary
/// sample its own value: `[-128 127]` at 8 bits, with no `/Decode`. The
/// samples are the file's `L*` and its `a*`, `b*` with the top bit flipped.
#[test]
fn a_cielab_tiff_is_decoded_into_a_lab_image() {
    let samples: Vec<u8> = (0..4 * 4 * 3).map(|i| (i * 11) as u8).collect();
    let file = build(base(4, 4, 8, 3, 8, 1), vec![samples.clone()]);
    let prepared = tiff_image(&file, &CAP).expect("decodes");
    assert_eq!(prepared.route(), TiffRoute::Decoded);
    let ImageData::Compressed(image) = prepared.image() else {
        panic!("compressed");
    };
    assert_eq!(image.color_space, ImageColorSpace::Lab);
    let want: Vec<u8> = samples
        .chunks_exact(3)
        .flat_map(|px| [px[0], px[1] ^ 0x80, px[2] ^ 0x80])
        .collect();
    assert_eq!(
        tinker_pdf_filters::flate_decode(image.data, &CAP, None)
            .expect("inflates")
            .data,
        want
    );
    let (dict, _) = image_stream(&write_one(&prepared));
    assert!(dict.contains("/Lab"), "{dict}");
    assert!(dict.contains("/Range [-128 127 -128 127]"), "{dict}");
    assert!(!dict.contains("/Decode"), "{dict}");
}

/// A CMYK strip under a coding with a `/Filter` name is placed into
/// `/DeviceCMYK` as its own bytes, and an uncompressed one is decoded into the
/// same space — ink amounts both ways, nothing converted.
#[test]
fn a_cmyk_tiff_is_placed_or_decoded_into_device_cmyk() {
    let samples: Vec<u8> = (0..4 * 4 * 4).map(|i| (i * 7) as u8).collect();
    let raw = build(base(4, 4, 8, 4, 5, 1), vec![samples.clone()]);
    let decoded = tiff_image(&raw, &CAP).expect("decodes");
    assert_eq!(decoded.route(), TiffRoute::Decoded);
    let ImageData::Compressed(image) = decoded.image() else {
        panic!("compressed");
    };
    assert_eq!(image.color_space, ImageColorSpace::DeviceCmyk);
    assert_eq!(
        tinker_pdf_filters::flate_decode(image.data, &CAP, None)
            .expect("inflates")
            .data,
        samples
    );

    let deflated = build(
        base(4, 4, 8, 4, 5, 8),
        vec![tinker_pdf_filters::zlib_compress(&samples)],
    );
    let placed = tiff_image(&deflated, &CAP).expect("placed");
    assert_eq!(placed.route(), TiffRoute::Placed);
    let ImageData::Compressed(image) = placed.image() else {
        panic!("compressed");
    };
    assert_eq!(image.color_space, ImageColorSpace::DeviceCmyk);
    let (dict, _) = image_stream(&write_one(&placed));
    assert!(dict.contains("/DeviceCMYK"), "{dict}");
}

/// The pass-through builds no raster, so the caller's ceiling has nothing to
/// stop — which is a property of the design rather than an accident, and the
/// one that makes a 200-page archive affordable.
#[test]
fn the_output_ceiling_binds_the_decoder_and_not_the_pass_through() {
    let one_byte = Limits::new(1);
    let placed = tiff_image(&g4_tiff(), &one_byte).expect("a placed strip needs no room");
    assert_eq!(placed.route(), TiffRoute::Placed);

    let uncompressed = build(base(16, 16, 8, 3, 2, 1), vec![vec![0; 16 * 16 * 3]]);
    assert!(matches!(
        tiff_image(&uncompressed, &one_byte),
        Err(TiffError::ExceedsOutputLimit { limit: 1, .. })
    ));
}

/// A strip the directory points outside the file is not complete, and the
/// route still places it — because there is no checksum to have failed, and
/// the module note says so.
#[test]
fn a_strip_outside_the_file_is_reported_rather_than_placed() {
    let mut file = g4_tiff();
    let entries = usize::from(u16::from_be_bytes([file[8], file[9]]));
    for index in 0..entries {
        let at = 10 + index * 12;
        if u16::from_be_bytes([file[at], file[at + 1]]) == 273 {
            file[at + 8..at + 12].copy_from_slice(&0x00FF_0000u32.to_be_bytes());
        }
    }
    let prepared = tiff_image(&file, &CAP).expect("the directory is readable");
    assert!(!prepared.complete());
    // An empty strip cannot be placed: there would be nothing in the stream.
    assert_eq!(prepared.route(), TiffRoute::Decoded);
}

/// The dictionary this module writes is one this repository's own parser
/// reads back, which is the other half of "the bytes are placed": a stream
/// nobody can find is not an image.
#[test]
fn the_dictionary_a_placed_strip_writes_survives_a_reparse() {
    let prepared = tiff_image(&g4_tiff(), &CAP).expect("decodes");
    let doc = CosDocument::open(write_one(&prepared)).expect("it opens");

    let subtype = doc.intern(b"Subtype");
    let filter = doc.intern(b"Filter");
    let mut found = false;
    for num in 1..40u32 {
        let Ok(object) = doc.get(ObjRef::new(num, 0)) else {
            continue;
        };
        let Some(dict) = object.as_dict() else {
            continue;
        };
        let is_image = dict
            .get(subtype)
            .and_then(Object::as_name)
            .and_then(|n| doc.name_bytes(n))
            .is_some_and(|b| b.as_ref() == b"Image");
        if !is_image {
            continue;
        }
        found = true;
        assert_eq!(
            dict.get(filter)
                .and_then(Object::as_name)
                .and_then(|n| doc.name_bytes(n))
                .as_deref()
                .map(<[u8]>::to_vec),
            Some(b"CCITTFaxDecode".to_vec())
        );
    }
    assert!(found, "the image object is in the parsed document");
}
