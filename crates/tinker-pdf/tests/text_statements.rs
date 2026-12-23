//! What a document says of a page's text beside what its glyphs read as, once the text is
//! another (`docs/design/text-editing.md`, "What states the text"): by the marked-content
//! sequences it stands in, and by the elements of the structure tree that claim those.

use tinker_pdf::page_objects::{
    apply, apply_with_faces, edit_paragraphs, replace_placeholders, Applied, Edit, ObjectId,
    PageObjects, ParagraphEdit, Placeholder,
};
use tinker_pdf::{Document, DocumentEditor, ObjRef, Tag};

mod content_grammar_support;
mod embed_support;
mod render_support;
mod text_edit_support;
mod written_support;
use text_edit_support::{builder, content, longer, open, read, saved, text, BELOW};
use written_support::authored;

/// The object `num`.
fn at(num: u32) -> ObjRef {
    ObjRef { num, gen: 0 }
}

/// A stream object that holds `data`, with the entries `entries`.
fn stream(entries: &str, data: &str) -> String {
    let length = data.len();
    format!("<< {entries} /Length {length} >>\nstream\n{data}\nendstream")
}

/// The document of `objects`, numbered from one, the first its catalog.
fn document(objects: &[String]) -> Document {
    let objects = objects.iter().map(|object| object.as_bytes().to_vec());
    open(&embed_support::pdf(&objects.collect::<Vec<_>>()))
}

/// A page that draws `content` with the resources `resources` and Helvetica, `/F1`, in a
/// document whose catalog has `root` for its `/StructTreeRoot`; and the objects `more`,
/// from 7 on.
fn page(content: &str, resources: &str, root: &str, more: &[String]) -> Document {
    let mut objects = vec![
        format!("<< /Type /Catalog /Pages 2 0 R /StructTreeRoot {root} >>"),
        "<< /Type /Pages /Count 1 /Kids [3 0 R] /MediaBox [0 0 400 400] >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /StructParents 0 /Contents 4 0 R /Resources 5 0 R >>"
            .to_owned(),
        stream("", content),
        format!("<< /Font << /F1 6 0 R >> {resources} >>"),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>"
            .to_owned(),
    ];
    objects.extend_from_slice(more);
    document(&objects)
}

/// What the first element of the type `kind` says of its text: what stands for it, what it
/// is short for and what it is in other words.
#[track_caller]
fn said(document: &Document, kind: &str) -> [Option<String>; 3] {
    let tree = document.structure().expect("a structure tree");
    let elements = tree.elements();
    let own = elements.iter().find(|own| own.raw_type == kind);
    let own = own.expect("an element of the type");
    [&own.actual_text, &own.expansion, &own.alt].map(Option::clone)
}

/// The same of each marked-content sequence of the first page, in the order they begin,
/// with its `/MCID`.
fn sequences(document: &Document) -> Vec<(Option<u32>, [Option<String>; 3])> {
    let page = read(&document.editor(), 0);
    let props = page.scopes().iter().map(|scope| {
        let props = scope.props.clone().unwrap_or_default();
        (props.mcid, [props.actual_text, props.expansion, props.alt])
    });
    props.collect()
}

fn words(text: &str) -> Option<String> {
    Some(text.to_owned())
}

/// The first page of `document` as `edit` has it, saved both ways, and what that wrote.
#[track_caller]
fn edited(
    label: &str,
    document: &Document,
    edit: impl FnOnce(&mut DocumentEditor, &PageObjects) -> Applied,
) -> (Document, Applied) {
    let mut editor = document.editor();
    let page = read(&editor, 0);
    let applied = edit(&mut editor, &page);
    (saved(label, &editor), applied)
}

fn given(object: usize, text: &str) -> Edit {
    Edit::Text {
        object: ObjectId::from(object),
        text: text.into(),
    }
}

fn taken_off(object: ObjectId) -> Edit {
    Edit::Remove { object }
}

/// The paragraph at `index` given `text`.
fn paragraph(
    index: usize,
    text: &'static str,
) -> impl FnOnce(&mut DocumentEditor, &PageObjects) -> Applied {
    move |editor, page| {
        let area = longer(&page.paragraphs()[index], BELOW);
        let edits = [ParagraphEdit::new(index, text).in_area(area)];
        let edited = edit_paragraphs(editor, page, &edits, &[]);
        edited.expect("the paragraph is edited").applied
    }
}

