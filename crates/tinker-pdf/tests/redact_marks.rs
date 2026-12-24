//! ED-36d: the marks of a redaction (12.5.6.23), made for someone to look over, listed and
//! changed as any other annotation is, and applied.
//!
//! The page shows three lines in a face that the file has in it, so that what is drawn is
//! the same in every build, and a mark is over the first two.

use tinker_pdf::annotate::{self, AnnotateError, Fault};
use tinker_pdf::redact::{marks, FOIA_CODES, PRIVACY_ACT_CODES};
use tinker_pdf::{Annotation, AnnotationPayload, Document, DocumentEditor, Linked, WriteOptions};
use tinker_pdf_cos::ObjRef;

mod redact_support;
mod render_support;
mod written_support;
use redact_support::{form, FIRST, SIZE};
use render_support::{curvy_font_objects, raw_pdf, raw_stream};
use written_support::rewritten;

/// What each page shows, from the top down.
const LINES: [&str; 3] = ["Zoo quill", "Of a bay", "Harbour"];

/// Where the first two of those are, as the corners of a quadrilateral each: upper left, upper
/// right, lower left, lower right.
const OVER: [[f64; 8]; 2] = [
    [18.0, 162.0, 90.0, 162.0, 18.0, 147.0, 90.0, 147.0],
    [18.0, 132.0, 82.0, 132.0, 18.0, 117.0, 82.0, 117.0],
];

/// Two pages of [`LINES`], whose form has the face as `/F0`, and `objects` from
/// [`FIRST`] plus four on.
fn pages(objects: &[Vec<u8>]) -> Vec<u8> {
    of_pages([3, FIRST + 3], "", objects)
}

/// The same with the page objects `kids` for its two pages, of which 3 has `entries`.
fn of_pages(kids: [u32; 2], entries: &str, objects: &[Vec<u8>]) -> Vec<u8> {
    let shown = LINES.iter().zip(0..).map(|(line, at)| {
        let y = 150 - 30 * at;
        format!("BT /F0 10 Tf 20 {y} Td ({line}) Tj ET\n")
    });
    let shown: String = shown.collect();
    let page = |entries: &str| {
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {SIZE} {SIZE}] /Contents 4 0 R \
             /Resources << /Font << /F0 {FIRST} 0 R >> >> {entries} >>"
        )
        .into_bytes()
    };
    let catalog = format!(
        "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [] /DR << /Font << /F0 {FIRST} 0 R >> \
         >> >> >>"
    );
    let [first, second] = kids;
    let mut all = vec![
        catalog.into_bytes(),
        format!("<< /Type /Pages /Count 2 /Kids [{first} 0 R {second} 0 R] >>").into_bytes(),
        page(entries),
        raw_stream("", shown.as_bytes()),
    ];
    all.extend(curvy_font_objects());
    all.push(page(""));
    all.extend_from_slice(objects);
    raw_pdf(&all)
}

/// The first of the objects that a test gives [`pages`].
const OWN: ObjRef = ObjRef {
    num: FIRST + 4,
    gen: 0,
};

/// What a mark has for the place of what is gone: its colour, its words and how those are set.
fn left_by(mark: &mut Annotation, fill: [f64; 3], words: &str, set: &str) {
    if let AnnotationPayload::Redact {
        interior_colour,
        overlay_text,
        default_appearance,
        ..
    } = &mut mark.payload
    {
        *interior_colour = Some(fill.to_vec());
        *overlay_text = Some(words.into());
        *default_appearance = Some(set.into());
    }
}

