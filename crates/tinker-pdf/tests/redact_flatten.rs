//! ED-36c: a page that is one image of what it looks like, and nothing else
//! (`docs/features/editing.md`, *Redaction*).

use std::collections::BTreeSet;

use tinker_pdf::redact::{self, FlattenError, Redaction, RedactionOptions};
use tinker_pdf::{Document, DocumentBuilder, DocumentEditor, RenderOptions, RenderWarning, Tag};
use tinker_pdf::{VectorOptions, WriteOptions};
use tinker_pdf_cos::{Name, ObjRef, Object};

mod redact_support;
mod render_support;
mod written_support;
use redact_support::{form, marked, rect, FIRST, SIZE};
use render_support::{curvy_font_objects, raw_pdf, raw_stream};
use written_support::{authored, rewritten};

/// Words under [`AREA`] and beside it, paths in colours that let others through, an image that
/// stands aslant and a form.
const DRAWN: &str = "0.2 0.4 0.9 rg 15 20 90.5 40.25 re f \
                     /Half gs 0.9 0.1 0.1 RG 3.3 w 20 30 m 180 120 l 60 190 l S \
                     q 60 10 -12 50 120 60 cm /Im Do Q /X Do \
                     BT 0 g /F0 14 Tf 20 150 Td (Quill and Harbour) Tj ET";
const AREA: [f64; 4] = [10.0, 140.0, 70.0, 168.0];

/// The first object of a [`page`] that is the caller's own.
const OWN: u32 = FIRST + 5;

/// A page that draws [`DRAWN`] and has the `entries` as well. `objects` stand from [`OWN`] on.
fn page(entries: &str, objects: &[Vec<u8>]) -> Vec<u8> {
    built(["", "3 0 R"], (DRAWN, entries), objects)
}

/// A document whose catalog has the entries `catalog` as well and whose pages are `kids`, of
/// which object 3 draws `content` and has the `entries`.
fn built(
    [catalog, kids]: [&str; 2],
    (content, entries): (&str, &str),
    objects: &[Vec<u8>],
) -> Vec<u8> {
    let (image, drawn) = (FIRST + 3, FIRST + 4);
    let count = kids.matches('R').count();
    let resources = format!(
        "/Resources << /Font << /F0 5 0 R >> /ExtGState << /Half << /ca .5 /CA .5 >> >> \
         /XObject << /Im {image} 0 R /X {drawn} 0 R >> >>"
    );
    let mut all = vec![
        format!("<< /Type /Catalog /Pages 2 0 R {catalog} >>").into_bytes(),
        format!("<< /Type /Pages /Count {count} /Kids [{kids}] >>").into_bytes(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {SIZE} {SIZE}] /Contents 4 0 R \
             {resources} {entries} >>"
        )
        .into_bytes(),
        raw_stream("", content.as_bytes()),
    ];
    all.extend(curvy_font_objects());
    let grey = "/Type /XObject /Subtype /Image /Width 3 /Height 2 /BitsPerComponent 8 \
                /ColorSpace /DeviceGray";
    all.extend([
        raw_stream(grey, &[0, 90, 180, 200, 100, 20]),
        form(
            "0.1 0.7 0.3 rg 30 100 m 60 110 90 80 95 130 c h f \
             BT /F0 9 Tf 100 25 Td (In a form) Tj ET",
            "/Resources << /Font << /F0 5 0 R >> >>",
        ),
    ]);
    all.extend_from_slice(objects);
    raw_pdf(&all)
}

/// `file` with [`AREA`] of its first page redacted and marked, and that page flattened at
/// `dpi`.
fn flattened(what: &str, file: &[u8], dpi: f64) -> Document {
    let document = Document::open(file).expect("the fixture opens");
    let mut editor = document.editor();
    let area = Redaction {
        area: rect(AREA),
        mark: true,
    };
    redact::apply(&mut editor, 0, &[area]).expect("the page is there");
    let made = redact::flatten_to_image(&document, &mut editor, &[0], dpi);
    let made = made.expect("it is drawn");
    let [made] = &made[..] else {
        panic!("{what}: {made:?}");
    };
    assert_eq!((made.page, &made.warnings[..]), (0, &[][..]), "{what}");
    let after = rewritten(what, file, editor.save(&WriteOptions::default()));
    let images = after.page(0).expect("the page").images();
    let size = images.first().map(|image| (image.width, image.height));
    assert_eq!(size, Some((made.width, made.height)), "{what}");
    after
}