/// What an edit is, what it does and what [`LINE`] reads as then.
type Case = (
    &'static str,
    fn(&mut DocumentEditor, &PageObjects) -> Applied,
    &'static str,
);

const LINE: &str = "An old text of {{name}}";

/// Every way a text of a page gives way to another.
const EDITS: [Case; 7] = [
    (
        "a paragraph's text",
        |editor, page| paragraph(0, "A new text of {{name}}")(editor, page),
        "A new text of {{name}}",
    ),
    (
        "a run's text",
        |editor, page| apply(editor, page, &[given(0, "A new text ")]).expect("it is edited"),
        "A new text of {{name}}",
    ),
    (
        "a run's text, set",
        |editor, page| {
            let edits = [given(1, "of a run")];
            let edited = apply_with_faces(editor, page, &edits, &[]);
            edited.expect("it is edited").applied
        },
        "An old text of a run",
    ),
    (
        "a run that says nothing",
        |editor, page| apply(editor, page, &[given(1, "")]).expect("it is edited"),
        "An old text ",
    ),
    (
        "a run taken off",
        |editor, page| {
            let edits = [taken_off(ObjectId::from(0))];
            apply(editor, page, &edits).expect("it is edited")
        },
        "of {{name}}",
    ),
    (
        "both runs",
        |editor, page| {
            let edits = [given(0, "None"), given(1, " of it")];
            apply(editor, page, &edits).expect("it is edited")
        },
        "None of it",
    ),
    (
        "the value of a placeholder",
        |editor, page| {
            let value = [Placeholder::new("{{name}}", "Ada")];
            let replaced = replace_placeholders(editor, page, &value, &[]);
            replaced.expect("it is replaced").applied
        },
        "An old text of Ada",
    ),
];

/// [`LINE`] in two runs of one line.
const RUNS: &str = "(An old text ) Tj (of {{name}}) Tj";

/// **An element that says what stands for its text says the new text**, whatever edit that
/// is by; what the old one was short for it says no more, and what it is in other words it
/// goes on saying. It is so whether or not the parent tree has the element.
#[test]
fn an_element_says_the_new_text() {
    let line = format!("BT /F1 10 Tf 40 300 Td /P <</MCID 0>> BDC {RUNS} EMC ET");
    let element = "<< /Type /StructElem /S /P /P 7 0 R /Pg 3 0 R /K 0 /E (short) \
                   /ActualText (An old text of {{name}}) /Alt (A line of text) >>";
    for parents in ["/ParentTree 9 0 R", ""] {
        let tree = [
            format!("<< /Type /StructTreeRoot /K 8 0 R {parents} >>"),
            element.to_owned(),
            "<< /Nums [0 [8 0 R]] >>".to_owned(),
        ];
        let document = page(&line, "", "7 0 R", &tree);
        assert_eq!(text(&document, 0), format!("{LINE}\n"));
        for (label, edit, expected) in EDITS {
            let (is, applied) = edited(label, &document, edit);
            assert_eq!(
                said(&is, "P"),
                [words(expected), None, words("A line of text")],
                "{label}"
            );
            let read = is.page(0).expect("the page").structured_text();
            let read = read.expect("a structure tree").plain_text();
            assert_eq!(read, format!("{expected}\n"), "{label}");
            assert_eq!(applied.written.first(), Some(&at(8)), "{label}");
        }
    }

    // One that says nothing is left as it is.
    let tree = [
        "<< /Type /StructTreeRoot /K 8 0 R /ParentTree 9 0 R >>".to_owned(),
        "<< /Type /StructElem /S /P /P 7 0 R /Pg 3 0 R /K 0 >>".to_owned(),
        "<< /Nums [0 [8 0 R]] >>".to_owned(),
    ];
    let document = page(&line, "", "7 0 R", &tree);
    for (label, edit, _) in EDITS {
        let (_, applied) = edited(label, &document, edit);
        assert!(!applied.written.contains(&at(8)), "{label}");
        assert!(applied.written.contains(&at(4)), "{label}");
    }
}

