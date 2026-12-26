//! `Page::image_file`: a listed image handed back as a file a reader opens
//! (`docs/design/image-files.md`).
//!
//! Every coded fixture here is bytes this test holds before the page does —
//! a JPEG this engine's encoder wrote, the committed JPEG 2000 files, faxes
//! coded here and by the engine's G4 encoder, and T.88 Annex H.1's own
//! segments — so "the file carries the codec's input byte for byte" is a
//! comparison against the bytes the test handed over, and "the file decodes
//! to the samples" is the file read back through this engine's own decoders
//! against what `Page::images` listed (ruling 13).

use tinker_pdf::{
    Document, ImageFile, ImageFileKind, ImageFileRefusal, NotCarried, PageImage, SampleCodec,
};

/// A stream object `num` of `entries` holding `data`.
fn object(num: u32, entries: &str, data: &[u8]) -> Vec<u8> {
    let mut out = format!(
        "{num} 0 obj\n<< {entries} /Length {} >>\nstream\n",
        data.len()
    )
    .into_bytes();
    out.extend_from_slice(data);
    out.extend_from_slice(b"\nendstream\nendobj\n");
    out
}

/// A one-page document over hand-written bytes: the catalog, the page tree,
/// the page — its `/Resources` `resources` — and its content stream `content`
/// are objects 1 to 4, and `objects` follow.
fn written(resources: &str, content: &[u8], objects: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"%PDF-1.7\n");
    out.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
    out.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n");
    out.extend_from_slice(
        format!(
            "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200]\n\
             /Resources {resources} /Contents 4 0 R >>\nendobj\n"
        )
        .as_bytes(),
    );
    out.extend_from_slice(format!("4 0 obj\n<< /Length {} >>\nstream\n", content.len()).as_bytes());
    out.extend_from_slice(content);
    out.extend_from_slice(b"\nendstream\nendobj\n");
    out.extend_from_slice(objects);
    out.extend_from_slice(b"trailer\n<< /Size 20 /Root 1 0 R >>\n%%EOF\n");
    out
}

/// A page drawing the image XObject `/Im0` — `keys` beside its `/Subtype`,
/// `data` its stream — through `placement`, with `extra` objects after it.
fn xobject(keys: &str, data: &[u8], placement: &str, extra: &[u8]) -> Vec<u8> {
    let mut objects = object(5, &format!("/Type /XObject /Subtype /Image {keys}"), data);
    objects.extend_from_slice(extra);
    written(
        "<< /XObject << /Im0 5 0 R >> >>",
        format!("q {placement} cm /Im0 Do Q").as_bytes(),
        &objects,
    )
}

/// A page drawing one inline image through `placement`: its dictionary
/// `keys`, and `data`, written in hexadecimal behind `/AHx` in front of
/// `filters`, with `parms` the codec's `/DecodeParms` where it has any.
fn inline(keys: &str, filters: &str, parms: &str, data: &[u8], placement: &str) -> Vec<u8> {
    let parms = if parms.is_empty() {
        String::new()
    } else {
        format!(" /DP [null {parms}]")
    };
    let content = format!(
        "q {placement} cm BI {keys} /F [/AHx {filters}]{parms} ID {}> EI Q",
        hex(data)
    );
    written("<< >>", content.as_bytes(), b"")
}

/// `data` in hexadecimal, as `/ASCIIHexDecode` reads it.
fn hex(data: &[u8]) -> String {
    data.iter().map(|byte| format!("{byte:02X}")).collect()
}

/// The one image page 0 of `pdf` lists, and its file.
#[track_caller]
fn listed(pdf: Vec<u8>) -> (PageImage, Result<ImageFile, ImageFileRefusal>) {
    let document = Document::open(pdf).expect("it opens");
    let page = document.page(0).expect("a page");
    let images = page.images();
    assert_eq!(images.len(), 1, "{images:#?}");
    let files = page.image_files();
    assert_eq!(files.len(), 1);
    assert_eq!(page.image_file(0), files[0], "one call or the other");
    (images[0].clone(), files[0].clone())
}

