//! An annotation's text (FT-27.1): `Page::annotation_text` runs the text
//! device over exactly what `Page::render_annotation` draws — the normal
//! appearance in its `/AS` state, fitted onto `/Rect` by 12.5.5, clipped to
//! its `/BBox`, its names resolved in its own `/Resources` — and answers a
//! `TextPage` in page user space in logical order.
//!
//! Every page here is written out byte by byte, so each appearance and where
//! 12.5.5 puts it is visible in this file; the editor's own appearances are
//! made by `DocumentEditor` and read back through the facade.

mod written_support;

use std::sync::Arc;

use tinker_pdf::{Document, NotDrawn, RenderPartError, TextPage};
use tinker_pdf_cos::{CosDocument, DocumentEditor, ObjRef, WriteMode, WriteOptions};

/// The 27 subtypes `AnnotationKind` names but `/Popup`, each as `/Subtype`
/// spells it.
const SUBTYPES: [&str; 27] = [
    "Text",
    "Link",
    "FreeText",
    "Line",
    "Square",
    "Circle",
    "Polygon",
    "PolyLine",
    "Highlight",
    "Underline",
    "Squiggly",
    "StrikeOut",
    "Caret",
    "Stamp",
    "Ink",
    "FileAttachment",
    "Sound",
    "Movie",
    "Screen",
    "Widget",
    "PrinterMark",
    "TrapNet",
    "Watermark",
    "Redact",
    "3D",
    "Projection",
    "RichMedia",
];

/// A document of `objects`, numbered from one, the first its catalog.
fn pdf(objects: &[Vec<u8>]) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offsets = Vec::with_capacity(objects.len());
    for (index, object) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
        out.extend_from_slice(object);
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

/// A form XObject of box `[0 0 50 10]` drawing `content`, its font `/F0`
/// object 4.
fn appearance(content: &str) -> Vec<u8> {
    let mut out = format!(
        "<< /Type /XObject /Subtype /Form /BBox [0 0 50 10] \
         /Resources << /Font << /F0 4 0 R >> >> /Length {} >>\nstream\n",
        content.len()
    )
    .into_bytes();
    out.extend_from_slice(content.as_bytes());
    out.extend_from_slice(b"\nendstream");
    out
}

/// The appearance that writes `text` at 8 points, two units in and three up
/// in its box.
fn writing(text: &str) -> Vec<u8> {
    appearance(&format!("BT /F0 8 Tf 2 3 Td ({text}) Tj ET"))
}

/// Where annotation `at`'s `/Rect` starts: a grid of four columns, each
/// rectangle twice its appearance's box, 100 by 20.
fn corner(at: usize) -> (f64, f64) {
    (
        10.0 + 140.0 * (at % 4) as f64,
        740.0 - 40.0 * (at / 4) as f64,
    )
}

/// The annotations of [`page_of_every_kind`], in `/Annots` order after the
/// 27 subtypes: a pop-up, a hidden one, one of two states showing `/On`, and
/// one whose text is a marked sequence.
const POPUP: usize = 27;
const HIDDEN: usize = 28;
const STATES: usize = 29;
const MARKED: usize = 30;

/// The object number of annotation `at`'s appearance: annotations from 10,
/// each followed by its appearance.
fn appearance_object(at: usize) -> u32 {
    11 + 2 * at as u32
}