/// The same of a marked-content sequence, whose property list is written where the sequence
/// begins or is one it names, which others may name too and which stays as it is.
#[test]
fn a_sequence_says_the_new_text() {
    let list = "/Lang (en) /E (short) /ActualText (An old text of {{name}}) /Alt (A line) /MCID 0";
    let written = format!("BT /F1 10 Tf 40 300 Td /Span <<{list}>> BDC {RUNS} EMC ET");
    let named = format!(
        "BT /F1 10 Tf 40 300 Td /Span /MC0 BDC {RUNS} EMC ET \
         /Span /MC0 BDC 40 200 20 20 re f EMC"
    );
    let own = [words(LINE), words("short"), words("A line")];
    let properties = format!("/Properties << /MC0 << {list} >> >>");
    for (line, properties) in [(&written, ""), (&named, &properties)] {
        let document = page(line, properties, "7 0 R", &[]);
        let others = sequences(&document).split_off(1);
        assert_eq!(sequences(&document)[0], (Some(0), own.clone()));
        for (label, edit, expected) in EDITS {
            let (is, _) = edited(label, &document, edit);
            let expected = [words(expected), None, words("A line")];
            let is = sequences(&is);
            assert_eq!(is[0], (Some(0), expected), "{label}");
            assert_eq!(is[1..], others, "{label}");
        }
    }
}

/// **An element is written where it is**: in an object of its own, among the kids of
/// another or as the only one, in an array that is an object, in the root of the tree or in
/// a root the catalog has written in it; and what stands beside it stays as it is.
#[test]
fn an_element_is_written_where_it_stands() {
    let line = "BT /F1 10 Tf 40 300 Td /P <</MCID 0>> BDC (An old text) Tj EMC ET";
    let own = "<< /S /P /Pg 3 0 R /K 0 /ActualText (An old text) >>";
    let beside = "<< /S /P /Pg 3 0 R /K 5 /ActualText (An old text beside it) >>";
    let marked = "<< /Type /MCR /Pg 3 0 R /MCID 6 >> << /Type /OBJR /Obj 3 0 R >>";
    let root = |kids: &str| format!("<< /Type /StructTreeRoot /K {kids} >>");
    let inside = |kids: &str| format!("<< /S /Div /Alt (All of it) /K {kids} >>");
    let ways = [
        ("7 0 R", vec![root("8 0 R"), own.to_owned()]),
        ("7 0 R", vec![root(own)]),
        (
            "7 0 R",
            vec![
                root(&format!("[{marked} 8 0 R {beside} {own}]")),
                beside.to_owned(),
            ],
        ),
        (
            "7 0 R",
            vec![root("8 0 R"), format!("[{beside} {own} {marked}]")],
        ),
        (
            "7 0 R",
            vec![
                root("[8 0 R]"),
                inside("9 0 R"),
                format!("[{own} {beside}]"),
            ],
        ),
        (
            "7 0 R",
            vec![root(&inside(&format!(
                "[{marked} {}]",
                inside(&inside(own))
            )))],
        ),
        (&root(&format!("[{beside} {own}]")), vec![]),
        (&root(&inside(own)), vec![]),
    ];
    for (root, tree) in ways {
        let label = format!("{root} {tree:?}");
        let document = page(line, "", root, &tree);
        let was = format!("{:?}", document.structure());
        let (is, _) = edited(&label, &document, paragraph(0, "A new text"));
        assert_eq!(text(&is, 0), "A new text\n");
        let old = "Some(\"An old text\")";
        assert_eq!(was.matches(old).count(), 1);
        assert_eq!(
            format!("{:?}", is.structure()),
            was.replace(old, "Some(\"A new text\")"),
            "{label}"
        );
    }

    // What the tree has for an element and is a stream as well stays that.
    let content = stream("/S /P /Pg 3 0 R /K 0 /ActualText (An old text)", line);
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R /StructTreeRoot << /K 4 0 R >> >>".to_owned(),
        "<< /Type /Pages /Count 1 /Kids [3 0 R] /MediaBox [0 0 400 400] >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>"
            .to_owned(),
        content,
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
    ];
    let document = document(&objects);
    let (is, _) = edited("a stream", &document, paragraph(0, "A new text"));
    assert_eq!(text(&is, 0), "A new text\n");
}