/// The one image page 0 of `pdf` lists, and the file it hands back.
#[track_caller]
fn file_of(pdf: Vec<u8>, what: &str) -> (PageImage, ImageFile) {
    let (image, file) = listed(pdf);
    assert_eq!(image.refused, None, "{what}: {:?}", image.warnings);
    assert!(image.warnings.is_empty(), "{what}: {:?}", image.warnings);
    (image, file.unwrap_or_else(|why| panic!("{what}: {why:?}")))
}

/// A sixteen by eight RGB picture, encoded by this engine's JPEG encoder.
fn jpeg() -> Vec<u8> {
    let pixels: Vec<u8> = (0..16 * 8 * 3).map(|i| (i * 7 % 256) as u8).collect();
    tinker_pdf_filters::jpeg_encode(
        &tinker_pdf_filters::JpegSource {
            width: 16,
            height: 8,
            stride: 16 * 3,
            colour: tinker_pdf_filters::JpegSourceColour::Rgb,
            data: &pixels,
        },
        &tinker_pdf_filters::JpegOptions::default(),
    )
    .expect("the fixture encodes")
}

/// One of the JPEG 2000 decoder's committed fixtures.
fn jpx_fixture(name: &str) -> Vec<u8> {
    std::fs::read(
        std::path::PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../tinker-pdf-filters/tests/jpx"
        ))
        .join(name),
    )
    .unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// Eight columns of four rows, `'1'` black: runs at each edge, a blank row
/// and a row that alternates.
const G3_ROWS: [&str; 4] = ["11110000", "00001111", "00000000", "10101010"];

/// [`G3_ROWS`] coded one-dimensionally (T.4 4.1, modified Huffman, `/K 0`),
/// each row's runs after the last row's, white first, with no EOL: T.4's
/// terminating codes for runs of up to eight, from its Tables 2.
fn g3() -> Vec<u8> {
    const WHITE: [&str; 9] = [
        "00110101", "000111", "0111", "1000", "1011", "1100", "1110", "1111", "10011",
    ];
    const BLACK: [&str; 9] = [
        "0000110111",
        "010",
        "11",
        "10",
        "011",
        "0011",
        "0010",
        "00011",
        "000101",
    ];
    let mut bits = String::new();
    for row in G3_ROWS {
        let mut colour = '0';
        let mut rest = row;
        loop {
            let run = rest.chars().take_while(|c| *c == colour).count();
            bits.push_str(if colour == '0' {
                WHITE[run]
            } else {
                BLACK[run]
            });
            rest = &rest[run..];
            if rest.is_empty() {
                break;
            }
            colour = if colour == '0' { '1' } else { '0' };
        }
    }
    while bits.len() % 8 != 0 {
        bits.push('0');
    }
    bits.as_bytes()
        .chunks(8)
        .map(|byte| {
            byte.iter()
                .fold(0u8, |v, b| (v << 1) | u8::from(*b == b'1'))
        })
        .collect()
}

/// [`G3_ROWS`] as a page's samples: one bit a pixel, black 0 where
/// `/BlackIs1` is false (Table 11) and 1 where it is true.
fn g3_samples(black_is_1: bool) -> Vec<u8> {
    G3_ROWS
        .iter()
        .map(|row| {
            row.bytes()
                .fold(0u8, |v, b| (v << 1) | u8::from((b == b'1') == black_is_1))
        })
        .collect()
}

/// Three rows of eight, coded by this engine's G4 encoder (`/K -1`), whose
/// samples with `/BlackIs1` false are the bytes themselves.
const G4_SAMPLES: [u8; 3] = [0b1111_0000, 0b0000_1111, 0b1010_1010];

fn g4() -> Vec<u8> {
    tinker_pdf_filters::ccitt_g4_encode(&tinker_pdf_filters::CcittSource {
        columns: 8,
        rows: 3,
        black_is_1: false,
        stride: 1,
        end_of_block: true,
        data: &G4_SAMPLES,
    })
    .expect("the fixture encodes")
}

