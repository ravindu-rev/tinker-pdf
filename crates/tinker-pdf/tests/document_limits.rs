//! What a caller holds one document to ([`OpenOptions::limits`]): each limit by a document
//! that it stops and that the engine's own cap lets through, and, where it may be more than
//! that, by one that the cap stops and a higher value lets through.
//!
//! `bounds_ledger.rs` holds the limits to the caps and to their ceilings;
//! `docs/design/resource-exhaustion.md`, "Limits a caller sets", is the design.

#![cfg(feature = "full")]

mod limit_cases;
mod limits_support;
mod written_support;

use std::collections::BTreeSet;
use std::sync::Arc;

use limit_cases::files::{one_page, stream};
use limit_cases::{all, Case, TOO_LARGE};
use limits_support::limits;
use tinker_pdf::redact::{self, Redaction};
use tinker_pdf::write::{append, AppendOptions};
use tinker_pdf::{
    page_objects, AuthLevel, Document, DocumentEditor, DocumentLimits, DocumentSearchOptions,
    IndexOptions, MathOptions, ModelOptions, OpenOptions, Rect, RenderOptions, ScriptPolicy,
    TableSource, TextIndex, Trigger, TrustAnchors, WriteOptions,
};
use written_support::rewritten;

/// Runs the cases of one group of limits.
fn check(group: &str) {
    let of_it = |case: &Case| case.limit.split('.').next() == Some(group);
    let cases: Vec<Case> = all().into_iter().filter(of_it).collect();
    assert!(!cases.is_empty(), "no case of {group}");
    let failures: Vec<String> = cases.iter().flat_map(Case::failures).collect();
    assert_eq!(failures, Vec::<String>::new());
}

#[test]
fn the_syntax_of_a_file_is_held_to_its_limits() {
    check("objects");
}

#[test]
fn the_parts_of_a_document_are_held_to_their_limits() {
    check("model");
}

#[test]
fn the_scripts_of_a_document_are_held_to_their_limits() {
    check("scripts");
}

#[test]
fn the_pictures_of_a_document_are_held_to_their_limits() {
    check("images");
}

#[test]
fn the_colours_of_a_document_are_held_to_their_limits() {
    check("colours");
}

#[test]
fn the_content_of_a_page_is_held_to_its_limits() {
    check("content");
}

#[test]
fn the_drawing_of_a_page_is_held_to_its_limits() {
    check("drawing");
}

#[test]
fn a_document_that_is_no_pdf_is_held_to_its_limits() {
    check("formats");
}

#[test]
fn an_archive_is_held_to_its_limits() {
    check("zip");
    check("archives");
}

#[test]
fn markup_and_its_style_are_held_to_their_limits() {
    check("xml");
    check("css");
}

#[test]
fn a_layout_is_held_to_its_limits() {
    check("layout");
}

#[test]
fn an_svg_drawing_is_held_to_its_limits() {
    check("svg");
}

#[test]
fn what_is_read_of_a_document_is_held_to_its_limits() {
    check("reading");
}

#[test]
fn the_searches_of_a_document_are_held_to_their_limits() {
    check("search");
}

#[test]
fn an_artwork_of_a_page_is_held_to_its_limits() {
    check("artwork");
}

/// Every limit has a document that a lower value stops; and one that may be more than it is
/// by default has one that the default stops and a higher value does not, or says why that
/// would be too large a document for a test.
#[test]
fn every_limit_stops_a_document_that_the_default_lets_through() {
    let cases = all();
    let of = |is_lower: bool| -> BTreeSet<&str> {
        let of = cases.iter().filter(|case| case.is_lower() == is_lower);
        of.map(|case| case.limit).collect()
    };
    let all: BTreeSet<&str> = limits().iter().map(|(_, field, _)| field.name).collect();
    assert_eq!(of(true), all, "a limit without a document that it stops");

    let mut higher = of(false);
    for (limit, _) in TOO_LARGE {
        assert!(
            higher.insert(limit),
            "{limit} has a document and is said to have none"
        );
    }
    let more = limits()
        .into_iter()
        .filter(|(cap, _, most)| *most > cap.value);
    let more: BTreeSet<&str> = more.map(|(_, field, _)| field.name).collect();
    assert_eq!(
        higher, more,
        "a limit that may be more, without a document or a reason"
    );
}

// ---- what an editor reads ---------------------------------------------------------------------

/// A page of two texts, each in a stream of its own.
fn two_texts() -> Vec<u8> {
    let font = "/F << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>";
    let page = format!("/Resources << /Font << {font} >> >> /Contents [4 0 R 5 0 R]");
    let texts = [
        stream("", b"BT /F 12 Tf 20 150 Td (shown) Tj ET"),
        stream("", b"BT /F 12 Tf 20 50 Td (hidden) Tj ET"),
    ];
    one_page("", &page, texts.to_vec())
}

/// The limits that let the first of them through and not the second.
fn less() -> OpenOptions {
    let mut limits = DocumentLimits::default();
    limits.model.max_page_content = 40;
    OpenOptions::default().with_limits(limits)
}

fn text(doc: &Document) -> String {
    let page = doc.page(0).expect("it has a page");
    page.text().plain_text().trim().to_owned()
}