/// Of several that say what stands for a text, one inside another, the outermost is read:
/// it says the new text, and one inside it around what is new says nothing any more. One
/// that did not say what is shown says nothing.
#[test]
fn only_the_outermost_says_what_is_read() {
    let line = |outer: &str| {
        format!(
            "BT /F1 10 Tf 40 300 Td /Span <</ActualText ({outer})>> BDC \
             /Span <</ActualText (An old)>> BDC (An old) Tj EMC \
             /Span <</ActualText ( text)>> BDC ( text) Tj EMC EMC ET"
        )
    };
    let says = |document: &Document| -> Vec<Option<String>> {
        let all = sequences(document).into_iter();
        all.map(|(_, [stands, ..])| stands).collect()
    };
    let document = page(&line("An old text"), "", "7 0 R", &[]);
    for edit in [EDITS[1].1, |editor, page| {
        paragraph(0, "A new text")(editor, page)
    }] {
        let given = |editor: &mut DocumentEditor, page: &PageObjects| edit(editor, page);
        let (is, _) = edited("one in another", &document, given);
        let [outer, first, last] = &says(&is)[..] else {
            panic!("three sequences and no more");
        };
        assert_eq!(first, &None);
        assert_eq!(last, &words(" text"));
        assert!(outer
            .as_ref()
            .is_some_and(|says| says.starts_with("A new text")));
    }

    let elements = [
        "<< /K 8 0 R >>".to_owned(),
        "<< /S /Sect /ActualText (Something else) /K << /S /P /Pg 3 0 R /K 0 \
         /ActualText (An old text) >> >>"
            .to_owned(),
    ];
    let line = "BT /F1 10 Tf 40 300 Td /P <</MCID 0>> BDC (An old text) Tj EMC ET";
    let document = page(line, "", "7 0 R", &elements);
    let (is, _) = edited(
        "one that says another",
        &document,
        paragraph(0, "A new text"),
    );
    assert_eq!(said(&is, "Sect"), [None, None, None]);
    assert_eq!(said(&is, "P"), [None, None, None]);
    let read = is.page(0).expect("the page").structured_text();
    assert_eq!(read.expect("a tree").plain_text(), "A new text\n");
}

/// A run given another text and moved is drawn in its sequence where it goes, which says
/// that text there.
#[test]
fn a_sequence_moved_says_the_new_text() {
    let line = "/Span <</Lang (en) /ActualText (An old text)>> BDC \
                BT /F1 10 Tf 40 300 Td (An old text) Tj ET EMC \
                BT /F1 10 Tf 40 280 Td (Another line) Tj ET";
    let document = page(line, "", "7 0 R", &[]);
    let edits = [
        given(0, "A new text"),
        Edit::Move {
            object: ObjectId::from(0),
            before: ObjectId::from(2),
        },
    ];
    let edit = |editor: &mut DocumentEditor, page: &PageObjects| {
        apply(editor, page, &edits).expect("it is moved")
    };
    let (is, _) = edited("a run moved", &document, edit);
    assert_eq!(text(&is, 0), "Another line\nA new text\n");
    let content = content(&is, 0);
    assert_eq!(content.matches("/ActualText").count(), 1, "{content}");
    let (_, after) = content.split_once("(Another line)").expect("it is shown");
    assert!(
        after.contains("/Span <</Lang (en) /ActualText (A new text)>> BDC"),
        "{content}"
    );
}