/// ITU-T T.88 Annex H.1's third page — a 37 by 8 picture whose text region
/// draws symbols a dictionary refines from the shared one — cut as a PDF
/// embeds it (7.4.7, T.88 D.3): its page information segment (15), the
/// refining symbol dictionary (17) and the text region (18), with no
/// end-of-page segment and no file header. Bytes 682 to 712 and 745 to 838
/// of the annex's datastream; the shared dictionary between them is
/// [`ANNEX_H_GLOBALS`].
#[rustfmt::skip]
const ANNEX_H_PAGE_3: [u8; 123] = [
    0x00, 0x00, 0x00, 0x0F, 0x30, 0x00, 0x03, 0x00, 0x00, 0x00, 0x13, 0x00,
    0x00, 0x00, 0x25, 0x00, 0x00, 0x00, 0x08, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x11, 0x00, 0x21,
    0x10, 0x03, 0x00, 0x00, 0x00, 0x20, 0x08, 0x02, 0x02, 0xFF, 0xFF, 0xFF,
    0xFF, 0xFF, 0x00, 0x00, 0x00, 0x03, 0x00, 0x00, 0x00, 0x02, 0x4F, 0xE9,
    0xD7, 0xD5, 0x90, 0xC3, 0xB5, 0x26, 0xA7, 0xFB, 0x6D, 0x14, 0x98, 0x3F,
    0xFF, 0xAC, 0x00, 0x00, 0x00, 0x12, 0x07, 0x20, 0x11, 0x03, 0x00, 0x00,
    0x00, 0x25, 0x00, 0x00, 0x00, 0x25, 0x00, 0x00, 0x00, 0x08, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x8C, 0x12, 0x00, 0x00, 0x00,
    0x04, 0xA9, 0x5C, 0x8B, 0xF4, 0xC3, 0x7D, 0x96, 0x6A, 0x28, 0xE5, 0x76,
    0x8F, 0xFF, 0xAC,
];

/// T.88 Annex H.1's segment 16, the symbol dictionary associated with page 0
/// that page 3's own dictionary refines: bytes 712 to 745 of the annex, what
/// a PDF keeps in `/JBIG2Globals`.
#[rustfmt::skip]
const ANNEX_H_GLOBALS: [u8; 33] = [
    0x00, 0x00, 0x00, 0x10, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x16, 0x08,
    0x00, 0x02, 0xFF, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x4F,
    0xE7, 0x8D, 0x68, 0x1B, 0x14, 0x2F, 0x3F, 0xFF, 0xAC,
];

/// A fax's TIFF read back by `tiff_image`, the reader the engine embeds a
/// TIFF with: its strip, its Table 11 parameters and its geometry.
#[track_caller]
fn read_back(
    tiff: &[u8],
) -> (
    Vec<u8>,
    tinker_pdf::CcittParams,
    u32,
    u32,
    Option<(f64, f64)>,
) {
    let read = tinker_pdf_cos::tiff_image(tiff, &tinker_pdf_filters::Limits::new(1 << 20))
        .expect("the TIFF reads");
    let dpi = read.dpi();
    let tinker_pdf::ImageData::Compressed(placed) = read.image() else {
        panic!("a fax's TIFF is placed, not decoded");
    };
    let Some(tinker_pdf::ImageFilter::CcittFax(params)) = placed.filter else {
        panic!("a fax's TIFF reads back as /CCITTFaxDecode");
    };
    (
        placed.data.to_vec(),
        params,
        placed.width,
        placed.height,
        dpi,
    )
}

