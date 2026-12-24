//! ED-36d: the marks of a redaction (12.5.6.23), made for someone to look over, listed and
//! changed as any other annotation is, and applied.
//!
//! The page shows three lines in a face that the file has in it, so that what is drawn is
//! the same in every build, and a mark is over the first two.

use std::collections::BTreeSet;

use tinker_pdf::annotate::{self, AnnotateError, Fault};
use tinker_pdf::redact::{self, marks, FOIA_CODES, PRIVACY_ACT_CODES};
use tinker_pdf::redact::{Redaction, RedactionOptions, RedactionReport};
use tinker_pdf::redact::{RedactionWarning, TextMode};
use tinker_pdf::{Annotation, AnnotationPayload, Document, DocumentEditor, Linked, WriteOptions};
use tinker_pdf::{DocumentBuilder, DocumentSearchOptions, HitPlace, OutlineEntry};
use tinker_pdf_content::{Token, Tokenizer};
use tinker_pdf_cos::{Dict, FormXObject, ObjRef, Object, Resolve, StampPlacement};

mod redact_support;
mod render_support;
mod written_support;
use redact_support::{differing, form, redacted, sheet, streams, FIRST, SIZE};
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

/// What page `page` of `document` draws, a word for each operand and each operator, and what
/// its forms draw in the place of those.
fn drawn(document: &Document, page: u32) -> Vec<String> {
    fn of(editor: &DocumentEditor, content: &[u8], names: &Dict, out: &mut Vec<String>) {
        let forms = Resolve::resolve_key(editor, names, editor.intern(b"XObject"));
        let mut tokens = Tokenizer::new(content);
        while let Some(token) = tokens.next_token() {
            if token != Token::Operator(b"Do".to_vec()) {
                out.push(format!("{token:?}"));
                continue;
            }
            let named = out.pop().expect("a name");
            let form = forms.as_dict().into_iter().flat_map(Dict::iter);
            let mut form = form.filter(|(name, _)| {
                let name = Resolve::name_bytes(editor, *name).unwrap_or_default();
                named == format!("{:?}", Token::Name(name.to_vec()))
            });
            let form = form.next().and_then(|(_, form)| form.as_objref());
            let form = form.unwrap_or_else(|| panic!("{named} is a form"));
            let dict = editor.get(form).expect("the form");
            let own = dict.as_dict().expect("a stream");
            let own = Resolve::resolve_key(editor, own, editor.intern(b"Resources"));
            let own = own.as_dict().cloned().unwrap_or_default();
            let content = editor.stream_bytes(form).expect("its content");
            of(editor, &content, &own, out);
        }
    }
    let editor = document.editor();
    let at = editor.page_ref(page).expect("the page");
    let content = editor.page_contents(at).into_iter();
    let content = content.map(|stream| editor.stream_bytes(stream).expect("its content"));
    let content = content.collect::<Vec<_>>().join(&b'\n');
    let names = editor.page_resources(at).expect("its resources");
    let mut out = Vec::new();
    of(&editor, &content, &names, &mut out);
    out
}

/// `file` with `marks` on its first page, each of which is applied, and what that did.
#[track_caller]
fn applied(
    what: &str,
    file: &[u8],
    marks: &[Annotation],
    options: &RedactionOptions,
) -> (Document, RedactionReport) {
    let marked = saved(what, file, |editor| {
        for mark in marks {
            annotate::add(editor, 0, mark).unwrap_or_else(|error| panic!("{what}: {error}"));
        }
    });
    let mut report = RedactionReport::default();
    let document = saved(what, marked.cos().bytes(), |editor| {
        report = redact::apply_marks(editor, 0, options).expect("the page");
    });
    (document, report)
}

