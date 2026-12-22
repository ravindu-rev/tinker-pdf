//! `/BrotliDecode` streams read as any other filter's do: through the document's
//! filter chain, under Table 10's predictors, for a page's content, its images,
//! an object stream and a cross-reference stream.
//!
//! The filter is the PDF Association's extension to PDF 2.0, one RFC 7932
//! stream with nothing around it. RFC 7932 publishes no test vectors, so the
//! streams are the committed ones `crates/tinker-pdf-filters/tests/brotli/`
//! holds, a real encoder's output over plaintexts this repository wrote
//! (`brotli_vectors.rs` there says how they were made), and, where a test needs
//! bytes of its own coded, §9.2's uncompressed meta-blocks written by hand from
//! the specification. What a stream must decode to is always what was coded.

#[path = "../../tinker-pdf-filters/tests/brotli_support/vectors.rs"]
mod vectors;

mod written_support;

use tinker_pdf::{
    write::save, BilevelCodec, Bitmap, ContinuousCodec, Document, ImageCoding, ImageOutcome,
    ImagePolicy, ImageRecoding, LadderLevel, RenderOptions, SaveOptions, WarningKind,
};
use tinker_pdf_cos::{CosDocument, ObjRef};
use tinker_pdf_filters::Warning as FilterWarning;
use vectors::{plaintext, VECTORS};

/// `data` as a Brotli stream of uncompressed meta-blocks (RFC 7932 §9.2), "the
/// trivial compressor" of §11.1.
///
/// The stream header is the single zero bit of a sixteen-bit window (§9.1). A
/// meta-block's is ISLAST 0, MNIBBLES 0 for four nibbles, MLEN - 1, and
/// ISUNCOMPRESSED 1, filled with zeros to a byte, before its bytes; the last
/// is ISLAST 1 and ISLASTEMPTY 1.
fn stored(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    // The bits before the first header: the window's one.
    let mut before = 1;
    for block in data.chunks(1 << 16) {
        let header = ((block.len() as u32 - 1) << 3 | 1 << 19) << before;
        out.extend_from_slice(&header.to_le_bytes()[..3]);
        out.extend_from_slice(block);
        before = 0;
    }
    out.push(0b11 << before);
    out
}

/// A stream object: `dict`'s entries, and `data`.
fn stream(dict: &str, data: &[u8]) -> Vec<u8> {
    let mut out = format!("<< {dict} /Length {} >>\nstream\n", data.len()).into_bytes();
    out.extend_from_slice(data);
    out.extend_from_slice(b"\nendstream");
    out
}

/// A PDF of `objects`, numbered from 1 in order, with a cross-reference table,
/// so that it opens without repair.
fn pdf(objects: &[Vec<u8>]) -> Vec<u8> {
    let mut out = b"%PDF-2.0\n".to_vec();
    let mut offsets = Vec::new();
    for (index, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref = out.len();
    out.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
    );
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    out
}

/// A document with no page and one stream, object 3.
fn one_stream(dict: &str, data: &[u8]) -> CosDocument {
    let bytes = pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 0 /Kids [] >>".to_vec(),
        stream(dict, data),
    ]);
    CosDocument::open(bytes).expect("it opens")
}

/// What object 3 of [`one_stream`] decodes to, and every warning its
/// document raised, each with the object it is about.
fn decoded(dict: &str, data: &[u8]) -> (Vec<u8>, Vec<(Option<u32>, WarningKind)>) {
    let doc = one_stream(dict, data);
    let bytes = doc.stream_decoded(ObjRef::new(3, 0)).expect("a stream");
    let warnings = doc
        .warnings()
        .iter()
        .map(|w| (w.object.map(|at| at.num), w.kind))
        .collect();
    (bytes, warnings)
}

/// **Every committed reference stream decodes through a PDF's filter chain.**
#[test]
fn the_reference_streams_decode_through_the_filter() {
    for (file, key, coded) in VECTORS {
        let (data, warnings) = decoded("/Filter /BrotliDecode", coded);
        assert!(data == plaintext(key), "{file}: {} bytes", data.len());
        assert_eq!(warnings, Vec::new(), "{file}");
    }
}

/// **The shape of a filter this engine does not know, with a name it does.**
///
/// A name no filter has ends the chain with what stood before it; this one
/// runs, and nothing is warned about.
#[test]
fn a_chain_naming_the_filter_runs_to_its_end() {
    let hex: String = stored(b"AB")
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>()
        + ">";
    let (data, warnings) = decoded("/Filter [/AHx /BrotliDecode]", hex.as_bytes());
    assert_eq!((data, warnings), (b"AB".to_vec(), Vec::new()));

    let (data, warnings) = decoded("/Filter [/AHx /MadeUpDecode]", hex.as_bytes());
    assert_eq!(data, stored(b"AB"));
    assert_eq!(warnings, vec![(Some(3), WarningKind::FilterUnknown)]);
}

