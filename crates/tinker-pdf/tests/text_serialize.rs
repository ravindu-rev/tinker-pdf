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
    TextWriter, WritingMode, TEXT_FORMAT_VERSION,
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
                    inserted: false,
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
                }],
                text: hostile.to_string(),
                quad,
                wmode: WritingMode::Vertical,
                rtl: true,
                size: 12.0,
            }],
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