/// What a form shows is said by the sequence it is drawn in and by one inside it, and by the
/// element that claims either; one that claims what is in the form, wherever that is drawn,
/// says another text once every drawing of it on the page does.
#[test]
fn what_a_form_shows_is_said_where_it_is_claimed() {
    let form = stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 400 400] /Resources 5 0 R",
        "/P <</MCID 0 /ActualText (An old text)>> BDC \
         BT /F1 10 Tf 40 0 Td (An old text) Tj ET EMC",
    );
    let claim = "<< /Type /MCR /Pg 3 0 R /Stm 9 0 R /MCID 0 >>";
    let tree = [
        "<< /K 8 0 R >>".to_owned(),
        format!("<< /S /P /ActualText (An old text) /K {claim} >>"),
        form,
    ];
    let drawn = |y: u32| format!("q 1 0 0 1 0 {y} cm /Fm Do Q");
    let resources = "/XObject << /Fm 9 0 R >>";

    let once = page(&drawn(300), resources, "7 0 R", &tree);
    let (is, _) = edited("a form drawn once", &once, paragraph(0, "A new text"));
    assert_eq!(said(&is, "P"), [words("A new text"), None, None]);
    assert_eq!(
        sequences(&is),
        [(Some(0), [words("A new text"), None, None])]
    );
    assert_eq!(text(&is, 0), "A new text\n");

    let twice = format!("{} {}", drawn(300), drawn(200));
    let twice = page(&twice, resources, "7 0 R", &tree);
    let form = |object: usize| ObjectId::from(object).child(0);
    let text_of = |object: usize| Edit::Text {
        object: form(object),
        text: "A new text".into(),
    };
    // Of one drawing of it alone, which is drawn as a copy then.
    let edits = [text_of(0)];
    let edit = |editor: &mut DocumentEditor, page: &PageObjects| {
        apply(editor, page, &edits).expect("it is edited")
    };
    let (is, _) = edited("one drawing of a form", &twice, edit);
    assert_eq!(said(&is, "P"), [words("An old text"), None, None]);
    let new = [words("A new text"), None, None];
    let old = [words("An old text"), None, None];
    assert_eq!(
        sequences(&is),
        [(Some(0), new.clone()), (Some(0), old.clone())]
    );
    // And of both.
    let edits = [text_of(0), text_of(1)];
    let edit = |editor: &mut DocumentEditor, page: &PageObjects| {
        apply(editor, page, &edits).expect("it is edited")
    };
    let (is, _) = edited("both drawings of a form", &twice, edit);
    assert_eq!(said(&is, "P"), new);
    assert_eq!(sequences(&is), [(Some(0), new.clone()), (Some(0), new)]);

    // The sequence of the page's own the form is drawn in, and the form taken off it.
    let around = "/P <</MCID 3 /ActualText (Read An old text now)>> BDC \
                  BT /F1 10 Tf 40 320 Td (Read ) Tj ET /Fm Do EMC";
    let plain = stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 400 400] /Resources 5 0 R",
        "BT /F1 10 Tf 40 300 Td (An old text now) Tj ET",
    );
    let tree = [
        "<< /K 8 0 R >>".to_owned(),
        "<< /S /P /Pg 3 0 R /ActualText (Read An old text now) /K 3 >>".to_owned(),
        plain,
    ];
    let document = page(around, resources, "7 0 R", &tree);
    type Edits<'e> = (&'e str, Vec<Edit>, &'e str);
    let cases: [Edits<'_>; 2] = [
        ("a run of a form", vec![text_of(1)], "Read A new text"),
        ("a form", vec![taken_off(ObjectId::from(1))], "Read"),
    ];
    for (label, edits, expected) in cases {
        let edit = |editor: &mut DocumentEditor, page: &PageObjects| {
            apply(editor, page, &edits).expect("it is edited")
        };
        let (is, _) = edited(label, &document, edit);
        assert_eq!(said(&is, "P"), [words(expected), None, None], "{label}");
        let expected = [(Some(3), [words(expected), None, None])];
        assert_eq!(sequences(&is), expected, "{label}");
    }
}

/// An element whose text goes on from one page to the next says the new text of the page
/// that is edited and the old one of the other; and once that is edited too the new one of
/// both.
#[test]
fn an_element_on_two_pages_says_what_each_does() {
    let mut builder = builder();
    let says = Tag::new(b"P").keyed(1, 1);
    let says = says.actual_text("A paragraph of one page and its end on another");
    for shown in ["A paragraph of one page", "and its end on another"] {
        builder.add_page(400.0, 400.0, |page| {
            page.tagged_with(&says, |page| {
                page.raw(format!("BT /F0 10 Tf 40 300 Td ({shown}) Tj ET").as_bytes());
            });
        });
    }
    let document = authored("a paragraph on two pages", builder.finish());
    let mut editor = document.editor();
    let pages = [0, 1].map(|index| read(&editor, index));
    paragraph(0, "A text of one page")(&mut editor, &pages[0]);
    let is = saved("the first page", &editor);
    let first = "A text of one page and its end on another";
    assert_eq!(said(&is, "P"), [words(first), None, None]);

    paragraph(0, "and the end of it")(&mut editor, &pages[1]);
    let is = saved("both pages", &editor);
    let both = "A text of one page and the end of it";
    assert_eq!(said(&is, "P"), [words(both), None, None]);
}