/// **Table 10's predictors run after it, as they do after Flate and LZW.**
#[test]
fn a_predictor_runs_over_what_the_filter_decodes() {
    // PNG rows (RFC 2083 §6) of two RGB pixels: one coded as it is, and one
    // as its difference from the row above.
    let rows = [0, 10, 20, 30, 40, 50, 60, 2, 1, 2, 3, 4, 5, 6];
    let png = [10, 20, 30, 40, 50, 60, 11, 22, 33, 44, 55, 66];
    let parms = "<< /Predictor 15 /Colors 3 /BitsPerComponent 8 /Columns 2 >>";
    assert_eq!(
        decoded(
            &format!("/Filter /BrotliDecode /DecodeParms {parms}"),
            &stored(&rows)
        ),
        (png.to_vec(), Vec::new())
    );
    // TIFF 6.0 §14: each sample its difference from the one before it.
    assert_eq!(
        decoded(
            "/Filter /BrotliDecode /DecodeParms << /Predictor 2 /Columns 4 >>",
            &stored(&[5, 1, 2, 3])
        ),
        (vec![5, 6, 8, 11], Vec::new())
    );
    // The array form, where each filter has its own.
    let hex: String = stored(&rows)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>()
        + ">";
    assert_eq!(
        decoded(
            &format!("/Filter [/ASCIIHexDecode /BrotliDecode] /DecodeParms [null {parms}]"),
            hex.as_bytes()
        ),
        (png.to_vec(), Vec::new())
    );
}

/// **What the filter tolerates is a warning on the stream it tolerated it in**
/// (ruling 10), and the bytes before the damage are kept.
#[test]
fn damage_keeps_what_decoded_and_is_warned_about_by_object() {
    let body = b"some bytes of a content stream";
    let whole = stored(body);
    let filter = "/Filter /BrotliDecode";
    let warned = |warning| vec![(Some(3), WarningKind::Filter(warning))];

    // The stream cut in the middle of its bytes.
    let cut = &whole[..3 + 10];
    assert_eq!(
        decoded(filter, cut),
        (body[..10].to_vec(), warned(FilterWarning::TruncatedInput))
    );
    // Its last meta-block declaring itself metadata, which §9.2 forbids.
    let mut corrupt = whole.clone();
    *corrupt.last_mut().expect("a last byte") = 0b0000_1101;
    assert_eq!(
        decoded(filter, &corrupt),
        (body.to_vec(), warned(FilterWarning::CorruptBrotliStream))
    );
    // Bytes after its end, which are garbage unless they are white space: a
    // `/Length` that counts the end-of-line before `endstream` is no repair.
    assert_eq!(
        decoded(filter, &[&whole[..], b"junk"].concat()),
        (body.to_vec(), warned(FilterWarning::TrailingGarbage))
    );
    assert_eq!(
        decoded(filter, &[&whole[..], b"\r\n"].concat()),
        (body.to_vec(), Vec::new())
    );
}

// ---------------------------------------------------------------------------
// Pages.
// ---------------------------------------------------------------------------

/// The page: a clipped fill, a stroke, and the image over them.
const CONTENT: &[u8] = b"q 5 5 60 50 re W n 0.2 0.4 0.8 rg 0 0 70 60 re f Q\n\
    1 0 0 RG 3 w 8 8 m 60 50 l S\nq 32 0 0 24 20 20 cm /Im0 Do Q\n";

/// The image's samples: 16 by 12 RGB pixels.
fn samples() -> Vec<u8> {
    (0..16 * 12)
        .flat_map(|at| {
            let (x, y) = (at % 16, at / 16);
            [(x / 4 * 80) as u8, (y / 3 * 80) as u8, 40]
        })
        .collect()
}

/// The page's document, with its content and its image each coded by `code`,
/// under the `/Filter` entry `filter`.
fn page(filter: &str, code: impl Fn(&[u8]) -> Vec<u8>) -> Vec<u8> {
    let image = format!(
        "/Type /XObject /Subtype /Image /Width 16 /Height 12 /ColorSpace /DeviceRGB \
         /BitsPerComponent 8 {filter}"
    );
    pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 70 60]\n   \
          /Resources << /XObject << /Im0 5 0 R >> >> /Contents 4 0 R >>"
            .to_vec(),
        stream(filter, &code(CONTENT)),
        stream(&image, &code(&samples())),
    ])
}

/// The first page drawn, with the document held to having opened and drawn
/// with nothing to report.
fn drawn(label: &str, bytes: Vec<u8>) -> Bitmap {
    let doc = Document::open(bytes).expect("it opens");
    assert_eq!(doc.ladder_level(), LadderLevel::Trust, "{label}");
    let bitmap = doc
        .page(0)
        .expect("a page")
        .render(&RenderOptions::default());
    assert!(bitmap.warnings.is_empty(), "{label}: {:?}", bitmap.warnings);
    assert!(doc.warnings().is_empty(), "{label}: {:?}", doc.warnings());
    bitmap
}