/// **What is left of the page is one image**, and that is the page as it was redacted, to the
/// last pixel of a render at its resolution: however the page is cut, turned and scaled, and
/// where its sides are no whole number of pixels.
#[test]
fn a_flattened_page_is_one_image_and_no_text() {
    let cut = "/CropBox [11.3 20.7 171.9 187.2]";
    let shapes = [
        ("a page", String::new()),
        ("a part of one that is turned", format!("{cut} /Rotate 90")),
        ("one upside down", format!("{cut} /Rotate 180")),
        (
            "one turned the other way, in larger units",
            "/Rotate 270 /UserUnit 1.7".into(),
        ),
    ];
    for (what, entries) in &shapes {
        let file = page(entries, &[]);
        let (before, _) = marked(what, &file, &[AREA], &RedactionOptions::default());
        for dpi in [72.0, 97.3, 150.0] {
            let what = format!("{what} at {dpi}");
            let after = flattened(&what, &file, dpi);
            let options = RenderOptions::at_dpi(dpi);
            let [was, is] = [&before, &after]
                .map(|document| document.page(0).expect("the page").render(&options));
            assert_eq!((is.width, is.height), (was.width, was.height), "{what}");
            let differing = is.data.iter().zip(&was.data).filter(|(is, was)| is != was);
            assert_eq!(differing.count(), 0, "{what}");

            let page = after.page(0).expect("the page");
            assert_eq!(page.images().len(), 1, "{what}");
            assert_eq!(page.images()[0].components, 3, "{what}");
            assert_eq!(page.text().plain_text(), "", "{what}");
            let paths = page.vector_data(&VectorOptions::default());
            assert!(paths.items.is_empty(), "{what}: {:?}", paths.items);
        }
    }
}

/// The names of the entries that the first page of `document` has.
fn entries_of_the_page(document: &Document) -> BTreeSet<String> {
    let editor = document.editor();
    let page = editor.get(editor.page_ref(0).expect("the page"));
    let page = page.expect("it is there");
    let names = page
        .as_dict()
        .expect("a dictionary")
        .iter()
        .map(|(key, _)| {
            let name = document.cos().name_bytes(*key).unwrap_or_default();
            String::from_utf8_lossy(&name).into_owned()
        });
    names.collect()
}

/// Whether the file of `document` has `said` in it.
fn says(document: &Document, said: &str) -> bool {
    let mut bytes = document.cos().bytes().windows(said.len());
    bytes.any(|at| at == said.as_bytes())
}

/// Whatever else the page had is not in the file any more: what is on it and is not to be
/// seen, what lies over it, and what is said of it. What it is seen by stays.
#[test]
fn nothing_but_the_image_is_left_of_a_page() {
    let secret = "(Harbour master)";
    let own = |after: u32| format!("{} 0 R", OWN + after);
    let entries = format!(
        "/CropBox [5 5 190 190] /BleedBox [2 2 195 195] /Dur 5 /Trans << /S /Fade >> \
         /Annots [{} {} {} {}] /Thumb {} /PieceInfo << /App << /Private {secret} >> >> \
         /LastModified (D:20260101000000Z) /Metadata {} /AA << /O {} >> /Tabs /S \
         /Group << /S /Transparency /CS /DeviceRGB >>",
        own(0),
        own(1),
        own(2),
        own(3),
        own(5),
        own(6),
        own(7),
    );
    let small = "/Width 1 /Height 1 /BitsPerComponent 8 /ColorSpace /DeviceGray";
    let objects = [
        format!(
            "<< /Type /Annot /Subtype /Text /Rect [20 20 38 38] /Contents {secret} /Popup {} >>",
            own(1)
        )
        .into_bytes(),
        format!(
            "<< /Type /Annot /Subtype /Popup /Rect [60 20 120 60] /Parent {} >>",
            own(0)
        )
        .into_bytes(),
        format!(
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T (of) /V {secret} /F 2 \
             /Rect [20 60 90 80] /AP << /N {} >> >>",
            own(4)
        )
        .into_bytes(),
        format!(
            "<< /Type /Annot /Subtype /Link /Rect [20 90 90 99] /A << /S /URI /URI {secret} >> >>"
        )
        .into_bytes(),
        form(
            &format!("BT /F0 9 Tf 20 65 Td {secret} Tj ET"),
            "/Resources << /Font << /F0 5 0 R >> >>",
        ),
        raw_stream(small, b"H"),
        raw_stream(
            "/Type /Metadata /Subtype /XML",
            b"<x:xmpmeta xmlns:x='adobe:ns:meta/'><!-- Harbour master --></x:xmpmeta>",
        ),
        format!("<< /S /JavaScript /JS {secret} >>").into_bytes(),
    ];
    let catalog = format!(
        "/AcroForm << /Fields [{}] >> /PieceInfo << /App << /Private {secret} >> >>",
        own(2)
    );
    let hidden = format!("BT 3 Tr /F0 9 Tf 20 100 Td {secret} Tj ET {DRAWN}");
    let file = built([&catalog, "3 0 R"], (&hidden, &entries), &objects);
    let after = flattened("a page with all there is", &file, 72.0);
    let left = [
        "BleedBox",
        "Contents",
        "CropBox",
        "Dur",
        "MediaBox",
        "Parent",
        "Resources",
        "Trans",
        "Type",
    ];
    assert_eq!(entries_of_the_page(&after), left.map(String::from).into());
    let before = Document::open(&file[..]).expect("it opens");
    assert!(says(&before, "Harbour") && says(&before, "master"));
    assert!(!says(&after, "Harbour") && !says(&after, "master"));
    let cos = after.cos();
    // The catalog, the tree of the pages, the page, its content and its image, and the form
    // that has no field.
    let is_there = |num: &u32| {
        let object = cos.get(ObjRef::new(*num, 0));
        object.is_ok_and(|object| !object.is_null())
    };
    assert_eq!((1..=cos.max_object_number()).filter(is_there).count(), 5);
    assert!(after.editor().fields().is_empty());
}