/// `file` with what each of `regions` covers redacted, and then `overlay` drawn by hand over
/// its first page, where there is one.
#[track_caller]
fn by_hand(what: &str, file: &[u8], regions: &[[f64; 8]], overlay: Option<&str>) -> Document {
    saved(what, file, |editor| {
        let areas = Redaction::over(regions, false);
        redact::apply(editor, 0, &areas).expect("the page");
        let Some(overlay) = overlay else {
            return;
        };
        let mut faces = Dict::new();
        faces.insert(editor.intern(b"F0"), Object::Ref(ObjRef::new(FIRST, 0)));
        let mut names = Dict::new();
        names.insert(editor.intern(b"Font"), Object::Dict(faces));
        let size = SIZE as f64;
        let form = FormXObject {
            bbox: [0.0, 0.0, size, size],
            matrix: None,
            group: None,
            content: overlay.as_bytes(),
        };
        let form = editor.add_form(&form, names).expect("a form");
        let name = editor.stamp(0, form, StampPlacement::Over);
        assert!(name.is_some(), "{what}: it is drawn");
    })
}

/// **An applied mark is the redaction of what it covers and then its overlay**, in what the
/// page draws, word for word, and in how it looks, to the pixel. The overlays are written here
/// by hand: a region filled, words set over it from its top, once or until it is full, each
/// clipped to it, and a form that begins at the lower left of its mark.
#[test]
fn applying_marks_equals_direct_redaction_plus_the_overlay() {
    let grey = "0.5 g 0 0 80 25 re f";
    let file = pages(&[form(grey, "")]);
    let options = RedactionOptions::default();
    let path = |[left, top, right, _, _, bottom, ..]: [f64; 8]| {
        format!("{left} {bottom} m {right} {bottom} l {right} {top} l {left} {top} l h")
    };
    let set = |quad: [f64; 8], colour: &str, lines: &str| {
        format!(
            "q {} W n 1 0 0 1 {} {} cm BT /F0 9 Tf {colour} 10.35 TL {lines} ET Q",
            path(quad),
            quad[0],
            quad[5]
        )
    };

    let bare = Annotation::redact(&OVER);
    let mut filled = bare.clone();
    left_by(&mut filled, [0.0, 0.0, 0.0], "Gone", "/F0 9 Tf 1 g");
    let gone = "1 0 0 1 0 7.35 Tm (Gone) Tj";
    let filled_so = [
        "0 0 0 rg".to_owned(),
        path(OVER[0]) + " f",
        path(OVER[1]) + " f",
        set(OVER[0], "1 1 1 rg", gone),
        set(OVER[1], "1 1 1 rg", gone),
    ];
    let mut repeated = Annotation::redact(&OVER[..1]);
    left_by(&mut repeated, [1.0, 1.0, 0.0], "No", "/F0 9 Tf 0 0 1 rg");
    if let AnnotationPayload::Redact { repeat, .. } = &mut repeated.payload {
        *repeat = true;
    }
    let mut stamped = Annotation::redact_rect((15.0, 110.0, 95.0, 135.0));
    if let AnnotationPayload::Redact { overlay, .. } = &mut stamped.payload {
        *overlay = Some(Linked::Object(OWN));
    }
    let lower = [15.0, 135.0, 95.0, 135.0, 15.0, 110.0, 95.0, 110.0];

    // Each letter is 5.76 wide and a space 2.88: the width of the first line has room for five.
    let full = "1 0 0 1 0 7.35 Tm (No No No No No) Tj T* (No No No No No) Tj";
    let repeated_so = [
        "1 1 0 rg".to_owned(),
        path(OVER[0]) + " f",
        set(OVER[0], "0 0 1 rg", full),
    ];
    for (name, mark, regions, overlay) in [
        ("a bare mark", bare, &OVER[..], None),
        (
            "one that is filled",
            filled,
            &OVER,
            Some(filled_so.join(" ")),
        ),
        (
            "one that is full",
            repeated,
            &OVER[..1],
            Some(repeated_so.join(" ")),
        ),
        (
            "one with a form",
            stamped,
            &[lower],
            Some(format!("q 1 0 0 1 15 110 cm {grey} Q")),
        ),
    ] {
        let (document, report) = applied(name, &file, &[mark], &options);
        let hand = by_hand(name, &file, regions, overlay.as_deref());
        assert_eq!(drawn(&document, 0), drawn(&hand, 0), "{name}");
        let everywhere = [0.0, 0.0, SIZE as f64, SIZE as f64];
        assert_eq!(differing(&document, &hand, everywhere), (0, 0), "{name}");
        assert_eq!(
            (report.applied, &report.warnings[..]),
            (1, &[][..]),
            "{name}"
        );
        assert!(report.glyphs >= 6, "{name}: {report:?}");
        assert_eq!(marks(&document.editor(), 0), Some(Vec::new()), "{name}");
        // The other page is what it was.
        assert_eq!(
            drawn(&document, 1),
            drawn(&Document::open(&file[..]).unwrap(), 1)
        );
    }
}