/// **A page whose content and image are Brotli streams draws the page.**
#[test]
fn a_page_of_brotli_streams_draws_as_its_uncoded_twin() {
    let plain = drawn("uncoded", page("", <[u8]>::to_vec));
    let coded = drawn("coded", page("/Filter /BrotliDecode", stored));
    assert!(plain.data == coded.data, "the two pages differ");
    assert!(plain.data.iter().any(|&byte| byte != 0xff), "a blank page");
}

/// **The image pass reads the samples behind it**, as it reads them behind
/// any filter that is no image codec: an image stored as Brotli recodes to
/// the coding the caller names, and gives back the samples it was coded from.
#[test]
fn an_image_stored_as_brotli_recodes_on_save() {
    let bytes = page("/Filter /BrotliDecode", stored);
    let document = Document::open(bytes.clone()).expect("it opens");
    let out = save(
        &mut document.editor(),
        &SaveOptions {
            images: ImagePolicy::Recode(ImageRecoding::new(
                ContinuousCodec::Flate,
                BilevelCodec::Keep,
            )),
            ..SaveOptions::default()
        },
    );
    let ImageOutcome::Recoded(report) = out.images else {
        panic!("a rewrite reports `Recoded`");
    };
    assert!(report.untouched.is_empty(), "{:?}", report.untouched);
    let codings: Vec<ImageCoding> = report.recoded.iter().map(|image| image.coding).collect();
    assert_eq!(codings, vec![ImageCoding::Flate]);
    let reopened = written_support::rewritten("a Brotli-coded page", &bytes, out.bytes);
    assert_eq!(
        reopened
            .cos()
            .stream_decoded(ObjRef::new(5, 0))
            .expect("a stream"),
        samples()
    );
}

/// **A cross-reference stream and an object stream are read through it.**
///
/// The page's three objects sit in an object stream and the file has no
/// cross-reference table: a build that did not know the filter would have to
/// rebuild the document from its bytes, and would find no page in them.
#[test]
fn a_document_whose_structure_is_brotli_coded_opens_on_trust() {
    let objects: [&[u8]; 3] = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>",
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 70 60] /Resources << >> /Contents 5 0 R >>",
    ];
    // 7.5.7: each object's number and offset, then the objects.
    let (mut index, mut bodies) = (String::new(), Vec::new());
    for (at, object) in objects.iter().enumerate() {
        index += &format!("{} {} ", at + 1, bodies.len());
        bodies.extend_from_slice(object);
        bodies.push(b'\n');
    }
    let first = index.len();
    let packed = [index.as_bytes(), &bodies].concat();

    let mut out = b"%PDF-2.0\n".to_vec();
    let container = out.len();
    out.extend_from_slice(b"4 0 obj\n");
    out.extend_from_slice(&stream(
        &format!("/Type /ObjStm /N 3 /First {first} /Filter /BrotliDecode"),
        &stored(&packed),
    ));
    let content = out.len() + b"\nendobj\n".len();
    out.extend_from_slice(b"\nendobj\n5 0 obj\n");
    out.extend_from_slice(&stream(
        "/Filter /BrotliDecode",
        &stored(b"0.2 0.4 0.8 rg 10 10 40 40 re f"),
    ));
    let table = out.len() + b"\nendobj\n".len();
    // 7.5.8.3's fields, [1 2 1] wide, for objects 0 to 6: the free list's
    // head, three objects in stream 4, and three at an offset. Each row is a
    // PNG row coded as its difference from the one above.
    let entries = [
        [0u8, 0, 0, 255],
        [2, 0, 4, 0],
        [2, 0, 4, 1],
        [2, 0, 4, 2],
        [1, (container >> 8) as u8, container as u8, 0],
        [1, (content >> 8) as u8, content as u8, 0],
        [1, (table >> 8) as u8, table as u8, 0],
    ];
    let mut rows = Vec::new();
    let mut above = [0u8; 4];
    for entry in entries {
        rows.push(2);
        rows.extend(
            entry
                .iter()
                .zip(above)
                .map(|(now, up)| now.wrapping_sub(up)),
        );
        above = entry;
    }
    out.extend_from_slice(b"\nendobj\n6 0 obj\n");
    out.extend_from_slice(&stream(
        "/Type /XRef /Size 7 /Root 1 0 R /W [1 2 1] /Filter /BrotliDecode \
         /DecodeParms << /Predictor 12 /Columns 4 >>",
        &stored(&rows),
    ));
    out.extend_from_slice(format!("\nendobj\nstartxref\n{table}\n%%EOF\n").as_bytes());

    let bitmap = drawn("coded structure", out);
    let at = 30 * bitmap.stride + 30 * bitmap.components();
    assert_eq!(&bitmap.data[at..at + 3], &[51, 102, 204]);
}
