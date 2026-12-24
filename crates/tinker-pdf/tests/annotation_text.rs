//! An annotation's text (FT-27.1): `Page::annotation_text` runs the text
//! device over exactly what `Page::render_annotation` draws — the normal
//! appearance in its `/AS` state, fitted onto `/Rect` by 12.5.5, clipped to
//! its `/BBox`, its names resolved in its own `/Resources`, or in the page's where
//! it brings none — and answers a
//! `TextPage` in page user space in logical order.
//!
//! Every page here, and the subtype fixture page `annotation_support` holds
//! for this file and the determinism fingerprint, is written out byte by
//! byte, so each appearance and where 12.5.5 puts it is visible; the editor's
//! own appearances are made by `DocumentEditor` and read back through the
//! facade.

mod annotation_support;
mod written_support;

use std::sync::Arc;

use tinker_pdf::{Document, NotDrawn, RenderPartError, TextPage};
use tinker_pdf_cos::{CosDocument, DocumentEditor, ObjRef, WriteMode, WriteOptions};

use annotation_support::{
    appearance_object, corner, page_of_every_kind, pdf, HIDDEN, MARKED, POPUP, STATES, SUBTYPES,
};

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

/// An appearance that brings no resources shows its text in the fonts of the page (7.8.3).
#[test]
fn an_appearance_that_brings_no_resources_reads_in_the_fonts_of_the_page() {
    let content = "BT /Helv 12 Tf 5 5 Td (In the font of the page) Tj ET";
    let form = format!(
        "<< /Type /XObject /Subtype /Form /BBox [0 0 200 20] /Length {} >>\nstream\n{content}\n\
         endstream",
        content.len()
    );
    let stamp = "<< /Type /Annot /Subtype /Stamp /Rect [20 100 220 120] /AP << /N 6 0 R >> >>";
    let bytes = fixture("", "/Annots [5 0 R]", &[stamp, &form]);
    let document = Document::open(bytes).expect("it opens");
    let page = document.page(0).expect("a page");
    let text = page.annotation_text(0).expect("it draws");
    assert!(text.warnings.is_empty(), "{:?}", text.warnings);
    assert_eq!(text.plain_text(), "In the font of the page\n");
    inside(&text, (20.0, 100.0, 220.0, 120.0));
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