/// A page of 600 by 800 points whose content writes `Page` and whose
/// `/Annots` are one annotation of each subtype, each appearance writing
/// its subtype's name, then [`POPUP`], [`HIDDEN`], [`STATES`] and
/// [`MARKED`]. The two-state annotation's `/Off` appearance is the last
/// object.
fn page_of_every_kind() -> Vec<u8> {
    let count = MARKED + 1;
    let off_object = 10 + 2 * count;
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] \
             /Resources << /Font << /F0 4 0 R >> >> /Contents 5 0 R /Annots [{}] >>",
            (0..count)
                .map(|at| format!("{} 0 R", 10 + 2 * at))
                .collect::<Vec<_>>()
                .join(" ")
        )
        .into_bytes(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        {
            let content = "BT /F0 12 Tf 10 780 Td (Page) Tj ET";
            format!(
                "<< /Length {} >>\nstream\n{content}\nendstream",
                content.len()
            )
            .into_bytes()
        },
    ];
    // Objects 6 to 9 are unused, so annotation `at` is object 10 + 2 at.
    for _ in 6..10 {
        objects.push(b"null".to_vec());
    }
    for at in 0..count {
        let (x, y) = corner(at);
        let rect = format!("/Rect [{x} {y} {} {}]", x + 100.0, y + 20.0);
        let ap = appearance_object(at);
        let (subtype, extra, drawn) = match at {
            POPUP => ("Popup", String::new(), writing("Popup")),
            HIDDEN => ("Square", " /F 2".to_owned(), writing("Hidden")),
            STATES => (
                "Widget",
                format!(" /AS /On /AP << /N << /On {ap} 0 R /Off {off_object} 0 R >> >>"),
                writing("On state"),
            ),
            MARKED => (
                "Square",
                String::new(),
                appearance("/Span << /MCID 7 >> BDC BT /F0 8 Tf 2 3 Td (Marked) Tj ET EMC"),
            ),
            _ => {
                let subtype = SUBTYPES.get(at).copied().unwrap_or("Square");
                (subtype, String::new(), writing(subtype))
            }
        };
        let ap_entry = if at == STATES {
            String::new()
        } else {
            format!(" /AP << /N {ap} 0 R >>")
        };
        objects.push(
            format!("<< /Type /Annot /Subtype /{subtype} {rect}{ap_entry}{extra} >>").into_bytes(),
        );
        objects.push(drawn);
    }
    objects.push(writing("Off state"));
    pdf(&objects)
}