/// A mark of each kind, with every entry that Table 192 gives one in some of them.
fn made() -> Vec<(&'static str, Annotation)> {
    let bare = Annotation::redact(&OVER[..1]);

    let mut told = Annotation::redact(&OVER);
    left_by(&mut told, [0.0, 0.0, 0.0], "Gone", "/F0 9 Tf 1 g");
    if let AnnotationPayload::Redact {
        repeat, quadding, ..
    } = &mut told.payload
    {
        (*repeat, *quadding) = (true, 2);
    }
    told.colour = Some(vec![0.0, 0.0, 1.0]);
    told.opacity = Some(0.5);
    told.contents = Some("The name, and where it is".into());
    told.title = Some("Ann".into());
    told.subject = Some("Names".into());
    told.unique_name = Some("first".into());

    let mut turned = Annotation::redact(&[[30.0, 150.0, 80.0, 170.0, 34.0, 140.0, 84.0, 160.0]]);
    left_by(&mut turned, [1.0, 1.0, 0.5], "R\u{e9}dig\u{e9}", "/F0 0 Tf");

    let mut coded = Annotation::redact_rect((15.0, 110.0, 95.0, 135.0));
    coded.set_redaction_codes(&["(b)(6)", "(b)(7)(C)"]);

    let mut stamped = Annotation::redact_rect((100.0, 20.0, 180.0, 60.0));
    if let AnnotationPayload::Redact { overlay, .. } = &mut stamped.payload {
        *overlay = Some(Linked::Object(OWN));
    }
    vec![
        ("a bare one", bare),
        ("one with everything", told),
        ("a turned one", turned),
        ("one with codes", coded),
        ("one with a form", stamped),
    ]
}

/// The same as `made`, as it is `read` once it is in a document.
fn as_read(made: &Annotation, read: &Annotation) -> Annotation {
    let mut made = made.clone();
    made.reference = read.reference;
    made.has_appearance = true;
    made.appearances = read.appearances.clone();
    // What holds the regions, which are where it is.
    if made.rect == (0.0, 0.0, 0.0, 0.0) {
        made.rect = read.rect;
    }
    made
}

/// `file` with what `edit` does to it, saved, held to the rules and opened again.
fn saved(what: &str, file: &[u8], edit: impl FnOnce(&mut DocumentEditor)) -> Document {
    let mut editor = Document::open(file).expect("it opens").editor();
    edit(&mut editor);
    let written = editor.save(&WriteOptions::default());
    rewritten(what, file, written)
}

/// **What a mark is given is what it is read with**: over the editor that put it on its page
/// and out of the file that is saved, which is valid; in the order the marks were made in,
/// each on its own page, and with no other annotation among them.
#[test]
fn marks_round_trip() {
    let file = pages(&[form("0.5 g 0 0 80 40 re f", "")]);
    let made = made();
    let is_on = |page: u32| move |at: &usize| *at as u32 % 2 == page;
    let of_page = |page: u32| (0..made.len()).filter(is_on(page));
    let compare = |what: &str, editor: &DocumentEditor| {
        for page in 0..2 {
            let read = marks(editor, page).expect("the page");
            let made = of_page(page).map(|at| &made[at]);
            assert_eq!(read.len(), made.clone().count(), "{what}, page {page}");
            for ((name, made), read) in made.zip(&read) {
                assert_eq!(read, &as_read(made, read), "{what}: {name}");
                assert!(read.reference.is_some(), "{what}: {name}");
                let (x0, y0, x1, y1) = read.rect;
                assert!(x0 < x1 && y0 < y1, "{what}: {name}");
            }
        }
        assert_eq!(marks(editor, 2), None, "{what}");
    };
    let document = saved("marks", &file, |editor| {
        for page in 0..2 {
            let note = Annotation::text((150.0, 170.0, 170.0, 190.0), "Look at these.");
            annotate::add(editor, page, &note).expect("a note");
            for at in of_page(page) {
                let (name, mark) = &made[at];
                let added = annotate::add(editor, page, mark);
                added.unwrap_or_else(|error| panic!("{name}: {error}"));
            }
            let line = Annotation::line((20.0, 20.0), (90.0, 20.0));
            annotate::add(editor, page, &line).expect("a line");
        }
        compare("over the editor", editor);
    });
    compare("from the file", &document.editor());
    // Nothing is gone: what a mark is on is there to be read, by whoever looks it over.
    for page in 0..2 {
        let text = document.page(page).expect("the page").text().plain_text();
        assert_eq!(text.lines().collect::<Vec<_>>(), LINES);
    }
}