/// Two pages of a form that both draw: the one that is not flattened is what it was, and so is
/// a page object that stands at two places where it is not asked for.
#[test]
fn the_other_pages_are_what_they_were() {
    let twice = built(["", "3 0 R 3 0 R"], (DRAWN, ""), &[]);
    // And the second time as an object of its own.
    let mut editor = Document::open(&twice[..]).expect("it opens").editor();
    editor.part_page(1).expect("the second page");
    let copied = editor.save(&WriteOptions::default());
    let copied = rewritten("two", &twice[..], copied).cos().bytes().to_vec();
    for (what, file) in [("twice", twice), ("two", copied)] {
        let before = Document::open(&file[..]).expect("it opens");
        for flat in [0u32, 1] {
            let mut editor = before.editor();
            let made = redact::flatten_to_image(&before, &mut editor, &[flat], 72.0);
            assert_eq!(made.map(|made| made.len()), Ok(1), "{what}");
            let after = rewritten(what, &file[..], editor.save(&WriteOptions::default()));
            assert_eq!(after.page_count(), 2, "{what}");
            for index in 0..2 {
                let page = |document: &Document| document.page(index).expect("a page");
                let [was, is] = [&before, &after].map(|document| {
                    let page = page(document);
                    (
                        page.render(&RenderOptions::default()).data,
                        page.text().plain_text(),
                    )
                });
                assert!(is.0 == was.0, "{what}: page {index}, {flat} flattened");
                let text = if index == flat { "" } else { &was.1 };
                assert_eq!(is.1, text, "{what}: page {index}, {flat} flattened");
            }
        }
    }
}

/// A page that is all shades of grey is an image of one component, and one with nothing on it
/// is white.
#[test]
fn a_page_without_colours_is_grey() {
    for (what, content, ink) in [("grey", "0.3 g 20 20 50 50 re f", 2500), ("empty", "", 0)] {
        let after = flattened(what, &built(["", "3 0 R"], (content, ""), &[]), 72.0);
        let images = after.page(0).expect("the page").images();
        assert_eq!((images.len(), images[0].components), (1, 1), "{what}");
        // The rectangle of the redaction is marked.
        let inked = images[0].samples.iter().filter(|sample| **sample < 255);
        assert_eq!(inked.count(), ink + 60 * 28, "{what}");
    }
}

/// Two pages of a heading and a paragraph each, of which that says what its text is.
fn tagged() -> Vec<u8> {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    builder.set_language("en");
    for lines in [["Abacus", "Bramble"], ["Cormorant", "Dapple"]] {
        builder.add_page(200.0, 100.0, |page| {
            page.tagged(b"H1", |page| page.text(b"F1", 12.0, 20.0, 70.0, lines[0]));
            let told = Tag::new(b"P").actual_text(lines[1]);
            page.tagged_with(&told, |page| page.text(b"F1", 10.0, 20.0, 40.0, lines[1]));
        });
    }
    builder.finish()
}