/// **A coded image passes through byte for byte** (FT-29.5): a JPEG, a JP2,
/// a JPX and a bare codestream, a G3 and a G4 fax and a JBIG2 image split
/// between its stream and `/JBIG2Globals` — as XObjects, behind a filter
/// before the codec, and inline where 8.9.7 allows — each hand back a file
/// of their codec's kind that carries the codec's input byte for byte and
/// decodes, through this engine's own decoders, to `PageImage::samples`;
/// `tiff_image` reads each fax's TIFF back as the same `/CCITTFaxDecode`
/// bytes, `/K`, geometry and polarity, at its placement's resolution; and a
/// JPEG under a `/Decode` other than its space's names it in `not_carried`.
#[test]
fn a_coded_image_passes_through_byte_for_byte() {
    // JPEG (7.4.8): the file is the codec's input, a JFIF file as it stands.
    let jpeg = jpeg();
    let keys = "/Width 16 /Height 8 /ColorSpace /DeviceRGB /BitsPerComponent 8";
    for (what, pdf) in [
        (
            "a JPEG XObject",
            xobject(
                &format!("{keys} /Filter /DCTDecode"),
                &jpeg,
                "16 0 0 8 0 0",
                b"",
            ),
        ),
        (
            "a JPEG XObject behind /ASCIIHexDecode",
            xobject(
                &format!("{keys} /Filter [/ASCIIHexDecode /DCTDecode]"),
                format!("{}>", hex(&jpeg)).as_bytes(),
                "16 0 0 8 0 0",
                b"",
            ),
        ),
        (
            "an inline JPEG",
            inline(
                "/W 16 /H 8 /CS /RGB /BPC 8",
                "/DCT",
                "",
                &jpeg,
                "16 0 0 8 0 0",
            ),
        ),
    ] {
        let (image, file) = file_of(pdf, what);
        assert_eq!(image.codec, SampleCodec::Dct, "{what}");
        assert_eq!(file.kind, ImageFileKind::Jpeg, "{what}");
        assert_eq!(file.kind.extension(), "jpg");
        assert!(file.bytes == jpeg, "{what}: the JPEG byte for byte");
        let decoded = tinker_pdf_filters::jpeg_decode(&file.bytes, 1 << 28).expect("it decodes");
        assert_eq!(decoded.data, image.samples, "{what}");
        assert!(
            file.not_carried.is_empty(),
            "{what}: {:?}",
            file.not_carried
        );
    }
    let (_, reversed) = file_of(
        xobject(
            &format!("{keys} /Filter /DCTDecode /Decode [1 0 1 0 1 0]"),
            &jpeg,
            "16 0 0 8 0 0",
            b"",
        ),
        "a JPEG under /Decode [1 0 1 0 1 0]",
    );
    assert!(reversed.bytes == jpeg, "the JPEG still passes through");
    assert_eq!(reversed.not_carried, [NotCarried::Decode]);

    // JPEG 2000 (7.4.9): a JP2 file, a JPX file and a bare codestream, each
    // as it stands, read as a file of its own kind by its first boxes.
    let jp2 = jpx_fixture("c1-3.jp2");
    let mut jpf = jp2.clone();
    assert_eq!(&jpf[16..24], b"ftypjp2 ", "the file-type box's brand");
    jpf[20..24].copy_from_slice(b"jpx ");
    let j2c = jpx_fixture("annex-j10.j2c");
    for (what, coded, size, kind) in [
        ("a JP2 file", &jp2, (32, 24), ImageFileKind::Jp2),
        ("a JPX file", &jpf, (32, 24), ImageFileKind::Jpf),
        ("a bare codestream", &j2c, (1, 9), ImageFileKind::J2c),
    ] {
        let (width, height) = size;
        let keys = format!("/Width {width} /Height {height}");
        for (how, pdf) in [
            (
                "an XObject",
                xobject(
                    &format!("{keys} /Filter /JPXDecode"),
                    coded,
                    "10 0 0 10 0 0",
                    b"",
                ),
            ),
            (
                "an XObject behind /ASCIIHexDecode",
                xobject(
                    &format!("{keys} /Filter [/ASCIIHexDecode /JPXDecode]"),
                    format!("{}>", hex(coded)).as_bytes(),
                    "10 0 0 10 0 0",
                    b"",
                ),
            ),
            // 8.9.7 names no abbreviation for it, and this engine reads the
            // full name inline all the same.
            (
                "inline",
                inline(
                    &format!("/W {width} /H {height} /BPC 8"),
                    "/JPXDecode",
                    "",
                    coded,
                    "10 0 0 10 0 0",
                ),
            ),
        ] {
            let what = format!("{what}, {how}");
            let (image, file) = file_of(pdf, &what);
            assert_eq!(image.codec, SampleCodec::Jpx, "{what}");
            assert_eq!(file.kind, kind, "{what}");
            assert!(file.bytes == *coded, "{what}: the file byte for byte");
            let decoded = tinker_pdf_filters::jpx_decode(
                &file.bytes,
                &tinker_pdf_filters::Limits::new(1 << 24),
                &mut Vec::new(),
            )
            .expect("it decodes");
            assert_eq!(decoded.samples, image.samples, "{what}");
            assert!(
                file.not_carried.is_empty(),
                "{what}: {:?}",
                file.not_carried
            );
        }
    }
    assert_eq!(
        [
            ImageFileKind::Jp2.extension(),
            ImageFileKind::Jpf.extension(),
            ImageFileKind::J2c.extension()
        ],
        ["jp2", "jpf", "j2c"]
    );

    // A fax (7.4.6): the coded data whole, one strip of a TIFF whose
    // directory states its parameters. A G3 fax in both polarities and a G4
    // fax, drawn at twice their size in points, so 144 samples an inch.
    let g3 = g3();
    let g4 = g4();
    for (what, coded, k, size, black_is_1, samples) in [
        ("a G3 fax", &g3, 0, (8u32, 4u32), false, g3_samples(false)),
        (
            "a G3 fax, /BlackIs1",
            &g3,
            0,
            (8, 4),
            true,
            g3_samples(true),
        ),
        ("a G4 fax", &g4, -1, (8, 3), false, G4_SAMPLES.to_vec()),
    ] {
        let (width, height) = size;
        let parms = format!("<< /K {k} /Columns {width} /Rows {height} /BlackIs1 {black_is_1} >>");
        let placement = format!(
            "{} 0 0 {} 0 0",
            f64::from(width) / 2.0,
            f64::from(height) / 2.0
        );
        let keys =
            format!("/Width {width} /Height {height} /ColorSpace /DeviceGray /BitsPerComponent 1");
        for (how, pdf) in [
            (
                "an XObject",
                xobject(
                    &format!("{keys} /Filter /CCITTFaxDecode /DecodeParms {parms}"),
                    coded,
                    &placement,
                    b"",
                ),
            ),
            (
                "an XObject behind /ASCIIHexDecode",
                xobject(
                    &format!(
                        "{keys} /Filter [/ASCIIHexDecode /CCITTFaxDecode] \
                         /DecodeParms [null {parms}]"
                    ),
                    format!("{}>", hex(coded)).as_bytes(),
                    &placement,
                    b"",
                ),
            ),
            (
                "inline",
                inline(
                    &format!("/W {width} /H {height} /CS /G /BPC 1"),
                    "/CCF",
                    &parms,
                    coded,
                    &placement,
                ),
            ),
        ] {
            let what = format!("{what}, {how}");
            let (image, file) = file_of(pdf, &what);
            assert_eq!(image.codec, SampleCodec::CcittFax, "{what}");
            assert_eq!(image.samples, samples, "{what}: the page's samples");
            assert_eq!(file.kind, ImageFileKind::Tiff, "{what}");
            assert_eq!(file.kind.extension(), "tif");
            let (strip, params, read_width, read_height, dpi) = read_back(&file.bytes);
            assert!(strip == *coded, "{what}: the strip byte for byte");
            assert_eq!(params.k, k, "{what}: /K");
            assert_eq!(
                (params.columns, read_width, read_height),
                (width, width, height),
                "{what}: the geometry"
            );
            assert_eq!(params.black_is_1, black_is_1, "{what}: the polarity");
            assert_eq!(dpi, Some((144.0, 144.0)), "{what}: the resolution");
            let (decoded, warnings) = tinker_pdf_filters::ccitt_decode(&strip, &params, 1 << 20);
            assert!(warnings.is_empty(), "{what}: {warnings:?}");
            assert_eq!(decoded, image.samples, "{what}: decodes to the samples");
            assert!(
                file.not_carried.is_empty(),
                "{what}: {:?}",
                file.not_carried
            );
        }
    }

    // JBIG2 (7.4.7): the stream joined to its globals as T.88 Annex D's
    // sequential file — its thirteen-byte header, the globals, the stream,
    // and the page and the file ended.
    let globals = object(6, "", &ANNEX_H_GLOBALS);
    let (image, file) = file_of(
        xobject(
            "/Width 37 /Height 8 /ColorSpace /DeviceGray /BitsPerComponent 1 \
             /Filter /JBIG2Decode /DecodeParms << /JBIG2Globals 6 0 R >>",
            &ANNEX_H_PAGE_3,
            "37 0 0 8 0 0",
            &globals,
        ),
        "a JBIG2 image split between its stream and /JBIG2Globals",
    );
    assert_eq!(image.codec, SampleCodec::Jbig2);
    assert_eq!(file.kind, ImageFileKind::Jbig2);
    assert_eq!(file.kind.extension(), "jb2");
    let after = 13 + ANNEX_H_GLOBALS.len();
    assert_eq!(&file.bytes[13..after], ANNEX_H_GLOBALS, "the globals");
    assert_eq!(
        &file.bytes[after..after + ANNEX_H_PAGE_3.len()],
        ANNEX_H_PAGE_3,
        "the stream"
    );
    let mut warnings = Vec::new();
    let decoded = tinker_pdf_filters::jbig2_decode(
        &file.bytes,
        &tinker_pdf_filters::Jbig2Params {
            globals: &[],
            width: 37,
            height: 8,
            work_ceiling: None,
        },
        1 << 20,
        &mut warnings,
    )
    .expect("the file decodes with no globals");
    // T.88 6.2.2 codes 1 for black, and the page's samples 0 (7.4.7).
    let inverted: Vec<u8> = decoded.iter().map(|byte| !byte).collect();
    assert_eq!(inverted, image.samples, "the file decodes to the samples");
    assert!(file.not_carried.is_empty(), "{:?}", file.not_carried);
}

