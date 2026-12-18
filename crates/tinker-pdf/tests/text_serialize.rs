//! Structured text serialisation, held to its own output.
//!
//! The JSON is read back by the small strict parser in `text_support` —
//! hand-written, like the writer, because the tree carries no JSON crate and
//! none is wanted — so what is asserted is the *parsed* structure rather than
//! substrings of the text: a writer that forgot a comma or an escape fails to
//! parse here before any value is compared. The XML and HTML are checked for
//! the values the row names, fonts, sizes and boxes, on the same fixture; the
//! fields the text model adds are read back from all three formats, the XML
//! and the HTML by `tinker-pdf-xml`'s readers, on a page built for them.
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
    // The font and the size, then the flags the span's characters share,
    // which a span carries itself (`docs/design/structured-text.md`, "The
    // format"): the fixture's glyphs are filled.
    assert_eq!(
        html.matches(
            "<span data-font=\"Helvetica\" data-size=\"18\" data-flags=\"filled\">\
             Tinker fixture, page "
        )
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

// ---- the model's fields (FT-18.11) -------------------------------------------

/// The names a character's flags are written by, in their order
/// (`docs/design/structured-text.md`, "The format"); `inserted` follows them.
const CHAR_NAMES: [(tinker_pdf::CharFlags, &str); 8] = [
    (tinker_pdf::CharFlags::FILLED, "filled"),
    (tinker_pdf::CharFlags::STROKED, "stroked"),
    (tinker_pdf::CharFlags::BOLD, "bold"),
    (tinker_pdf::CharFlags::SYNTHETIC_BOLD, "synthetic-bold"),
    (tinker_pdf::CharFlags::CLIPPED, "clipped"),
    (tinker_pdf::CharFlags::CLIP_UNKNOWN, "clip-unknown"),
    (tinker_pdf::CharFlags::UNDERLINE, "underline"),
    (tinker_pdf::CharFlags::STRIKE_OUT, "strike-out"),
];

/// The names a vector block's flags are written by, in their order.
const VECTOR_NAMES: [(tinker_pdf::VectorFlags, &str); 9] = [
    (tinker_pdf::VectorFlags::FILLED, "filled"),
    (tinker_pdf::VectorFlags::STROKED, "stroked"),
    (tinker_pdf::VectorFlags::RECTANGLE, "rectangle"),
    (tinker_pdf::VectorFlags::RULE, "rule"),
    (tinker_pdf::VectorFlags::UNDERLINE, "underline"),
    (tinker_pdf::VectorFlags::STRIKE_OUT, "strike-out"),
    (tinker_pdf::VectorFlags::HIGHLIGHT, "highlight"),
    (tinker_pdf::VectorFlags::ARTIFACT, "artifact"),
    (tinker_pdf::VectorFlags::CLIP_UNKNOWN, "clip-unknown"),
];

/// A box, `(x0, y0, x1, y1)`.
type Rect = (f64, f64, f64, f64);

/// What a written page says of the fields the model adds, read back: each
/// block's alignment; each span's language and how many characters it
/// holds; each character's text, its flags and its language, its own or its
/// span's, the empty tag read as none; each vector block's box, flags and
/// the block it stands after; and each warning's kind, with how many were
/// drawn for the cap's.
#[derive(Debug, Default)]
struct Fields {
    aligns: Vec<Option<String>>,
    spans: Vec<(Option<String>, usize)>,
    chars: Vec<(String, Vec<String>, Option<String>)>,
    vectors: Vec<(Rect, Vec<String>, Option<usize>)>,
    warnings: Vec<(String, Option<usize>)>,
}

/// A language as read: none where the tag is empty, which says the language
/// is unknown (XML 1.0 §2.12).
fn language(tag: Option<&str>) -> Option<String> {
    tag.filter(|tag| !tag.is_empty()).map(str::to_owned)
}

/// A space-separated list of names, as XML and HTML write flags.
fn names(list: Option<&str>) -> Vec<String> {
    list.map(|list| list.split_ascii_whitespace().map(str::to_owned).collect())
        .unwrap_or_default()
}

/// A JSON array of strings, as JSON writes flags.
fn json_names(value: Option<&Json>) -> Vec<String> {
    value
        .and_then(Json::arr)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

/// A count as JSON writes it: a whole number.
fn json_count(value: Option<&Json>) -> Option<usize> {
    value.and_then(Json::num).map(|n| {
        assert!(n >= 0.0 && n.fract() == 0.0, "a count: {n}");
        n as usize
    })
}

/// A box as JSON and XML write it, four numbers.
fn rect(values: &[f64]) -> Rect {
    assert_eq!(values.len(), 4, "a box: {values:?}");
    (values[0], values[1], values[2], values[3])
}

/// The one page of a JSON document, read back.
fn read_json(text: &str) -> Fields {
    let root = parse(text).unwrap_or_else(|e| panic!("the JSON does not parse: {e}\n{text}"));
    let pages = root.get("pages").and_then(Json::arr).expect("pages");
    assert_eq!(pages.len(), 1);
    let page = &pages[0];
    let mut read = Fields::default();
    for block in page.get("blocks").and_then(Json::arr).expect("blocks") {
        read.aligns
            .push(block.get("align").and_then(Json::str).map(str::to_owned));
        for line in block.get("lines").and_then(Json::arr).expect("lines") {
            for span in line.get("spans").and_then(Json::arr).expect("spans") {
                let lang = span.get("lang").and_then(Json::str);
                let chars = span.get("chars").and_then(Json::arr).expect("chars");
                read.spans.push((language(lang), chars.len()));
                for c in chars {
                    read.chars.push((
                        c.get("c").and_then(Json::str).expect("c").to_owned(),
                        json_names(c.get("flags")),
                        language(c.get("lang").and_then(Json::str).or(lang)),
                    ));
                }
            }
        }
    }
    for vector in page.get("vectors").and_then(Json::arr).unwrap_or_default() {
        read.vectors.push((
            rect(&numbers(vector.get("bbox"))),
            json_names(vector.get("flags")),
            json_count(vector.get("after")),
        ));
    }
    for warning in page.get("warnings").and_then(Json::arr).expect("warnings") {
        read.warnings.push((
            warning
                .get("kind")
                .and_then(Json::str)
                .expect("a kind")
                .to_owned(),
            json_count(warning.get("drawn")),
        ));
    }
    read
}

/// The one page of an XML document, read back with `tinker-pdf-xml`'s
/// reader, `xml:lang` by its namespace.
fn read_xml(text: &str) -> Fields {
    use tinker_pdf_xml::{Event, Limits, Source, XML_NAMESPACE};
    let source = Source::new(text.as_bytes()).expect("the XML reads");
    let mut read = Fields::default();
    let mut span_lang: Option<String> = None;
    for event in source.reader(&Limits::DEFAULT) {
        let Event::Start(element) = event.expect("well formed") else {
            continue;
        };
        let value = |key: &str| element.attribute(None, key);
        let lang = element.attribute(Some(XML_NAMESPACE), "lang");
        let numbers = |key: &str| -> Vec<f64> {
            value(key)
                .map(|list| {
                    list.split(' ')
                        .map(|n| n.parse().expect("a number"))
                        .collect()
                })
                .unwrap_or_default()
        };
        match element.local() {
            "block" => read.aligns.push(value("align").map(str::to_owned)),
            "span" => {
                span_lang = lang.map(str::to_owned);
                read.spans.push((language(lang), 0));
            }
            "char" => {
                if let Some((_, count)) = read.spans.last_mut() {
                    *count += 1;
                }
                read.chars.push((
                    value("c").expect("c").to_owned(),
                    names(value("flags")),
                    language(lang.or(span_lang.as_deref())),
                ));
            }
            "vector" => read.vectors.push((
                rect(&numbers("bbox")),
                names(value("flags")),
                value("after").map(|n| n.parse().expect("a count")),
            )),
            "warning" => read.warnings.push((
                value("kind").expect("a kind").to_owned(),
                value("drawn").map(|n| n.parse().expect("a count")),
            )),
            _ => {}
        }
    }
    read
}

/// The element children of `node`, with their elements.
fn html_children(
    document: &tinker_pdf_xml::html::Document,
    node: usize,
) -> Vec<(usize, &tinker_pdf_xml::html::Element)> {
    document
        .node(node)
        .map(|n| {
            n.children
                .iter()
                .filter_map(|at| Some((*at, document.node(*at)?.element()?)))
                .collect()
        })
        .unwrap_or_default()
}

/// Whether `element` is a `div` of `class`.
fn is_div(element: &tinker_pdf_xml::html::Element, class: &str) -> bool {
    element.name == "div" && element.attribute("class") == Some(class)
}

/// The text content of `node`'s subtree.
fn html_text(document: &tinker_pdf_xml::html::Document, node: usize, out: &mut String) {
    use tinker_pdf_xml::html::NodeData;
    let Some(n) = document.node(node) else {
        return;
    };
    for at in &n.children {
        match document.node(*at).map(|child| &child.data) {
            Some(NodeData::Text(text)) => out.push_str(text),
            Some(NodeData::Element(_)) => html_text(document, *at, out),
            _ => {}
        }
    }
}

/// A length a `style` attribute gives `property`, in points.
fn style_points(element: &tinker_pdf_xml::html::Element, property: &str) -> f64 {
    let style = element.attribute("style").expect("a style");
    style
        .split(';')
        .find_map(|declaration| {
            let (name, value) = declaration.split_once(':')?;
            (name == property).then(|| value.strip_suffix("pt").expect("points"))
        })
        .unwrap_or_else(|| panic!("{property} in {style}"))
        .parse()
        .expect("a number")
}

/// The one page of an HTML document, read back with `tinker-pdf-xml`'s HTML
/// parser: each span's characters split out of its runs by `texts`, the
/// characters' texts in order, each run's flags and language its own where
/// it states them and its span's where it does not; a vector's box from its
/// position in the page `bounds` sets.
fn read_html(text: &str, texts: &[String], bounds: Rect) -> Fields {
    use tinker_pdf_xml::html::{self, NodeData};
    let document = html::parse(text, &tinker_pdf_xml::Limits::DEFAULT);
    assert!(document.stopped().is_none(), "the HTML parses");
    let mut read = Fields::default();
    let mut texts = texts.iter();
    let mut find = vec![document.root()];
    let mut page = None;
    while let Some(at) = find.pop() {
        for (child, element) in html_children(&document, at) {
            if is_div(element, "page") {
                page = Some(child);
            }
            find.push(child);
        }
    }
    let page = page.expect("a page");
    for (block_at, block) in html_children(&document, page) {
        if is_div(block, "vector") {
            let (left, top) = (style_points(block, "left"), style_points(block, "top"));
            let (width, height) = (style_points(block, "width"), style_points(block, "height"));
            let (x0, y1) = (bounds.0 + left, bounds.3 - top);
            read.vectors.push((
                (x0, y1 - height, x0 + width, y1),
                names(block.attribute("data-flags")),
                block
                    .attribute("data-after")
                    .map(|n| n.parse().expect("a count")),
            ));
            continue;
        }
        if !is_div(block, "block") {
            continue;
        }
        read.aligns
            .push(block.attribute("data-align").map(str::to_owned));
        for (line_at, _) in html_children(&document, block_at) {
            for (span_at, span) in html_children(&document, line_at) {
                let flags = names(span.attribute("data-flags"));
                let lang = span.attribute("lang");
                // The span's runs: its bare text with its own flags and
                // language, each nested span with what it states.
                let mut runs: Vec<(String, Vec<String>, Option<String>)> = Vec::new();
                for child in &document.node(span_at).expect("a node").children {
                    match document.node(*child).map(|n| &n.data) {
                        Some(NodeData::Text(text)) => {
                            runs.push((text.clone(), flags.clone(), language(lang)));
                        }
                        Some(NodeData::Element(run)) => {
                            let mut text = String::new();
                            html_text(&document, *child, &mut text);
                            runs.push((
                                text,
                                run.attribute("data-flags")
                                    .map_or_else(|| flags.clone(), |own| names(Some(own))),
                                language(run.attribute("lang").or(lang)),
                            ));
                        }
                        _ => {}
                    }
                }
                let mut count = 0;
                for (mut text, flags, lang) in runs {
                    while !text.is_empty() {
                        let c = texts.next().expect("a character for the run's text");
                        let rest = text
                            .strip_prefix(c.as_str())
                            .unwrap_or_else(|| panic!("{c:?} at the start of {text:?}"))
                            .to_owned();
                        read.chars.push((c.clone(), flags.clone(), lang.clone()));
                        count += 1;
                        text = rest;
                    }
                }
                read.spans.push((language(lang), count));
            }
        }
    }
    read
}

/// The vector blocks of a model in the order a walk visits them.
#[derive(Default)]
struct Visited(Vec<tinker_pdf::VectorBlock>);

impl tinker_pdf::TextWalker for Visited {
    fn begin_vector(&mut self, vector: &tinker_pdf::VectorBlock) -> tinker_pdf::Walk {
        self.0.push(*vector);
        tinker_pdf::Walk::Continue
    }
}

/// What a page's model holds of the fields the writers add, as the format
/// writes it: each character's flags by name, `inserted` last, and its
/// language, the empty tag none; each block's alignment by its keyword;
/// each vector block, in the order a walk visits it, its flags by name; and
/// the model's warnings after the text's.
fn held(model: &tinker_pdf::TextModel) -> Fields {
    use tinker_pdf::{Alignment, ModelWarning, TextWarning};
    assert_eq!(model.pages.len(), 1);
    let page = &model.pages[0];
    let mut fields = Fields::default();
    for block in page.text.blocks() {
        fields.aligns.push(block.align.map(|align| {
            match align {
                Alignment::Left => "left",
                Alignment::Right => "right",
                Alignment::Center => "center",
                Alignment::Justify => "justify",
            }
            .to_owned()
        }));
        for line in &block.lines {
            for c in &line.chars {
                let mut flags: Vec<String> = CHAR_NAMES
                    .iter()
                    .filter(|(flag, _)| c.flags.contains(*flag))
                    .map(|(_, name)| (*name).to_owned())
                    .collect();
                if c.inserted {
                    flags.push("inserted".to_owned());
                }
                fields
                    .chars
                    .push((c.text.clone(), flags, language(c.lang.as_deref())));
            }
        }
    }
    let mut visited = Visited::default();
    model.walk(&mut visited);
    for vector in visited.0 {
        let flags = VECTOR_NAMES
            .iter()
            .filter(|(flag, _)| vector.flags.contains(*flag))
            .map(|(_, name)| (*name).to_owned())
            .collect();
        fields.vectors.push((vector.bbox, flags, vector.after));
    }
    for warning in &page.text.warnings {
        let kind = match warning {
            TextWarning::UnknownFont { .. } => "unknown-font",
            TextWarning::UnmappedCode { .. } => "unmapped-code",
        };
        fields.warnings.push((kind.to_owned(), None));
    }
    for warning in &page.warnings {
        match warning {
            ModelWarning::TooManyVectorBlocks { drawn } => fields
                .warnings
                .push(("too-many-vector-blocks".to_owned(), Some(*drawn))),
        }
    }
    fields
}

/// `read`, a format's reading of `held`'s model, holds each field as the
/// model does: the boxes to `tolerance`, what the format writes them to.
fn holds(label: &str, read: &Fields, held: &Fields, model: &tinker_pdf::TextModel, tolerance: f64) {
    assert_eq!(read.aligns, held.aligns, "{label}: the blocks' alignments");
    assert_eq!(read.chars, held.chars, "{label}: the characters");
    // A span's language is its first character's.
    let chars: Vec<&TextChar> = model.pages[0]
        .text
        .blocks()
        .iter()
        .flat_map(|block| &block.lines)
        .flat_map(|line| &line.chars)
        .collect();
    let mut first = 0;
    for (lang, count) in &read.spans {
        assert!(*count > 0, "{label}: a span of no character");
        assert_eq!(
            *lang,
            language(chars[first].lang.as_deref()),
            "{label}: the language of the span from character {first}"
        );
        first += count;
    }
    assert_eq!(first, chars.len(), "{label}: every character in a span");
    assert_eq!(
        read.vectors.len(),
        held.vectors.len(),
        "{label}: {:?}",
        read.vectors
    );
    for (at, (read, held)) in read.vectors.iter().zip(&held.vectors).enumerate() {
        let ((x0, y0, x1, y1), (e0, f0, e1, f1)) = (read.0, held.0);
        let close = |a: f64, b: f64| (a - b).abs() <= tolerance + 1e-9;
        assert!(
            close(x0, e0) && close(y0, f0) && close(x1, e1) && close(y1, f1),
            "{label}: vector {at}: {read:?} against {held:?}"
        );
        assert_eq!((&read.1, read.2), (&held.1, held.2), "{label}: vector {at}");
    }
}

/// The page [`the_new_fields_round_trip_in_all_three_formats`] builds, with
/// its paths or without: Helvetica as `/F1` and Helvetica-Bold as `/F2`, on
/// a page 500 by 300 points whose catalog states no language.
fn every_field_page(paths: bool) -> Vec<u8> {
    let text = [
        // A highlight, painted before the text it covers, the colour put back.
        ("1 1 0 rg 18 238 52 16 re f 0 g", true),
        ("BT /F1 12 Tf 20 240 Td (marked) Tj ET", false),
        // A word underlined and one struck out, the rules after them.
        ("BT /F1 12 Tf 100 240 Td (under) Tj ET", false),
        ("100 237.5 30 1 re f", true),
        ("BT /F1 12 Tf 200 240 Td (struck) Tj ET", false),
        ("200 243 30 1 re f", true),
        // Stroked text, a thick stroke over the fill and a bold face.
        (
            "BT /F1 10 Tf 0.2 w 20 200 Td 2 Tr (thick) Tj 60 0 Td 1 Tr (hollow) Tj 0 Tr ET",
            false,
        ),
        ("BT /F2 12 Tf 200 200 Td (bold) Tj ET", false),
        // One word inside a rectangular clip and one outside it.
        (
            "q 300 150 60 40 re W n BT /F1 12 Tf 310 160 Td (in) Tj 100 0 Td (out) Tj ET Q",
            false,
        ),
        // A word, and a filled square, under a triangle's clip.
        (
            "q 20 100 m 140 100 l 80 160 l h W n BT /F1 12 Tf 50 110 Td (tri) Tj ET",
            false,
        ),
        ("70 125 10 10 re f", true),
        ("Q", false),
        // An inserted space: a gap of half an em with no space drawn.
        ("BT /F1 12 Tf 200 120 Td [(gap) -500 (here)] TJ ET", false),
        // A block of two lines set left, the languages changing inside
        // its spans: none, then German; French, then none, then the empty
        // tag.
        (
            "BT /F1 12 Tf 200 60 Td (one ) Tj /Span << /Lang (de) >> BDC (zwei) Tj EMC ET",
            false,
        ),
        (
            "BT /F1 12 Tf 200 46 Td /Span << /Lang (fr) >> BDC (trois ) Tj EMC (four ) Tj \
             /Span << /Lang () >> BDC (cinq) Tj EMC (longer) Tj ET",
            false,
        ),
        // A stroked rectangle, an artifact's rule and a filled curve.
        ("1 w 300 20 50 20 re S", true),
        ("/Artifact BMC 1 w 400 30 m 480 30 l S EMC", true),
        ("400 200 m 420 260 440 260 460 200 c f", true),
    ];
    let content: Vec<&str> = text
        .iter()
        .filter(|(_, path)| paths || !path)
        .map(|(piece, _)| *piece)
        .collect();
    let content = content.join("\n");
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 500 300] \
         /Resources << /Font << /F1 5 0 R /F2 6 0 R >> >> /Contents 4 0 R >>"
            .to_owned(),
        format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>"
            .to_owned(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>"
            .to_owned(),
    ];
    let mut out = String::from("%PDF-1.7\n");
    for (index, object) in objects.iter().enumerate() {
        out.push_str(&format!("{} 0 obj\n{object}\nendobj\n", index + 1));
    }
    out.push_str(&format!(
        "trailer\n<< /Size {} /Root 1 0 R >>\n%%EOF\n",
        objects.len() + 1
    ));
    out.into_bytes()
}

/// The model of the one page of `bytes`, spaces inserted.
fn page_model(bytes: Vec<u8>) -> tinker_pdf::TextModel {
    let doc = Document::open(bytes).expect("it opens");
    let options = tinker_pdf::ModelOptions {
        text: tinker_pdf::TextOptions {
            insert_spaces: true,
            ..tinker_pdf::TextOptions::default()
        },
        ..tinker_pdf::ModelOptions::default()
    };
    doc.text_model(0..1, &options)
}

/// **The new fields round-trip in all three formats** (FT-18.11,
/// `docs/design/structured-text.md`, "The format"): a built page whose
/// characters carry every flag, `inserted` among them, whose spans change
/// language inside them — to a language, from one to none, and to the empty
/// tag — with a block set left among its blocks and each kind of vector
/// block among its paths, written by `TextModel::write` as JSON, XML and
/// HTML and read back, the JSON by the strict parser and the XML and HTML by
/// `tinker-pdf-xml`'s readers, holds each new field as the model does: each
/// character's flags and language, its own or its span's; each span's
/// language, its first character's; each block's alignment; and each vector
/// block's box, flags and place, in the order a walk visits them. A page past
/// `MAX_VECTOR_BLOCKS` writes the cap's warning in JSON and XML. A
/// `TextWriter` walking a model writes what `TextModel::write` does, and for
/// a page with no vector block what `TextWriter::page` writes of its text, to
/// the byte; `TEXT_FORMAT_VERSION` is 1.
#[test]
fn the_new_fields_round_trip_in_all_three_formats() {
    use tinker_pdf::{Alignment, CharFlags, VectorFlags};
    assert_eq!(TEXT_FORMAT_VERSION, 1);
    let model = page_model(every_field_page(true));
    let page = &model.pages[0];

    // The page holds what the test is about: every flag, inserted spaces,
    // a block with an alignment, a span with two languages and every kind
    // of vector block.
    let chars: Vec<&TextChar> = page
        .text
        .blocks()
        .iter()
        .flat_map(|block| &block.lines)
        .flat_map(|line| &line.chars)
        .collect();
    for (flag, name) in CHAR_NAMES {
        assert!(
            chars.iter().any(|c| c.flags.contains(flag)),
            "no character is {name}: {:?}",
            page.text.plain_text()
        );
    }
    assert!(chars.iter().any(|c| c.inserted), "no space was inserted");
    assert!(chars.iter().any(|c| c.flags == CharFlags::default()));
    assert!(
        page.text
            .blocks()
            .iter()
            .any(|block| block.align == Some(Alignment::Left)),
        "no block is set left: {:?}",
        page.text
            .blocks()
            .iter()
            .map(|block| block.align)
            .collect::<Vec<_>>()
    );
    for (flag, name) in VECTOR_NAMES {
        assert!(
            page.vectors.iter().any(|v| v.flags.contains(flag)),
            "no vector block is {name}: {:?}",
            page.vectors
        );
    }
    let langs: Vec<Option<&str>> = chars.iter().map(|c| c.lang.as_deref()).collect();
    for lang in [None, Some("de"), Some("fr"), Some("")] {
        assert!(langs.contains(&lang), "{lang:?} in {langs:?}");
    }
    assert!(page.vectors.iter().any(|v| v.after.is_none()));
    assert!(page.vectors.iter().any(|v| v.after.is_some()));
    assert!(page
        .vectors
        .iter()
        .all(|v| v.flags != VectorFlags::default()));

    let expected = held(&model);
    let texts: Vec<String> = expected.chars.iter().map(|(c, _, _)| c.clone()).collect();
    let json = model.write(TextFormat::Json);
    holds("json", &read_json(&json), &expected, &model, 0.0005);
    let xml = model.write(TextFormat::Xml);
    holds("xml", &read_xml(&xml), &expected, &model, 0.0005);
    let html = model.write(TextFormat::Html);
    // Positions in HTML are two numbers written to a thousandth each.
    holds(
        "html",
        &read_html(&html, &texts, page.frame.bounds),
        &expected,
        &model,
        0.001,
    );
    // Some span holds characters of two languages, and a character in one
    // reads back with its own: the reading above read it.
    let spanning = read_json(&json).spans.len() < expected.chars.len();
    assert!(spanning, "the spans are more than single characters");
    assert!(
        json.contains("\"lang\":\"de\"") && json.contains("\"lang\":\"\""),
        "a character's own language, and none in a span that has one: {json}"
    );

    // The page's members in their order, the vectors after the blocks.
    let root = parse(&json).expect("it parses");
    let Json::Object(members) = &root.get("pages").and_then(Json::arr).expect("pages")[0] else {
        panic!("a page is an object");
    };
    let keys: Vec<&str> = members.iter().map(|(key, _)| key.as_str()).collect();
    assert_eq!(
        keys,
        ["index", "box", "rotation", "blocks", "vectors", "warnings"]
    );

    // A writer walking the model writes what the model writes.
    for format in [TextFormat::Json, TextFormat::Xml, TextFormat::Html] {
        let mut writer = TextWriter::new(format);
        model.walk(&mut writer);
        assert_eq!(writer.finish(), model.write(format), "{format:?}");
    }

    // A page with no vector block is written as its text is.
    let plain = page_model(every_field_page(false));
    let page = &plain.pages[0];
    assert!(page.vectors.is_empty() && page.warnings.is_empty());
    for format in [TextFormat::Json, TextFormat::Xml, TextFormat::Html] {
        let mut writer = TextWriter::new(format);
        writer.page(&page.frame, &page.text);
        assert_eq!(plain.write(format), writer.finish(), "{format:?}");
    }

    // Past the cap, the page keeps no vector block and says how many it
    // painted, in JSON and XML; HTML writes no warning.
    let mut content = String::from("BT /F1 12 Tf 10 10 Td (Squares) Tj ET\n");
    for at in 0..=tinker_pdf::MAX_VECTOR_BLOCKS {
        let (x, y) = (20 + (at % 128) * 4, 30 + (at / 128) * 4);
        content.push_str(&format!("{x} {y} 3 3 re f\n"));
    }
    let squares = format!(
        "%PDF-1.7\n\
         1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
         2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
         3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 600] \
         /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>\nendobj\n\
         4 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n\
         5 0 obj\n<< /Length {} >>\nstream\n{content}\nendstream\nendobj\n\
         trailer\n<< /Size 6 /Root 1 0 R >>\n%%EOF\n",
        content.len()
    );
    let past = page_model(squares.into_bytes());
    let drawn = tinker_pdf::MAX_VECTOR_BLOCKS + 1;
    let expected = held(&past);
    assert_eq!(
        expected.warnings,
        [("too-many-vector-blocks".to_owned(), Some(drawn))]
    );
    holds(
        "json",
        &read_json(&past.write(TextFormat::Json)),
        &expected,
        &past,
        0.0005,
    );
    holds(
        "xml",
        &read_xml(&past.write(TextFormat::Xml)),
        &expected,
        &past,
        0.0005,
    );
    assert_eq!(
        read_json(&past.write(TextFormat::Json)).warnings,
        expected.warnings
    );
    assert_eq!(
        read_xml(&past.write(TextFormat::Xml)).warnings,
        expected.warnings
    );
    let html = past.write(TextFormat::Html);
    assert!(!html.contains("too-many-vector-blocks") && !html.contains("class=\"vector\""));
}
