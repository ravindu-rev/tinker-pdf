//! What `journal` drives: the states of a journal read over a fixed document, and what the
//! editor they make does from there.
//!
//! An input is what `DocumentEditor::journal_states` writes. A journal's file has a head
//! before that, with a digest of the whole that no mutation makes again, so an input is read
//! past the head, as one whose digest agrees.
//!
//! The target is one call to [`check`], which reads nothing but `std` and `tinker_pdf_cos`,
//! so `crates/tinker-pdf-cos/tests/journal_seeds.rs` includes this file by path, writes the
//! seeds, and replays them on stable through the run the target makes.

use std::fmt::Write as _;
use std::sync::Arc;

use tinker_pdf_cos::appearance::Turned;
use tinker_pdf_cos::{
    parse_object_at, CosDocument, Dict, DocumentEditor, FlattenPolicy, JournalError, ObjRef,
    Object, PdfString, Rect, StreamData, WarningSink, WriteMode, WriteOptions,
};

/// The most steps an input's journal is gone through either way.
const MAX_STEPS: usize = 8;

/// The objects of the document, the first of them its catalog: two pages, and on the first of
/// them a square nobody has drawn, a note with its window, and a square somebody has.
const OBJECTS: [&str; 10] = [
    "<< /Type /Catalog /Pages 2 0 R /Lang (en) >>",
    "<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] /MediaBox [0 0 300 400] >>",
    "<< /Type /Page /Parent 2 0 R /Contents 5 0 R /Resources << >> \
     /Annots [6 0 R 7 0 R 8 0 R 9 0 R] >>",
    "<< /Type /Page /Parent 2 0 R /Contents 5 0 R /Resources << >> >>",
    "<< /Length 26 >>\nstream\n0 0 1 rg 20 20 50 50 re f\n\nendstream",
    "<< /Type /Annot /Subtype /Square /P 3 0 R /F 4 /Rect [20 20 80 60] /C [0 0 1] >>",
    "<< /Type /Annot /Subtype /Text /P 3 0 R /F 28 /Rect [100 20 120 40] /Contents (a note) \
     /Popup 8 0 R >>",
    "<< /Type /Annot /Subtype /Popup /P 3 0 R /F 28 /Rect [120 20 190 90] /Parent 7 0 R >>",
    "<< /Type /Annot /Subtype /Square /P 3 0 R /F 4 /Rect [100 100 120 120] /C [0 1 0] \
     /AP << /N 10 0 R >> >>",
    "<< /Type /XObject /Subtype /Form /BBox [0 0 20 20] /Resources << >> /Length 25 >>\n\
     stream\n0 1 0 rg 2 2 16 16 re f \n\nendstream",
];

const fn at(number: u32) -> ObjRef {
    ObjRef::new(number, 0)
}

/// Its first page, the content of both, and what is on the first.
const PAGE: ObjRef = at(3);
const CONTENT: ObjRef = at(5);
const SQUARE: ObjRef = at(6);
const NOTE: ObjRef = at(7);
const PICTURED: ObjRef = at(9);

/// The document every input is a journal of.
pub fn document() -> Vec<u8> {
    let mut file = String::from("%PDF-1.7\n");
    let mut table = String::from("0000000000 65535 f \n");
    for (number, object) in (1..).zip(OBJECTS) {
        let _ = writeln!(table, "{:010} 00000 n ", file.len());
        let _ = write!(file, "{number} 0 obj\n{object}\nendobj\n");
    }
    let (start, size) = (file.len(), OBJECTS.len() + 1);
    let _ = write!(
        file,
        "xref\n0 {size}\n{table}trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n"
    );
    file.into_bytes()
}

fn opened() -> Arc<CosDocument> {
    Arc::new(CosDocument::open(document()).expect("it is a document"))
}

/// What `text` says, by the names of the document `editor` is of.
fn said(editor: &DocumentEditor, text: &str) -> Object {
    let names = editor.document().names_table();
    parse_object_at(text.as_bytes(), 0, names, &mut WarningSink::new()).object
}

fn dict(editor: &DocumentEditor, text: &str) -> Dict {
    said(editor, text).as_dict().cloned().unwrap_or_default()
}

