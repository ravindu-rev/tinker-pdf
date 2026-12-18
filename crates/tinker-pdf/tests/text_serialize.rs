//! Structured text serialisation, held to its own output.
//!
//! The JSON is read back by the small strict parser in `text_support` —
//! hand-written, like the writer, because the tree carries no JSON crate and
//! none is wanted — so what is asserted is the *parsed* structure rather than
//! substrings of the text: a writer that forgot a comma or an escape fails to
//! parse here before any value is compared. The XML and HTML are checked for
//! the values the row names, fonts, sizes and boxes, on the same fixture.
//!
//! The fixture is `testdata/simple-text.pdf`: three pages, one line each,
//! Helvetica at 18 points on a 595 × 842 page.

mod text_support;

use std::sync::Arc;

use text_support::{parse, Json};
use tinker_pdf::{
    Document, PageFrame, Quad, TextBlock, TextChar, TextFormat, TextLine, TextPage, TextWarning,
    TextWriter, WriterOptions, WritingMode, TEXT_FORMAT_VERSION,
};

fn fixture() -> Document {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../testdata/simple-text.pdf"
    );
    Document::open(std::fs::read(path).expect("the fixture")).expect("it opens")
}

fn whole_document(doc: &Document, format: TextFormat) -> String {
    let mut writer = TextWriter::new(format);
    let mut out = String::new();
    for page in doc.pages() {
        writer.page(&page.text_frame(), &page.text());
        out.push_str(&writer.take());
    }
    out.push_str(&writer.finish());
    out
}

#[test]
fn the_fixture_serialises_with_its_font_sizes_and_boxes() {
    let doc = fixture();
    let json = whole_document(&doc, TextFormat::Json);
    let root = parse(&json).unwrap_or_else(|e| panic!("the JSON does not parse: {e}\n{json}"));

    assert_eq!(
        root.get("format").and_then(Json::str),
        Some("tinker-pdf/text")
    );
    assert_eq!(
        root.get("version").and_then(Json::num),
        Some(f64::from(TEXT_FORMAT_VERSION))
    );
    let pages = root.get("pages").and_then(Json::arr).expect("pages");
    assert_eq!(pages.len(), 3);

    for (i, page) in pages.iter().enumerate() {
        assert_eq!(page.get("index").and_then(Json::num), Some(i as f64));
        assert_eq!(numbers(page.get("box")), vec![0.0, 0.0, 595.0, 842.0]);
        assert_eq!(page.get("rotation").and_then(Json::num), Some(0.0));
        assert_eq!(
            page.get("warnings").and_then(Json::arr).map(<[_]>::len),
            Some(0)
        );

        let blocks = page.get("blocks").and_then(Json::arr).expect("blocks");
        assert_eq!(blocks.len(), 1);
        let lines = blocks[0].get("lines").and_then(Json::arr).expect("lines");
        assert_eq!(lines.len(), 1);
        let line = &lines[0];
        let want = format!("Tinker fixture, page {} of 3", i + 1);
        assert_eq!(line.get("text").and_then(Json::str), Some(want.as_str()));
        assert_eq!(line.get("wmode").and_then(Json::str), Some("horizontal"));
        assert_eq!(line.get("rtl"), Some(&Json::Bool(false)));
        assert_eq!(line.get("size").and_then(Json::num), Some(18.0));

        let spans = line.get("spans").and_then(Json::arr).expect("spans");
        assert_eq!(spans.len(), 1, "one font, one size, one span");
        let span = &spans[0];
        assert_eq!(span.get("font").and_then(Json::str), Some("Helvetica"));
        assert_eq!(span.get("size").and_then(Json::num), Some(18.0));
        assert_eq!(span.get("text").and_then(Json::str), Some(want.as_str()));

        // The span's box sits where the content stream put the text — at
        // x = 72 on the baseline y = 742 — and inside the page.
        let bbox = numbers(span.get("bbox"));
        assert_eq!(bbox.len(), 4);
        assert!((bbox[0] - 72.0).abs() < 1e-9, "{bbox:?}");
        assert!(bbox[1] < 742.0 && bbox[3] > 742.0, "{bbox:?}");
        assert!(bbox[2] > bbox[0] && bbox[2] <= 595.0, "{bbox:?}");

        let chars = span.get("chars").and_then(Json::arr).expect("chars");
        assert_eq!(chars.len(), want.chars().count());
        for c in chars {
            assert_eq!(numbers(c.get("quad")).len(), 8);
            assert_eq!(numbers(c.get("origin")).len(), 2);
        }
        let spelled: String = chars
            .iter()
            .filter_map(|c| c.get("c").and_then(Json::str))
            .collect();
        assert_eq!(spelled, want);
    }
}