/// Whether two numbers agree to a billionth.
fn same(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

/// The one line of `text`, and its text.
#[track_caller]
fn one_line(text: &TextPage) -> String {
    let lines = text.lines();
    assert_eq!(lines.len(), 1, "{:?}", text.plain_text());
    lines[0].text.clone()
}

/// **Each subtype reads the text its appearance draws** (FT-27.1): one
/// annotation of each of the 27 subtypes but `/Popup`, each appearance
/// writing its subtype's name at 8 points two units in and three up a box
/// of 50 by 10 fitted onto a `/Rect` of 100 by 20, reads that name, its
/// first character's origin where 12.5.5 puts it — the rectangle's corner
/// and four and six points in — at 16 points. A pop-up and a hidden
/// annotation answer `AnnotationNotDrawn`, an index past the list
/// `NoSuchAnnotation`; a two-state appearance reads its `/AS` state alone; a
/// sequence the appearance opens is in the appearance stream; and
/// `page.text()` reads the page's own content and none of it.
#[test]
fn each_subtype_reads_the_text_its_appearance_draws() {
    let doc = Document::open(page_of_every_kind()).expect("it opens");
    let page = doc.page(0).expect("a page");
    assert_eq!(page.annotations().len(), MARKED + 1);

    for (at, subtype) in SUBTYPES.iter().enumerate() {
        let text = page
            .annotation_text(at)
            .unwrap_or_else(|e| panic!("{subtype}: {e}"));
        assert!(text.warnings.is_empty(), "{subtype}: {:?}", text.warnings);
        assert_eq!(one_line(&text), *subtype);
        let first = &text.lines()[0].chars[0];
        let (x, y) = corner(at);
        assert!(
            same(first.origin.0, x + 4.0) && same(first.origin.1, y + 6.0),
            "{subtype}: the first character at {:?}, not {:?}",
            first.origin,
            (x + 4.0, y + 6.0)
        );
        assert!(same(first.size, 16.0), "{subtype}: {}", first.size);
        assert_eq!(first.mcid, None);
    }

    for (at, why) in [(POPUP, NotDrawn::Popup), (HIDDEN, NotDrawn::Hidden)] {
        assert_eq!(
            page.annotation_text(at).err(),
            Some(RenderPartError::AnnotationNotDrawn { index: at, why })
        );
    }
    assert_eq!(
        page.annotation_text(MARKED + 1).err(),
        Some(RenderPartError::NoSuchAnnotation {
            index: MARKED + 1,
            count: MARKED + 1
        })
    );

    let states = page.annotation_text(STATES).expect("the /On state draws");
    assert_eq!(one_line(&states), "On state", "only the /AS state is read");

    let marked = page.annotation_text(MARKED).expect("it draws");
    assert_eq!(one_line(&marked), "Marked");
    // Packed `num << 16 | gen`, the generation 0.
    let stream = u64::from(appearance_object(MARKED)) << 16;
    for c in &marked.lines()[0].chars {
        assert_eq!(
            (c.mcid, c.stream),
            (Some(7), stream),
            "the sequence is the appearance stream's"
        );
    }

    assert_eq!(page.text().plain_text(), "Page\n", "the page's own text");
}

/// The bytes of a one-page file: the catalog with `catalog_extra` in it, the
/// page with `page_extra`, Helvetica as object 4, and `objects` from object
/// 5 on.
fn fixture(catalog_extra: &str, page_extra: &str, objects: &[&str]) -> Vec<u8> {
    let mut all = vec![
        format!("<< /Type /Catalog /Pages 2 0 R {catalog_extra} >>").into_bytes(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] \
             /Resources << /Font << /Helv 4 0 R >> >> {page_extra} >>"
        )
        .into_bytes(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
    ];
    all.extend(objects.iter().map(|o| o.as_bytes().to_vec()));
    pdf(&all)
}

/// The interactive form both writer's fixtures find their font in
/// (12.7.3.3): `/DR` naming Helvetica as `/Helv`.
const RESOURCES: &str = "/DR << /Font << /Helv 4 0 R >> >> /DA (/Helv 12 Tf 0 g)";

/// What `editor` saves, rewritten, held to the validate-on-save helper and
/// opened again.
fn saved(label: &str, original: &[u8], editor: &DocumentEditor) -> Document {
    let saved = editor.save(&WriteOptions {
        mode: WriteMode::Rewrite,
        ..WriteOptions::default()
    });
    written_support::rewritten(label, original, &saved);
    Document::open(saved).expect("the saved file opens")
}

/// **The writer's own appearances read back** (FT-27.1): a FreeText the
/// editor adds with no appearance, which it synthesises from `/Contents`,
/// and a text field `fill_field` fills, whose appearance it writes from the
/// value, each read back as the text the editor wrote, on the page and
/// inside the annotation's `/Rect`.
#[test]
fn the_writers_own_appearances_read_back() {
    // The FreeText: object 5, on no page's `/Annots` until it is added.
    let bytes = fixture(
        &format!("/AcroForm << /Fields [] {RESOURCES} >>"),
        "",
        &[
            "<< /Type /Annot /Subtype /FreeText /Rect [20 100 280 140] /BS << /W 0 >> \
           /DA (/Helv 12 Tf 0 g) /Contents (Written by the editor) >>",
        ],
    );
    let doc = Arc::new(CosDocument::open(bytes.clone()).expect("the fixture opens"));
    let dict = doc
        .get(ObjRef { num: 5, gen: 0 })
        .expect("object 5 is the annotation")
        .as_dict()
        .cloned()
        .expect("and it is a dictionary");
    let mut editor = DocumentEditor::new(Arc::clone(&doc));
    editor
        .add_annotation(0, dict)
        .expect("the annotation is added");
    let reopened = saved("a free text read back", &bytes, &editor);
    let page = reopened.page(0).expect("the page");
    assert!(page.annotations()[0].has_appearance, "it was given one");
    let text = page.annotation_text(0).expect("the FreeText draws");
    assert_eq!(text.plain_text(), "Written by the editor\n");
    inside(&text, (20.0, 100.0, 280.0, 140.0));
    assert_eq!(page.text().plain_text(), "", "the page's content has none");

    // The field: a text widget, filled.
    let bytes = fixture(
        &format!("/AcroForm << /Fields [5 0 R] {RESOURCES} >>"),
        "/Annots [5 0 R]",
        &[
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T (Name) /V () /Rect [10 10 200 40] \
           /F 4 /P 3 0 R /DA (/Helv 12 Tf 0 g) >>",
        ],
    );
    let mut editor = Document::open(bytes.clone()).expect("it opens").editor();
    editor
        .fill_field("Name", "Ada Lovelace")
        .expect("the field fills");
    let reopened = saved("a filled field read back", &bytes, &editor);
    let page = reopened.page(0).expect("the page");
    let text = page.annotation_text(0).expect("the field draws");
    assert_eq!(text.plain_text(), "Ada Lovelace\n");
    inside(&text, (10.0, 10.0, 200.0, 40.0));
}

/// Every character of `text` stands inside `rect`.
#[track_caller]
fn inside(text: &TextPage, (x0, y0, x1, y1): (f64, f64, f64, f64)) {
    for line in text.lines() {
        for c in &line.chars {
            let (ox, oy) = c.origin;
            assert!(
                ox >= x0 && ox <= x1 && oy >= y0 && oy <= y1,
                "{:?} at {:?} is outside {:?}",
                c.text,
                c.origin,
                (x0, y0, x1, y1)
            );
        }
    }
}