/// **What a file does not carry, and what has no file, is named**: beside a
/// JPEG, a soft mask and its `/Matte`, a colour-key `/Mask`, a calibration, a
/// space of another count and a `/ColorTransform`; beside a JPEG 2000 file, a
/// `/ColorSpace` over its own and `/SMaskInData`, and never its `/Decode`,
/// which the page ignores (8.9.5.4); a fax's `/Decode [1 0]` carried by the
/// TIFF's photometric and any other named, and an image mask's paint; a
/// JBIG2 image's `/Decode [1 0]`. And each refusal by name: a fax whose
/// `/Columns` is not its width, a position past the list, an image no codec
/// coded in a space no PNG carries unconverted, and one the listing could not
/// decode, with the listing's reason.
#[test]
fn what_a_file_does_not_carry_and_what_has_no_file_are_named() {
    let named = |keys: &str, data: &[u8], extra: &[u8]| {
        let (image, file) = listed(xobject(keys, data, "10 0 0 10 0 0", extra));
        let file = file.unwrap_or_else(|why| panic!("{keys}: {why:?} {:?}", image.refused));
        file.not_carried
    };

    let jpeg = jpeg();
    let rgb = "/Width 16 /Height 8 /BitsPerComponent 8 /Filter /DCTDecode";
    let soft = object(
        6,
        "/Type /XObject /Subtype /Image /Width 16 /Height 8 /ColorSpace /DeviceGray \
         /BitsPerComponent 8 /Matte [0 0 0]",
        &[0x80; 16 * 8],
    );
    for (keys, extra, expected) in [
        (
            "/ColorSpace /DeviceRGB /SMask 6 0 R",
            soft.as_slice(),
            &[NotCarried::SoftMask, NotCarried::Matte][..],
        ),
        (
            "/ColorSpace /DeviceRGB /Mask [0 10 0 10 0 10]",
            &[],
            &[NotCarried::Mask],
        ),
        (
            "/ColorSpace [/CalRGB << /WhitePoint [0.9505 1 1.089] >>]",
            &[],
            &[NotCarried::Calibration],
        ),
        ("/ColorSpace /DeviceGray", &[], &[NotCarried::ColorSpace]),
        (
            "/ColorSpace /DeviceRGB /DecodeParms << /ColorTransform 1 >>",
            &[],
            &[NotCarried::ColorTransform],
        ),
        ("/ColorSpace /DeviceRGB /Decode [0 1 0 1 0 1]", &[], &[]),
    ] {
        assert_eq!(
            named(&format!("{rgb} {keys}"), &jpeg, extra),
            expected,
            "a JPEG with {keys}"
        );
    }

    let jp2 = jpx_fixture("c1-3.jp2");
    let jpx = "/Width 32 /Height 24 /Filter /JPXDecode";
    for (keys, expected) in [
        ("/ColorSpace /DeviceRGB", &[NotCarried::ColorSpace][..]),
        ("/SMaskInData 1", &[NotCarried::SMaskInData]),
        ("/Decode [1 0 1 0 1 0]", &[]),
    ] {
        assert_eq!(
            named(&format!("{jpx} {keys}"), &jp2, &[]),
            expected,
            "a JP2 file with {keys}"
        );
    }

    let g4 = g4();
    let fax = "/Width 8 /Height 3 /BitsPerComponent 1 /Filter /CCITTFaxDecode \
               /DecodeParms << /K -1 /Columns 8 /Rows 3 >>";
    for (keys, expected, black_is_1) in [
        ("/ColorSpace /DeviceGray /Decode [1 0]", &[][..], true),
        (
            "/ColorSpace /DeviceGray /Decode [0 0.5]",
            &[NotCarried::Decode],
            false,
        ),
        ("/ImageMask true", &[NotCarried::StencilPaint], false),
        (
            "/ImageMask true /Decode [1 0]",
            &[NotCarried::StencilPaint],
            true,
        ),
        (
            "/ColorSpace [/Indexed /DeviceRGB 1 <FF000000FF00>]",
            &[NotCarried::ColorSpace],
            false,
        ),
    ] {
        let (_, file) = listed(xobject(&format!("{fax} {keys}"), &g4, "8 0 0 3 0 0", b""));
        let file = file.unwrap_or_else(|why| panic!("a fax with {keys}: {why:?}"));
        assert_eq!(file.not_carried, expected, "a fax with {keys}");
        let (_, params, ..) = read_back(&file.bytes);
        assert_eq!(params.black_is_1, black_is_1, "a fax with {keys}: polarity");
    }

    let globals = object(6, "", &ANNEX_H_GLOBALS);
    assert_eq!(
        named(
            "/Width 37 /Height 8 /ColorSpace /DeviceGray /BitsPerComponent 1 \
             /Filter /JBIG2Decode /DecodeParms << /JBIG2Globals 6 0 R >> /Decode [1 0]",
            &ANNEX_H_PAGE_3,
            &globals,
        ),
        [NotCarried::Decode],
        "T.88 has no photometric, and 7.4.7 reads its 1 as black"
    );

    // Refusals.
    let (_, wider) = listed(xobject(
        "/Width 8 /Height 3 /ColorSpace /DeviceGray /BitsPerComponent 1 \
         /Filter /CCITTFaxDecode /DecodeParms << /K -1 /Columns 16 /Rows 3 >>",
        &g4,
        "8 0 0 3 0 0",
        b"",
    ));
    assert!(
        matches!(&wider, Err(ImageFileRefusal::Fax(why)) if why.contains("16 columns")),
        "{wider:?}"
    );
    let document = Document::open(xobject(
        &format!("{rgb} /ColorSpace /DeviceRGB"),
        &jpeg,
        "10 0 0 10 0 0",
        b"",
    ))
    .expect("it opens");
    assert_eq!(
        document.page(0).expect("a page").image_file(1),
        Err(ImageFileRefusal::NoSuchImage {
            position: 1,
            count: 1
        })
    );
    let refused = document.page(0).expect("a page").image_file(1);
    assert_eq!(
        refused.map_err(|refused| refused.to_string()),
        Err("there is no image 1 on the page, which has 1".to_owned())
    );
    let (_, cmyk) = listed(xobject(
        "/Width 2 /Height 1 /ColorSpace /DeviceCMYK /BitsPerComponent 8",
        &[0x10, 0x20, 0x30, 0x40, 0x50, 0x60, 0x70, 0x80],
        "2 0 0 1 0 0",
        b"",
    ));
    assert_eq!(cmyk, Err(ImageFileRefusal::Space("DeviceCMYK".to_string())));
    let (image, broken) = listed(xobject(
        &format!("{rgb} /ColorSpace /DeviceRGB"),
        b"not a JPEG",
        "10 0 0 10 0 0",
        b"",
    ));
    let why = image.refused.expect("the listing refuses it");
    assert_eq!(broken, Err(ImageFileRefusal::Undecoded(why)));
}