/// A square on the first page whose colour is `colour` and whose flags are `flags`.
fn square(editor: &DocumentEditor, colour: &str, flags: u32) -> Dict {
    let square = format!(
        "<< /Type /Annot /Subtype /Square /P 3 0 R /F {flags} /Rect [20 20 80 60] /C [{colour}] >>"
    );
    dict(editor, &square)
}

/// What an update of the document and a rewrite of it are in the state `editor` is in.
fn saves(editor: &DocumentEditor) -> [Vec<u8>; 2] {
    [WriteMode::Incremental, WriteMode::Rewrite].map(|mode| {
        editor.save(&WriteOptions {
            mode,
            ..WriteOptions::default()
        })
    })
}

/// How many operations stand in the journal `editor` keeps.
fn standing(editor: &DocumentEditor) -> usize {
    editor.journal().map_or(0, |journal| journal.done.len())
}

/// Edits whatever the looks, the pages and the trailer that an editor holds decide.
fn edit(editor: &mut DocumentEditor) {
    let red = square(editor, "1 0 0", 4);
    let _ = editor.add_annotation(0, red.clone());
    let _ = editor.update_annotation(SQUARE, red, None);
    let _ = editor.refresh_annotations(0);
    let _ = editor.remove_annotation(NOTE);
    let _ = editor.flatten(&[0], FlattenPolicy::default());
    let _ = editor.insert_page(1, 100.0, 100.0);
    let _ = editor.delete_page(0);
    let _ = editor.set_title("After");
    let content = editor.stream_bytes(CONTENT).unwrap_or_default();
    let dict = Dict::new();
    editor.put_stream(
        CONTENT,
        StreamData {
            dict,
            data: content,
        },
    );
    editor.put(PICTURED, Object::Null);
}

/// Runs one input, and returns the editor it makes in the state it is of, or why it makes
/// none.
///
/// # Panics
/// Where the reader, or the editor it made, does not keep its word.
pub fn check(states: &[u8]) -> Result<DocumentEditor, JournalError> {
    assert!(
        DocumentEditor::resume(opened(), states).is_err(),
        "what has no head is read as a journal's file"
    );
    let mut editor = DocumentEditor::resume_from(opened(), states)?;

    // It is written as it was read, and then has one form.
    let again = editor.journal_states().expect("what was read is written");
    let other = DocumentEditor::resume_from(opened(), &again).expect("what is written is read");
    assert!(
        other.journal_states().as_ref() == Ok(&again),
        "a journal that was read is another when it is written"
    );
    let listed = |editor: &DocumentEditor| {
        let journal = editor.journal().expect("it keeps one");
        (journal.done, journal.undone, journal.forgotten)
    };
    assert_eq!(listed(&other), listed(&editor));
    assert!(saves(&other) == saves(&editor), "it is another document");

    // Every state it goes back to is there again on the way forth.
    let mut passed = vec![saves(&editor)];
    while passed.len() <= MAX_STEPS && editor.undo().is_some() {
        passed.push(saves(&editor));
    }
    passed.pop();
    while let Some(was) = passed.pop() {
        assert!(
            editor.redo().is_some(),
            "what was undone cannot be done again"
        );
        assert!(
            saves(&editor) == was,
            "an operation done again does another thing"
        );
    }

    // It is edited from there as any other is, and that can be undone.
    let (was, stood) = (saves(&editor), standing(&editor));
    editor.operation("edit", edit);
    if standing(&editor) > stood {
        assert_eq!(editor.undo().as_deref(), Some("edit"));
    }
    assert!(
        saves(&editor) == was,
        "an edit that is undone left something"
    );
    Ok(editor)
}

/// A session whose journal is a seed: what it is called, what is done in it, and how many of
/// its operations are undone at its end.
pub struct Session {
    pub name: &'static str,
    run: fn(&mut DocumentEditor),
    undone: usize,
}