/// A mark goes with its window, with what answers it and with its element, and leaves the
/// annotations beside it what they are; and a page that has none is not touched.
#[test]
fn a_mark_goes_with_all_that_is_its_own() {
    let mark = Annotation::redact(&OVER[..1]);
    let file = saved("a mark that is talked about", &pages(&[]), |editor| {
        let mut mark = mark.clone();
        mark.contents = Some("Zoo quill, as he was called".into());
        let mark = annotate::add(editor, 0, &mark).expect("a mark");
        let mut answer = Annotation::text((150.0, 150.0, 170.0, 170.0), "And Zoo quill here?");
        answer.in_reply_to = Some(mark);
        annotate::add(editor, 0, &answer).expect("an answer");
        let note = Annotation::text((150.0, 20.0, 170.0, 40.0), "Of the Harbour.");
        annotate::add(editor, 0, &note).expect("a note");
        annotate::add(editor, 1, &Annotation::redact(&OVER[1..])).expect("a mark");
    });
    let mut done = Vec::new();
    let document = saved("applied", file.cos().bytes(), |editor| {
        let before = editor.save(&WriteOptions::default());
        assert_eq!(
            redact::apply_marks(editor, 2, &RedactionOptions::default()),
            None
        );
        assert_eq!(editor.save(&WriteOptions::default()), before);
        for page in 0..2 {
            let report = redact::apply_marks(editor, page, &RedactionOptions::default());
            done.push(report.expect("the page"));
        }
        let none = redact::apply_marks(editor, 0, &RedactionOptions::default());
        assert_eq!(none, Some(RedactionReport::default()));
    });
    let what = |report: &RedactionReport| (report.applied, report.glyphs);
    assert_eq!(done.iter().map(what).collect::<Vec<_>>(), [(1, 9), (1, 8)]);
    let text = |page: u32| document.page(page).expect("the page").text().plain_text();
    let lines = |page: u32| text(page).lines().map(String::from).collect::<Vec<_>>();
    assert_eq!(lines(0), ["Of a bay", "Harbour"]);
    assert_eq!(lines(1), ["Zoo quill", "Harbour"]);
    let left = document.page(0).expect("the page").annotations();
    let said = left.iter().map(|one| one.contents.as_deref());
    assert_eq!(said.collect::<Vec<_>>(), [Some("Of the Harbour.")]);
    // Its form is not kept for whoever looks.
    assert!(!streams(&document).contains("0.85 0.1 0.1 RG"));
}

/// What a mark leaves on its page is what it was given to say, whatever that is: it is shown
/// there from then on, and so it is no residue of what went, in the marks of another page
/// neither.
#[test]
fn an_overlay_says_what_it_is_given() {
    let mut mark = Annotation::redact(&OVER);
    left_by(&mut mark, [0.0; 3], "quill", "/F0 9 Tf 1 g");
    let file = saved("two pages of marks", &pages(&[]), |editor| {
        let catalog = editor.catalog().expect("the catalog");
        let outline = editor.intern(b"Outlines");
        assert!(!catalog.contains_key(outline));
        let title = |title: &str| OutlineEntry {
            title: title.into(),
            ..OutlineEntry::default()
        };
        assert!(editor.set_outline(&[title("The quill"), title("The bay")]));
        for page in 0..2 {
            annotate::add(editor, page, &mark).expect("a mark");
        }
    });
    let document = saved("applied", file.cos().bytes(), |editor| {
        for page in 0..2 {
            let options = RedactionOptions::default();
            let done = redact::apply_marks(editor, page, &options).expect("the page");
            assert_eq!((done.applied, &done.warnings[..]), (1, &[][..]));
        }
    });
    for page in 0..2 {
        let text = document.page(page).expect("the page").text().plain_text();
        assert_eq!(
            text.lines().collect::<Vec<_>>(),
            ["Harbour", "quill", "quill"]
        );
    }
    let titles = document.outline().into_iter().map(|item| item.title);
    assert_eq!(titles.collect::<Vec<_>>(), ["The quill", "The […]"]);
}