#[test]
fn xml_and_html_carry_the_same_font_and_size() {
    let doc = fixture();
    let xml = whole_document(&doc, TextFormat::Xml);
    assert!(xml.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<document "));
    assert_eq!(xml.matches("<page ").count(), 3);
    assert_eq!(
        xml.matches("<span font=\"Helvetica\" size=\"18\" bbox=\"72 ")
            .count(),
        3,
        "{xml}"
    );
    assert!(xml.contains("<page index=\"2\" box=\"0 0 595 842\" rotation=\"0\">"));
    assert!(xml.trim_end().ends_with("</document>"));

    let html = whole_document(&doc, TextFormat::Html);
    assert!(html.starts_with("<!DOCTYPE html>"));
    assert_eq!(
        html.matches("<span data-font=\"Helvetica\" data-size=\"18\">Tinker fixture, page ")
            .count(),
        3,
        "{html}"
    );
    assert!(html.contains("style=\"width:595pt;height:842pt\""));
    // The line's box tops out at y = 756.4 in user space, which is 85.6
    // points below the top of an 842-point page in HTML's downward y.
    assert_eq!(
        html.matches("style=\"left:72pt;top:85.6pt;font-size:18pt\"")
            .count(),
        3,
        "{html}"
    );
}

/// JSON is the one lossless format, so it is held to that: hostile text and a
/// hostile font name come back from the parser exactly as they went in.
#[test]
fn hostile_text_round_trips_through_json_exactly() {
    let hostile =
        "\"\\/\u{0}\u{1}\u{8}\u{c}\n\r\t\u{1f}\u{7f}\u{2028}\u{2029}<&>'é\u{10FFFF}\u{1F600}";
    let font: Arc<str> = Arc::from("Evil\"}{\\Font\u{0}");
    let quad = Quad {
        ul: (0.0, 8.0),
        ur: (5.0, 8.0),
        ll: (0.0, -2.0),
        lr: (5.0, -2.0),
    };
    let page = TextPage::new(
        vec![TextBlock {
            quad,
            lines: vec![TextLine {
                chars: vec![TextChar {
                    flags: Default::default(),
                    inserted: false,
                    show: None,
                    text: hostile.to_string(),
                    quad,
                    size: 12.0,
                    origin: (0.0, 0.0),
                    mcid: None,
                    stream: 0,
                    font: Some(font.clone()),
                    stated: None,
                    artifact: false,
                    glyph: None,
                    lang: None,
                }],
                text: hostile.to_string(),
                quad,
                wmode: WritingMode::Vertical,
                rtl: true,
                size: 12.0,
            }],
            align: None,
        }],
        Default::default(),
        Vec::new(),
        vec![TextWarning::UnknownFont {
            name: hostile.to_string(),
        }],
    );
    let frame = PageFrame {
        index: 0,
        bounds: (0.0, 0.0, 10.0, 10.0),
        rotation: 0,
    };
    let json = page.serialize(TextFormat::Json, &frame);
    let root = parse(&json).unwrap_or_else(|e| panic!("the JSON does not parse: {e}\n{json}"));
    let page = &root.get("pages").and_then(Json::arr).expect("pages")[0];
    let line = &page.get("blocks").and_then(Json::arr).expect("blocks")[0]
        .get("lines")
        .and_then(Json::arr)
        .expect("lines")[0];
    assert_eq!(line.get("text").and_then(Json::str), Some(hostile));
    assert_eq!(line.get("wmode").and_then(Json::str), Some("vertical"));
    assert_eq!(line.get("rtl"), Some(&Json::Bool(true)));
    let span = &line.get("spans").and_then(Json::arr).expect("spans")[0];
    assert_eq!(span.get("font").and_then(Json::str), Some(&*font));
    assert_eq!(span.get("text").and_then(Json::str), Some(hostile));
    let warning = &page.get("warnings").and_then(Json::arr).expect("warnings")[0];
    assert_eq!(
        warning.get("kind").and_then(Json::str),
        Some("unknown-font")
    );
    assert_eq!(warning.get("name").and_then(Json::str), Some(hostile));
}

/// A page whose `/F0` is Helvetica invoking a form whose own `/F0` is a font
/// with a hostile name: each glyph reports the font of the scope it was shown
/// in — which is why the name travels with the glyph rather than being looked
/// up afterwards from a resource name — and the name survives the trip.
#[test]
fn a_forms_own_font_is_the_one_its_text_reports() {
    let page_stream = "BT /F0 10 Tf 10 150 Td (page) Tj ET /X0 Do";
    let form_stream = "BT /F0 12 Tf 10 100 Td (form) Tj ET";
    let bytes = format!(
        "%PDF-1.7\n\
         1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
         2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
         3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] \
         /Resources << /Font << /F0 4 0 R >> /XObject << /X0 6 0 R >> >> /Contents 5 0 R >>\nendobj\n\
         4 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n\
         5 0 obj\n<< /Length {} >>\nstream\n{page_stream}\nendstream\nendobj\n\
         6 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 200 200] \
         /Resources << /Font << /F0 7 0 R >> >> /Length {} >>\nstream\n{form_stream}\nendstream\nendobj\n\
         7 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Cour#22ier#3C#3E >>\nendobj\n\
         trailer\n<< /Size 8 /Root 1 0 R >>\n%%EOF\n",
        page_stream.len(),
        form_stream.len()
    );
    let doc = Document::open(bytes.into_bytes()).expect("it opens");
    let page = doc.page(0).expect("a page");
    let text = page.text();

    let fonts: Vec<(String, Option<String>)> = text
        .lines()
        .iter()
        .map(|l| {
            (
                l.text.clone(),
                l.chars
                    .first()
                    .and_then(|c| c.font.as_deref().map(str::to_string)),
            )
        })
        .collect();
    assert_eq!(
        fonts,
        vec![
            ("page".to_string(), Some("Helvetica".to_string())),
            ("form".to_string(), Some("Cour\"ier<>".to_string())),
        ]
    );

    let json = text.serialize(TextFormat::Json, &page.text_frame());
    let root = parse(&json).unwrap_or_else(|e| panic!("the JSON does not parse: {e}\n{json}"));
    let spans: Vec<(Option<String>, Option<f64>)> =
        root.get("pages").and_then(Json::arr).expect("pages")[0]
            .get("blocks")
            .and_then(Json::arr)
            .expect("blocks")
            .iter()
            .flat_map(|b| b.get("lines").and_then(Json::arr).unwrap_or_default())
            .flat_map(|l| l.get("spans").and_then(Json::arr).unwrap_or_default())
            .map(|s| {
                (
                    s.get("font").and_then(Json::str).map(str::to_string),
                    s.get("size").and_then(Json::num),
                )
            })
            .collect();
    assert_eq!(
        spans,
        vec![
            (Some("Helvetica".to_string()), Some(10.0)),
            (Some("Cour\"ier<>".to_string()), Some(12.0)),
        ]
    );
}