/// What an editor is not shown it would leave where it is, so it reads by the engine's own
/// caps where the document is held to less: a redaction takes out what a limit hides.
#[test]
fn an_editor_is_shown_what_a_limit_hides() {
    let file = two_texts();
    let doc = Document::open_with(file.clone(), &less()).expect("it opens");
    assert_eq!(text(&doc), "shown");

    let mut editor = doc.editor();
    let area = Rect {
        x0: 0.0,
        y0: 40.0,
        x1: 200.0,
        y1: 70.0,
    };
    let areas = [Redaction { area, mark: false }];
    let report = redact::apply(&mut editor, 0, &areas).expect("the page is there");
    assert_eq!(report.glyphs, 6);
    let saved = editor.save(&WriteOptions::default());
    let redacted = rewritten("a text that a limit hid, redacted", &file, &saved);
    assert_eq!(text(&redacted), "shown");
}

/// The document stays what it is: an update of it that an editor made is held to what it is
/// held to, and each of its editors reads the same document.
#[test]
fn an_update_is_held_to_what_the_document_is() {
    let file = two_texts();
    let doc = Document::open_with(file, &less()).expect("it opens");
    let mut editor = doc.editor();
    assert!(editor.rotate_page(0, 90));
    let appended = append(&doc, &editor, &AppendOptions::default()).expect("it is its editor");
    let updated = appended.document;
    assert_eq!(updated.limits(), doc.limits());
    assert_eq!(updated.page(0).map(|page| page.rotation()), Some(90));
    assert_eq!(text(&updated), "shown");

    let (first, second) = (doc.editor(), doc.editor());
    assert!(Arc::ptr_eq(
        &first.shared_document(),
        &second.shared_document()
    ));
}

/// At the defaults and above them an editor reads the document that it was begun over.
#[test]
fn an_editor_reads_the_document_itself_where_nothing_is_less() {
    let mut more = DocumentLimits::default();
    more.model.max_pages += 1;
    for limits in [DocumentLimits::default(), more] {
        let options = OpenOptions::default().with_limits(limits);
        let doc = Document::open_with(two_texts(), &options).expect("it opens");
        let read = doc.editor().shared_document();
        assert!(Arc::ptr_eq(&read, &doc.shared_cos()));
    }
}

/// A password that opens the document opens what its editors read, those that were begun
/// before it among them.
#[test]
fn a_password_opens_what_an_editor_reads() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../testdata/encrypted-aes256.pdf"
    );
    let file = std::fs::read(path).expect("it is committed");
    let doc = Document::open_with(file, &less()).expect("it opens");
    let before = doc.editor();
    let objects = |editor: &DocumentEditor| {
        let page = page_objects::read(editor, 0).expect("the page reads");
        page.objects().len()
    };
    assert_eq!(doc.authenticate("open-sesame"), Ok(AuthLevel::User));
    for editor in [before, doc.editor()] {
        assert_eq!(editor.document().auth_level(), AuthLevel::User);
        assert!(objects(&editor) > 0, "its content is deciphered");
    }
}

// ---- limits of nothing --------------------------------------------------------------------------

/// Reads all there is of a document, and of its first pages.
fn read_all(file: &[u8], limits: DocumentLimits) {
    let options = OpenOptions::default().with_limits(limits);
    let Ok(doc) = Document::open_with(file, &options) else {
        return;
    };
    let _ = (doc.metadata(), doc.outline(), doc.attachments());
    let _ = (doc.structure(), doc.form_fields(), doc.warnings());
    let _ = (doc.page_labels(), doc.output_intents(), doc.signatures());
    let _ = (doc.associated_files(), doc.validate_pdfa());
    let _ = doc.verify_signatures(&TrustAnchors::new(), None);
    let small = RenderOptions {
        scale: 0.1,
        ..RenderOptions::default()
    };
    for index in 0..doc.page_count().min(2) {
        let Some(page) = doc.page(index) else {
            continue;
        };
        let _ = (page.text(), page.links(), page.annotations());
        let tables = [TableSource::Stated, TableSource::Inferred].map(|from| page.tables(from));
        let _ = (tables, page.math(&MathOptions::default()), page.viewports());
        let _ = (page.text_model(&ModelOptions::default()), page.artworks());
        let _ = page.render(&small);
    }
    let wanted = DocumentSearchOptions::default();
    let _ = doc.search("a", &wanted).take(3).count();
    let _ = TextIndex::new(&IndexOptions::default()).add(&doc);
    let _ = doc.compare_text(&doc);
    let mut editor = doc.editor();
    let _ = page_objects::read(&editor, 0);
    let _ = editor.recalculate_under(ScriptPolicy::default().allow(Trigger::Document));
    let _ = editor.save(&WriteOptions::default());
}

/// A limit of nothing is an answer and never a panic (ruling 1), and so is one of one: each
/// limit by itself, and all of them at once.
#[test]
fn a_limit_of_nothing_is_an_answer() {
    let committed = |name: &str| {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/");
        std::fs::read(format!("{path}{name}")).unwrap_or_else(|why| panic!("{name}: {why}"))
    };
    let pdf = ["annotations.pdf", "form-fields.pdf", "outline-3level.pdf"].map(committed);
    let others = [
        "book.epub",
        "comic.cbz",
        "drawing.svg",
        "page.html",
        "pages.xps",
        "picture.png",
        "story.fb2",
    ];
    let others = others.map(|name| committed(&format!("formats/{name}")));
    for value in [0, 1] {
        let mut all = DocumentLimits::default();
        for (_, field, _) in limits() {
            (field.set)(&mut all, value);
            let group = field.name.split('.').next().expect("a limit has a group");
            let is_of_a_pdf = !matches!(
                group,
                "formats" | "zip" | "archives" | "xml" | "css" | "layout" | "svg"
            );
            let files: &[Vec<u8>] = if is_of_a_pdf { &pdf } else { &others };
            for file in files {
                read_all(file, field.at(value));
            }
        }
        for file in pdf.iter().chain(&others) {
            read_all(file, all);
        }
    }
}