/// In a document that marks its content what stands where something went is an artifact,
/// whether it is what the mark says or black, and the document keeps the rules that it kept.
#[test]
fn what_stands_on_a_tagged_page_is_an_artifact() {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    builder.set_language("en");
    builder.add_page(200.0, 200.0, |page| {
        for (line, y) in [("Abacus", 150.0), ("Bramble", 120.0), ("Cormorant", 90.0)] {
            page.tagged(b"P", |page| page.text(b"F1", 12.0, 20.0, y, line));
        }
    });
    let file = builder.finish();
    let mut told = Annotation::redact_rect((15.0, 145.0, 120.0, 165.0));
    left_by(&mut told, [0.0; 3], "Gone", "/Helv 9 Tf 1 g");
    let mut black = Annotation::redact_rect((15.0, 115.0, 120.0, 135.0));
    left_by(&mut black, [0.0; 3], "\u{e000}", "/Helv 9 Tf 1 g");
    let options = RedactionOptions::default();
    let (document, report) = applied("a tagged page", &file, &[told, black], &options);
    let undrawn = [RedactionWarning::UndrawnOverlay { marks: 1 }];
    assert_eq!((report.applied, &report.warnings[..]), (2, &undrawn[..]));
    for artifact in ["/Artifact BMC\n/Rd", "/Artifact BMC\nq 0 g\n"] {
        assert_eq!(
            streams(&document).matches(artifact).count(),
            1,
            "{artifact}"
        );
    }
    let text = document.page(0).expect("the page").text().plain_text();
    assert_eq!(text.trim(), "Cormorant");
    let found = |document: &Document| {
        let findings = document.validate_pdfua().findings.into_iter();
        let kinds = findings.map(|finding| format!("{:?}", finding.kind));
        kinds.collect::<BTreeSet<String>>()
    };
    let before = Document::open(&file[..]).expect("it opens");
    let new: Vec<String> = found(&document)
        .difference(&found(&before))
        .cloned()
        .collect();
    assert_eq!(new, [""; 0]);
}

/// A mark whose words no face has the letters of is black, over all that it covers and
/// nothing else, and one that is nowhere stays; and each is named.
#[test]
fn a_mark_that_cannot_be_done_as_it_asks_is_named() {
    let options = RedactionOptions::default();
    let mut mark = Annotation::redact(&OVER);
    left_by(&mut mark, [1.0, 1.0, 1.0], "a\u{e000}", "/F0 9 Tf 0 g");
    let (document, report) = applied("no letters", &pages(&[]), &[mark], &options);
    let undrawn = [RedactionWarning::UndrawnOverlay { marks: 1 }];
    assert_eq!((report.applied, &report.warnings[..]), (1, &undrawn[..]));
    let plain = by_hand("the same by hand", &pages(&[]), &OVER, None);
    let whole = [0.0, 0.0, SIZE as f64, SIZE as f64];
    let (black, _) = differing(&document, &plain, whole);
    assert_eq!(black, 72 * 15 + 64 * 15);

    let nowhere = "<< /Type /Annot /Subtype /Redact /OverlayText (Here) /DA (/F0 9 Tf) >>";
    let file = of_pages([3, FIRST + 3], &format!("/Annots [{nowhere}]"), &[]);
    let document = saved("a mark that is nowhere", &file, |editor| {
        let done = redact::apply_marks(editor, 0, &options).expect("the page");
        let unplaced = RedactionWarning::UnplacedMark { marks: 1 };
        assert_eq!((done.applied, done.glyphs), (0, 0));
        assert_eq!(done.warnings, [unplaced]);
    });
    assert_eq!(
        marks(&document.editor(), 0).map(|marks| marks.len()),
        Some(1)
    );
}