/// A one-page document drawing `content` with Helvetica as `/F0`, written
/// out by hand.
fn helvetica_page(content: &str) -> Document {
    let bytes = format!(
        "%PDF-1.7\n\
         1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
         2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
         3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] \
         /Resources << /Font << /F0 4 0 R >> >> /Contents 5 0 R >>\nendobj\n\
         4 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n\
         5 0 obj\n<< /Length {} >>\nstream\n{content}\nendstream\nendobj\n\
         trailer\n<< /Size 6 /Root 1 0 R >>\n%%EOF\n",
        content.len()
    );
    Document::open(bytes.into_bytes()).expect("it opens")
}

/// The value of the attribute `name` in `tag`, the text of a start tag from
/// after its element's name: its first attribute, or one after a space.
fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let open = tag.split('>').next()?;
    let key = format!("{name}=\"");
    let (at, _) = open
        .match_indices(&key)
        .find(|(at, _)| *at == 0 || open.get(..*at).is_some_and(|before| before.ends_with(' ')))?;
    let rest = open.get(at + key.len()..)?;
    rest.get(..rest.find('"')?)
}

/// Whether two boxes agree to the thousandth the writers write at.
fn same_box(written: &[f64], (x0, y0, x1, y1): (f64, f64, f64, f64)) -> bool {
    written.len() == 4
        && written
            .iter()
            .zip([x0, y0, x1, y1])
            .all(|(a, b)| (a - b).abs() <= 0.000_5 + 1e-9)
}