/// In a tagged document the image is an artifact, no element is left for what the page had,
/// and those of the other pages are the ones there were.
#[test]
fn a_flattened_page_has_no_element_of_the_structure_tree() {
    let file = tagged();
    let before = authored("a tagged document", file.clone());
    let found = |document: &Document| {
        let findings = document.validate_pdfua().findings.into_iter();
        let kinds = findings.map(|finding| format!("{:?}", finding.kind));
        kinds.collect::<BTreeSet<String>>()
    };
    let read = |document: &Document, page: u32| {
        let tree = document.structure().expect("a tree");
        assert!(tree.warnings.is_empty(), "{:?}", tree.warnings);
        let text = document.page(page).expect("a page").text();
        tree.text_for_page(page, &text)
    };
    let mut editor: DocumentEditor = before.editor();
    redact::flatten_to_image(&before, &mut editor, &[0], 72.0).expect("it is drawn");
    let after = rewritten(
        "a tagged document",
        &file[..],
        editor.save(&WriteOptions::default()),
    );
    let new: Vec<String> = found(&after).difference(&found(&before)).cloned().collect();
    assert_eq!(new, [""; 0]);
    let left = read(&after, 0);
    assert_eq!(
        (left.plain_text().trim(), left.orphans, left.unmarked),
        ("", 0, 0)
    );
    let other = read(&after, 1);
    assert_eq!(other.plain_text().trim(), "Cormorant\nDapple");
    assert_eq!((other.orphans, other.unmarked), (0, 0));
    assert!(says(&before, "(Bramble)") && !says(&after, "(Bramble)"));
    assert!(says(&after, "(Dapple)") && says(&after, "/Artifact BMC"));
}

/// A page of more pixels than its image can be read with is drawn at a lower resolution, and
/// that is said.
#[test]
fn a_page_too_large_for_its_image_is_drawn_smaller() {
    const MOST: u64 = tinker_pdf_cos::limits::MAX_DECODED_STREAM as u64;
    // 8 000 pixels each way at the resolution that is asked for, which a render has room for.
    let file = built(["", "3 0 R"], ("", "/UserUnit 40"), &[]);
    let document = Document::open(&file[..]).expect("it opens");
    let mut editor = document.editor();
    let made = redact::flatten_to_image(&document, &mut editor, &[0], 72.0);
    let made = made.expect("it is drawn").remove(0);
    let samples = u64::from(made.width) * u64::from(made.height) * 3;
    assert!(samples <= MOST && samples > MOST / 100 * 99, "{samples}");
    let [RenderWarning::PageScaledDown { requested, applied }] = made.warnings[..] else {
        panic!("{:?}", made.warnings);
    };
    let sides = [requested, applied].map(|scale| (scale * 8000.0).ceil() as u32);
    assert_eq!(sides, [8000, made.width]);
}

/// Where one of the pages cannot be done none is, and nothing is changed.
#[test]
fn what_cannot_be_flattened_is_refused() {
    let document = Document::open(page("", &[])).expect("it opens");
    let mut editor = document.editor();
    let revision = editor.revision();
    let mut flatten = |pages: &[u32], dpi: f64| {
        let made = redact::flatten_to_image(&document, &mut editor, pages, dpi);
        assert_eq!(editor.revision(), revision);
        made.err()
    };
    let none = FlattenError::NoSuchPage { page: 1, pages: 1 };
    assert_eq!(none.to_string(), "page 1, counted from zero, of 1");
    assert_eq!(flatten(&[0, 1], 72.0), Some(none));
    for dpi in [0.0, -72.0, f64::NAN, f64::INFINITY] {
        assert_eq!(flatten(&[0], dpi), Some(FlattenError::NoResolution));
    }
    assert_eq!(flatten(&[], 72.0), None);
    // One that is named twice is flattened once.
    let made = redact::flatten_to_image(&document, &mut editor, &[0, 0], 72.0);
    assert_eq!(made.map(|made| made.len()), Ok(1));
    let page = editor.get(editor.page_ref(0).expect("the page"));
    let page = page.expect("it is there");
    assert!(matches!(
        page.as_dict().and_then(|page| page.get(Name::CONTENTS)),
        Some(Object::Ref(_))
    ));
    authored("one page", editor.save(&WriteOptions::default()));
}