/// What is written askew is marked as it lies: the lines above it and below it stay, though a
/// level rectangle over it would be over all of them.
#[test]
fn a_mark_that_is_turned_covers_what_it_is_over() {
    // Turned by 5 degrees, 12 points from one line to the next.
    let (cos, sin) = (0.996_194_698, 0.087_155_743);
    let line = |at: u32| {
        let down = 12.0 * f64::from(at);
        let (x, y) = (20.0 + down * sin, 100.0 - down * cos);
        let text = [
            "Zoo quill of a bay",
            "Of a bay in quills",
            "Harbour of a quill",
        ];
        format!(
            "BT /F0 9 Tf {cos} {sin} -{sin} {cos} {x} {y} Tm ({}) Tj ET\n",
            text[at as usize]
        )
    };
    let content: String = (0..3).map(line).collect();
    let entries = format!("/Resources << /Font << /F0 {FIRST} 0 R >> >>");
    let file = sheet(&content, &entries, &curvy_font_objects());
    let document = Document::open(&file[..]).expect("it opens");
    let hits = document.search("Of a bay in quills", &DocumentSearchOptions::default());
    let quads = hits.flat_map(|hit| match hit.place {
        HitPlace::Pages(pages) => pages.into_iter().flat_map(|page| page.quads).collect(),
        _ => Vec::new(),
    });
    let quads: Vec<[f64; 8]> = quads
        .map(|quad| {
            let [ul, ur, ll, lr] = [quad.ul, quad.ur, quad.ll, quad.lr];
            [ul.0, ul.1, ur.0, ur.1, ll.0, ll.1, lr.0, lr.1]
        })
        .collect();
    assert_eq!(quads.len(), 1);
    let level = [quads[0][4], quads[0][5], quads[0][2], quads[0][3]];
    let options = RedactionOptions::default();
    let (_, all) = redacted("a level rectangle", &file, &[level], &options);
    assert!(all.glyphs > 30, "{all:?}");

    let marks = [Annotation::redact(&quads)];
    let (document, report) = applied("one that is turned", &file, &marks, &options);
    assert_eq!((report.glyphs, report.applied), (18, 1));
    let text = document.page(0).expect("the page").text().plain_text();
    assert!(text.contains("Zoo quill of a bay") && text.contains("Harbour of a quill"));
}

/// What a caller asks to stay stays under a mark too; the mark goes and says what it was
/// given to say.
#[test]
fn marks_are_applied_as_the_options_say() {
    let mut mark = Annotation::redact(&OVER[..1]);
    left_by(&mut mark, [0.0; 3], "Gone", "/F0 9 Tf 1 g");
    let options = RedactionOptions {
        text: TextMode::Keep,
        ..RedactionOptions::default()
    };
    let (document, report) = applied("words that stay", &pages(&[]), &[mark], &options);
    assert_eq!((report.applied, report.glyphs), (1, 0));
    let text = document.page(0).expect("the page").text().plain_text();
    assert!(
        text.contains("Zoo quill") && text.contains("Gone"),
        "{text}"
    );
    assert_eq!(marks(&document.editor(), 0), Some(Vec::new()));
}

/// One page object at two places of the document: the marks of the place that is asked for
/// are applied, and the other has its own yet.
#[test]
fn marks_are_applied_at_the_place_that_is_asked_for() {
    let mark = "/Annots [<< /Type /Annot /Subtype /Redact /Rect [18 147 90 162] /IC [0 0 0] \
                /OverlayText (Gone) /DA (/F0 9 Tf 1 g) >>]";
    let twice = of_pages([3, 3], mark, &[]);
    let document = saved("applied at one place", &twice, |editor| {
        let done = redact::apply_marks(editor, 1, &RedactionOptions::default());
        assert_eq!(done.map(|done| (done.applied, done.glyphs)), Some((1, 9)));
    });
    let marked = |page| marks(&document.editor(), page).map(|marks| marks.len());
    assert_eq!((marked(0), marked(1)), (Some(1), Some(0)));
    let text = |page: u32| document.page(page).expect("the page").text().plain_text();
    assert!(text(0).contains("Zoo quill") && !text(1).contains("Zoo quill"));
}