/// **Spans are one per showing operator when unmerged** (FT-17.10,
/// `docs/design/extraction-options.md`'s option 11): a line drawn by three
/// `Tj` in one font and size is one span by default and three with
/// `WriterOptions::unmerged_spans`, each the characters one operator drew,
/// with their box and their text, in JSON and XML, and their text in the
/// HTML, which writes no box for a span. Every character says which
/// operator drew it (`TextChar::show`), and the default writer is
/// `TextWriter::new`'s, to the byte.
#[test]
fn spans_are_one_per_showing_operator_when_unmerged() {
    let doc = helvetica_page("BT /F0 10 Tf 10 150 Td (One ) Tj (two ) Tj (three) Tj ET");
    let page = doc.page(0).expect("a page");
    let text = page.text();
    assert_eq!(text.plain_text(), "One two three\n", "one line");
    let line = text.lines()[0];
    let shows: Vec<Option<u32>> = line.chars.iter().map(|c| c.show).collect();
    let mut want = vec![Some(0); 4];
    want.extend([Some(1); 4]);
    want.extend([Some(2); 5]);
    assert_eq!(shows, want);

    // What each operator drew, and the box around it, from the page itself.
    let drawn: Vec<(String, (f64, f64, f64, f64))> = (0..3)
        .map(|operator| {
            let chars: Vec<&TextChar> = line
                .chars
                .iter()
                .filter(|c| c.show == Some(operator))
                .collect();
            let text: String = chars.iter().map(|c| c.text.as_str()).collect();
            let union = chars.iter().map(|c| c.quad.bounds()).fold(
                (
                    f64::INFINITY,
                    f64::INFINITY,
                    f64::NEG_INFINITY,
                    f64::NEG_INFINITY,
                ),
                |(a, b, c, d), (x0, y0, x1, y1)| (a.min(x0), b.min(y0), c.max(x1), d.max(y1)),
            );
            (text, union)
        })
        .collect();
    let texts: Vec<&str> = drawn.iter().map(|(text, _)| text.as_str()).collect();
    assert_eq!(texts, ["One ", "two ", "three"]);

    let write = |format: TextFormat, options: WriterOptions| {
        let mut writer = TextWriter::with_options(format, options);
        writer.page(&page.text_frame(), &text);
        writer.finish()
    };
    let unmerged = WriterOptions {
        unmerged_spans: true,
        ..WriterOptions::default()
    };
    for format in [TextFormat::Json, TextFormat::Xml, TextFormat::Html] {
        assert_eq!(
            write(format, WriterOptions::default()),
            text.serialize(format, &page.text_frame()),
            "{format:?}: the default is the writer's own"
        );
    }

    // JSON: the spans parsed back.
    for (options, spans) in [
        (WriterOptions::default(), vec![("One two three", None)]),
        (
            unmerged,
            drawn
                .iter()
                .map(|(text, union)| (text.as_str(), Some(*union)))
                .collect(),
        ),
    ] {
        let json = write(TextFormat::Json, options);
        let root = parse(&json).unwrap_or_else(|e| panic!("the JSON does not parse: {e}\n{json}"));
        let line = &root.get("pages").and_then(Json::arr).expect("pages")[0]
            .get("blocks")
            .and_then(Json::arr)
            .expect("blocks")[0]
            .get("lines")
            .and_then(Json::arr)
            .expect("lines")[0];
        let written = line.get("spans").and_then(Json::arr).expect("spans");
        assert_eq!(written.len(), spans.len(), "{options:?}");
        for (span, (want, union)) in written.iter().zip(&spans) {
            assert_eq!(span.get("text").and_then(Json::str), Some(*want));
            assert_eq!(span.get("font").and_then(Json::str), Some("Helvetica"));
            assert_eq!(span.get("size").and_then(Json::num), Some(10.0));
            if let Some(union) = union {
                let bbox = numbers(span.get("bbox"));
                assert!(
                    same_box(&bbox, *union),
                    "{want:?}: {bbox:?} against {union:?}"
                );
            }
        }
    }

    // XML: each span's start tag, its text and its box.
    let xml = write(TextFormat::Xml, WriterOptions::default());
    assert_eq!(xml.matches("<span ").count(), 1, "{xml}");
    let xml = write(TextFormat::Xml, unmerged);
    let tags: Vec<&str> = xml.split("<span ").skip(1).collect();
    assert_eq!(tags.len(), 3, "{xml}");
    for (tag, (want, union)) in tags.iter().zip(&drawn) {
        assert_eq!(attribute(tag, "text"), Some(want.as_str()), "{tag}");
        assert_eq!(attribute(tag, "font"), Some("Helvetica"), "{tag}");
        let bbox: Vec<f64> = attribute(tag, "bbox")
            .expect("a box")
            .split(' ')
            .map(|n| n.parse().expect("a number"))
            .collect();
        assert!(
            same_box(&bbox, *union),
            "{want:?}: {bbox:?} against {union:?}"
        );
    }

    // HTML: the spans' texts, in order.
    let spans_of = |html: &str| -> Vec<String> {
        html.split("<span ")
            .skip(1)
            .map(|span| {
                let inner = span.split_once('>').map_or("", |(_, rest)| rest);
                inner
                    .split("</span>")
                    .next()
                    .unwrap_or_default()
                    .to_string()
            })
            .collect()
    };
    assert_eq!(
        spans_of(&write(TextFormat::Html, WriterOptions::default())),
        ["One two three"]
    );
    assert_eq!(
        spans_of(&write(TextFormat::Html, unmerged)),
        ["One ", "two ", "three"]
    );
}