/// A session for each kind of thing that the states of an editor hold.
pub const SESSIONS: [Session; 14] = [
    Session {
        name: "nothing-done",
        run: |_| {},
        undone: 0,
    },
    Session {
        name: "one-object-written",
        run: |editor| editor.put(SQUARE, Object::Dict(square(editor, "1 0 0", 4))),
        undone: 0,
    },
    Session {
        name: "every-kind-of-object",
        run: |editor| {
            let every = said(
                editor,
                "[null true false 0 -1 9223372036854775807 -9223372036854775808 0.5 -1.25 () \
                 (text) <FEFF00E9> / /A#20Name << >> [] 3 0 R 4 1 R \
                 << /A << /A#20Name [[[(text)]]] >> >>]",
            );
            editor.set_info(b"A Name", "text");
            let own = editor.allocate();
            editor.put_stated(own, every);
        },
        undone: 0,
    },
    Session {
        name: "streams-written",
        run: |editor| {
            for data in [&b"1 0 0 rg 20 20 50 50 re f"[..], b"", b"\x00\xff\x80"] {
                let dict = dict(editor, "<< /Mark (of a stream) >>");
                let data = data.to_vec();
                editor.put_stream(CONTENT, StreamData { dict, data });
            }
        },
        undone: 1,
    },
    Session {
        name: "objects-deleted",
        run: |editor| {
            let _ = editor.remove_annotation(PICTURED);
            let own = editor.allocate();
            editor.put(own, Object::Int(7));
            editor.delete(own);
        },
        undone: 0,
    },
    Session {
        name: "pages-moved",
        run: |editor| {
            let _ = editor.insert_page(1, 100.0, 100.0);
            let _ = editor.move_page(0, 2);
            let _ = editor.delete_page(0);
        },
        undone: 0,
    },
    Session {
        name: "looks-drawn-and-gone",
        run: |editor| {
            let _ = editor.redraw_annotation(SQUARE);
            let added = editor.add_annotation(0, square(editor, "1 0 0", 4));
            let _ = editor.redraw_annotation(NOTE);
            let _ = editor.update_annotation(SQUARE, square(editor, "0 1 1", 4), None);
            let _ = added.and_then(|added| editor.remove_annotation(added));
        },
        undone: 0,
    },
    Session {
        name: "looks-turned",
        run: |editor| {
            let rect = Rect {
                x0: 20.0,
                y0: 20.0,
                x1: 80.0,
                y1: 60.0,
            };
            // Three, four and five are the sides of a right-angled triangle.
            let (cos, sin) = (0.6, 0.8);
            for annotation in [SQUARE, PICTURED] {
                let now = editor.get(annotation);
                let now = now
                    .and_then(|now| now.as_dict().cloned())
                    .unwrap_or_default();
                let turned = Some(Turned { rect, cos, sin });
                let _ = editor.update_annotation(annotation, now, turned);
            }
        },
        undone: 1,
    },
    Session {
        name: "layers-for-what-is-flattened",
        run: |editor| {
            // One that is only printed, and one that is only seen.
            for (annotation, flags) in [(SQUARE, 36), (NOTE, 0)] {
                let own = square(editor, "1 0 0", flags);
                let _ = editor.update_annotation(annotation, own, None);
            }
            let _ = editor.flatten(&[0], FlattenPolicy::default());
        },
        undone: 0,
    },
    Session {
        name: "entries-of-the-trailer",
        run: |editor| {
            let _ = editor.set_title("Caf\u{e9}");
            let _ = editor.set_title("\u{e9}t\u{e9} \u{3bb}");
            let key = editor.intern(b"Mark");
            let _ = editor.set_trailer_entry(key, Object::String(PdfString::hex(vec![1, 2])));
        },
        undone: 1,
    },
    Session {
        name: "what-is-loose-left-out",
        run: |editor| {
            editor.shed_loose();
            editor.put(PICTURED, Object::Null);
        },
        undone: 1,
    },
    Session {
        name: "copies-of-objects",
        run: |editor| {
            let _ = editor.copy_object(&Object::Ref(PICTURED));
            let _ = editor.copy_object(&Object::Ref(PAGE));
        },
        undone: 0,
    },
    Session {
        name: "all-of-it-undone",
        run: edit,
        undone: usize::MAX,
    },
    Session {
        name: "operations-let-go",
        run: |editor| {
            for value in 0..6 {
                let data = vec![value; 64];
                let dict = Dict::new();
                editor.put_stream(CONTENT, StreamData { dict, data });
            }
            editor.limit_journal(1 << 10);
        },
        undone: 1,
    },
];

/// The seed of `session`: the states its journal holds at its end.
pub fn seed(session: &Session) -> Vec<u8> {
    let mut editor = DocumentEditor::new(opened());
    editor.keep_journal();
    (session.run)(&mut editor);
    for _ in 0..session.undone {
        if editor.undo().is_none() {
            break;
        }
    }
    editor.journal_states().expect("it keeps a journal")
}