/// A mark is changed and taken off as any other annotation is, and one that would not be
/// read as it is given is refused.
#[test]
fn a_mark_is_an_annotation() {
    let file = pages(&[]);
    let document = saved("a changed mark", &file, |editor| {
        let first = annotate::add(editor, 0, &Annotation::redact(&OVER[..1])).expect("a mark");
        let other = annotate::add(editor, 0, &Annotation::redact(&OVER[1..])).expect("a mark");
        let mut mark = marks(editor, 0).expect("the page").remove(0);
        assert_eq!(mark.reference, Some(first));
        mark.set_redaction_codes(&["(b)(4)"]);
        annotate::update(editor, first, &mark).expect("it is changed");
        assert_eq!(annotate::remove(editor, other), Ok(vec![other]));
    });
    let left = marks(&document.editor(), 0).expect("the page");
    let codes: Vec<Vec<&str>> = left.iter().map(Annotation::redaction_codes).collect();
    assert_eq!(codes, [["(b)(4)"]]);

    let mut editor = document.editor();
    let mut unset = Annotation::redact(&OVER);
    left_by(&mut unset, [0.0; 3], "Gone", "");
    if let AnnotationPayload::Redact {
        default_appearance, ..
    } = &mut unset.payload
    {
        *default_appearance = None;
    }
    let mut grey = Annotation::redact(&OVER);
    if let AnnotationPayload::Redact {
        interior_colour, ..
    } = &mut grey.payload
    {
        *interior_colour = Some(vec![0.5]);
    }
    for (mark, key, fault) in [
        (unset, "DA", Fault::Missing),
        (grey, "IC", Fault::OutOfRange),
    ] {
        let refused = Err(AnnotateError::Invalid { key, fault });
        assert_eq!(annotate::add(&mut editor, 0, &mark), refused);
    }
}

/// The codes of a mark are its words, whichever program wrote those; and an annotation of
/// another kind has none.
#[test]
fn codes_are_the_words_of_a_mark() {
    let words = |mark: &Annotation| match &mark.payload {
        AnnotationPayload::Redact {
            overlay_text,
            default_appearance,
            ..
        } => (overlay_text.clone(), default_appearance.clone()),
        other => panic!("{other:?}"),
    };
    let mut mark = Annotation::redact(&OVER);
    assert!(mark.redaction_codes().is_empty());
    mark.set_redaction_codes(&["(b)(6)", "(k)(2)"]);
    assert_eq!(mark.redaction_codes(), ["(b)(6)", "(k)(2)"]);
    let set = (Some("(b)(6), (k)(2)".into()), Some("/Helv 0 Tf".into()));
    assert_eq!(words(&mark), set);
    // What the words are set in is what it was, and there need be none of them.
    left_by(
        &mut mark,
        [1.0; 3],
        " (b) (6),(b) (7)(C) ,, Sealed ",
        "/F0 9 Tf",
    );
    assert_eq!(mark.redaction_codes(), ["(b) (6)", "(b) (7)(C)", "Sealed"]);
    mark.set_redaction_codes(&["(b)(9)"]);
    assert_eq!(
        words(&mark),
        (Some("(b)(9)".into()), Some("/F0 9 Tf".into()))
    );
    mark.set_redaction_codes(&[]);
    assert_eq!(words(&mark), (None, Some("/F0 9 Tf".into())));

    let mut note = Annotation::text((0.0, 0.0, 9.0, 9.0), "(b)(6)");
    let before = note.clone();
    note.set_redaction_codes(&["(b)(6)"]);
    assert_eq!((note.redaction_codes(), &note), (vec![], &before));

    for codes in [&FOIA_CODES[..], &PRIVACY_ACT_CODES] {
        mark.set_redaction_codes(codes);
        assert_eq!(mark.redaction_codes(), codes);
        let mut sorted = codes.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted, codes, "each once, in the order of the law");
    }
}

/// Every mark of a page is listed, however many annotations there are before it.
#[test]
fn every_mark_of_a_page_is_listed() {
    let note = "<< /Type /Annot /Subtype /Text /Rect [0 0 9 9] >>\n";
    let mark = |at: u32| format!("<< /Type /Annot /Subtype /Redact /Rect [{at} 0 99 9] >>\n");
    let list = [mark(1), note.repeat(9000), mark(2), note.into(), mark(3)].concat();
    let page =
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {SIZE} {SIZE}] /Annots [{list}] >>");
    let file = raw_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        page.into_bytes(),
    ]);
    let editor = Document::open(&file[..]).expect("it opens").editor();
    let marks = marks(&editor, 0).expect("the page");
    let at: Vec<f64> = marks.iter().map(|mark| mark.rect.0).collect();
    assert_eq!(at, [1.0, 2.0, 3.0]);
}