/// The two matrices [`image_blocks_are_written_when_kept`]'s page draws its
/// one image under: upright, and a quarter turn.
const PLACEMENTS: [[f64; 6]; 2] = [
    [40.0, 0.0, 0.0, 30.0, 100.0, 50.0],
    [0.0, 25.0, -20.0, 0.0, 200.0, 120.0],
];

/// The enclosing rectangle of the unit square through `[a b c d e f]`
/// (8.9.5.2): each corner `(u, v)` of the square is `(a·u + c·v + e,
/// b·u + d·v + f)`.
fn unit_square(matrix: [f64; 6]) -> (f64, f64, f64, f64) {
    let [a, b, c, d, e, f] = matrix;
    let corners = [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)]
        .map(|(u, v)| (a * u + c * v + e, b * u + d * v + f));
    let xs = corners.map(|(x, _)| x);
    let ys = corners.map(|(_, y)| y);
    (
        xs.iter().copied().fold(f64::INFINITY, f64::min),
        ys.iter().copied().fold(f64::INFINITY, f64::min),
        xs.iter().copied().fold(f64::NEG_INFINITY, f64::max),
        ys.iter().copied().fold(f64::NEG_INFINITY, f64::max),
    )
}

/// **Image blocks are written when kept** (FT-17.11,
/// `docs/design/extraction-options.md`'s option 10): a built page with a
/// line of text and one 2 × 3 image drawn under two matrices hands back
/// two image blocks, one a placement in content order, and a writer that
/// keeps image blocks writes both beside the text block — in JSON the
/// page's `images` after `blocks` and before `warnings`, in XML an `image`
/// element after the block and before the page's end, in HTML an `image`
/// box positioned at its box — each with its matrix, the image's size in
/// samples and a box that is its matrix's unit square, computed here. The
/// default writer writes none, to the byte what the page alone writes.
#[test]
fn image_blocks_are_written_when_kept() {
    let content = format!(
        "BT /F0 10 Tf 10 170 Td (Two pictures) Tj ET\n\
         q {} cm /Im0 Do Q\nq {} cm /Im0 Do Q",
        PLACEMENTS[0].map(|n| n.to_string()).join(" "),
        PLACEMENTS[1].map(|n| n.to_string()).join(" "),
    );
    let samples = "abcdef";
    let bytes = format!(
        "%PDF-1.7\n\
         1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
         2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
         3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] \
         /Resources << /Font << /F0 4 0 R >> /XObject << /Im0 6 0 R >> >> \
         /Contents 5 0 R >>\nendobj\n\
         4 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n\
         5 0 obj\n<< /Length {} >>\nstream\n{content}\nendstream\nendobj\n\
         6 0 obj\n<< /Type /XObject /Subtype /Image /Width 2 /Height 3 \
         /ColorSpace /DeviceGray /BitsPerComponent 8 /Length {} >>\n\
         stream\n{samples}\nendstream\nendobj\n\
         trailer\n<< /Size 7 /Root 1 0 R >>\n%%EOF\n",
        content.len(),
        samples.len(),
    );
    let doc = Document::open(bytes.into_bytes()).expect("it opens");
    let page = doc.page(0).expect("a page");
    let text = page.text();
    assert_eq!(text.plain_text(), "Two pictures\n");

    // The blocks: one a placement, in content order, each the image's size
    // and the placement's unit square — the placements `Page::images` lists.
    let blocks = page.image_blocks();
    assert_eq!(blocks.len(), 2);
    for (block, matrix) in blocks.iter().zip(PLACEMENTS) {
        assert_eq!(block.matrix, matrix);
        assert_eq!((block.width, block.height), (2, 3));
        assert_eq!(block.bbox, unit_square(matrix));
    }
    let listed = page.images();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].placements, PLACEMENTS);
    let boxes = PLACEMENTS.map(unit_square);
    assert_eq!(boxes[0], (100.0, 50.0, 140.0, 80.0));
    assert_eq!(boxes[1], (180.0, 120.0, 200.0, 145.0));

    let frame = page.text_frame();
    let write = |format: TextFormat, options: WriterOptions| {
        let mut writer = TextWriter::with_options(format, options);
        writer.page_with_images(&frame, &text, &blocks);
        writer.finish()
    };
    let kept = WriterOptions {
        image_blocks: true,
        ..WriterOptions::default()
    };

    // None by default, in any format: the page alone, to the byte.
    for format in [TextFormat::Json, TextFormat::Xml, TextFormat::Html] {
        let default = write(format, WriterOptions::default());
        assert_eq!(default, text.serialize(format, &frame), "{format:?}");
        for written in ["\"images\"", "<image", "class=\"image\""] {
            assert!(!default.contains(written), "{format:?}: {default}");
        }
    }

    // JSON: the page's members in the order fixed, and each image read back.
    let json = write(TextFormat::Json, kept);
    let root = parse(&json).unwrap_or_else(|e| panic!("the JSON does not parse: {e}\n{json}"));
    let written = &root.get("pages").and_then(Json::arr).expect("pages")[0];
    let Json::Object(members) = written else {
        panic!("a page is an object: {json}");
    };
    let keys: Vec<&str> = members.iter().map(|(key, _)| key.as_str()).collect();
    assert_eq!(
        keys,
        ["index", "box", "rotation", "blocks", "images", "warnings"]
    );
    assert_eq!(
        written.get("blocks").and_then(Json::arr).map(<[_]>::len),
        Some(1),
        "the text block alone"
    );
    let images = written.get("images").and_then(Json::arr).expect("images");
    assert_eq!(images.len(), 2);
    for ((image, matrix), bbox) in images.iter().zip(PLACEMENTS).zip(boxes) {
        assert!(same_box(&numbers(image.get("bbox")), bbox), "{json}");
        assert_eq!(numbers(image.get("matrix")), matrix);
        assert_eq!(image.get("width").and_then(Json::num), Some(2.0));
        assert_eq!(image.get("height").and_then(Json::num), Some(3.0));
    }

    // XML: two `image` elements after the block and before the page's end.
    let xml = write(TextFormat::Xml, kept);
    let tags: Vec<&str> = xml.split("<image ").skip(1).collect();
    assert_eq!(tags.len(), 2, "{xml}");
    assert!(
        xml.find("</block>") < xml.find("<image "),
        "after the block: {xml}"
    );
    for ((tag, matrix), bbox) in tags.iter().zip(PLACEMENTS).zip(boxes) {
        let read = |name: &str| -> Vec<f64> {
            attribute(tag, name)
                .unwrap_or_else(|| panic!("{name} in {tag}"))
                .split(' ')
                .map(|n| n.parse().expect("a number"))
                .collect()
        };
        assert!(same_box(&read("bbox"), bbox), "{tag}");
        assert_eq!(read("matrix"), matrix);
        assert_eq!(attribute(tag, "width"), Some("2"));
        assert_eq!(attribute(tag, "height"), Some("3"));
    }
    assert!(
        xml.contains("<image ") && xml.contains("/>\n</page>"),
        "{xml}"
    );

    // HTML: a box each after the block, in the page's downward y, which
    // stands 200 points tall.
    let html = write(TextFormat::Html, kept);
    let after_block = html.split("<div class=\"block\">").nth(1).expect("a block");
    for (x0, y0, x1, y1) in boxes {
        let div = format!(
            "<div class=\"image\" data-width=\"2\" data-height=\"3\" \
             style=\"left:{x0}pt;top:{}pt;width:{}pt;height:{}pt\"></div>",
            200.0 - y1,
            x1 - x0,
            y1 - y0
        );
        assert!(after_block.contains(&div), "{div} in {html}");
    }
    assert_eq!(html.matches("<div class=\"image\"").count(), 2, "{html}");
}

fn numbers(value: Option<&Json>) -> Vec<f64> {
    value
        .and_then(Json::arr)
        .map(|items| items.iter().filter_map(Json::num).collect())
        .unwrap_or_default()
}

/// The parser rejects what RFC 8259 rejects, so that "it parsed" means
/// something about the writer.
#[test]
fn the_parser_is_strict_where_the_writer_could_go_wrong() {
    for bad in [
        "{\"a\":1,}",
        "[1 2]",
        "\"raw\u{1}control\"",
        "\"bad \\x escape\"",
        "01",
        "1.",
        "\"\\ud800\"",
        "{\"a\":1} x",
        "NaN",
    ] {
        assert!(parse(bad).is_err(), "{bad:?} parsed");
    }
    assert_eq!(
        parse("{\"a\":[1,-2.5,true,null,\"\\u00e9\\ud83d\\ude00\"]}"),
        Ok(Json::Object(vec![(
            "a".to_string(),
            Json::Array(vec![
                Json::Number("1".to_string()),
                Json::Number("-2.5".to_string()),
                Json::Bool(true),
                Json::Null,
                Json::String("é\u{1F600}".to_string()),
            ])
        )]))
    );
}
