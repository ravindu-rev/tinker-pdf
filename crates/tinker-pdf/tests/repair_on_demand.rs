//! A damaged document repaired before it is edited, and one refused for what would
//! have to be (`docs/features/editing.md`, *Repaired before it is edited*).

mod render_support;
mod written_support;

use std::collections::BTreeSet;
use std::sync::Arc;

use proptest::prelude::*;
use render_support::{raw_pdf, raw_stream};
use tinker_pdf::structure::{self, StructureFaultKind};
use tinker_pdf::{
    Document, DocumentBuilder, DocumentEditor, Encryption, LadderLevel, ObjRef, Object, OpenError,
    OpenOptions, RepairError, SliceSource, WarningKind, WriteMode, WriteOptions,
};

/// What is on each page of [`sound`].
const TEXTS: [&str; 4] = ["Harbour", "Lighthouse", "Breakwater", "Tide"];

/// A document of four pages, each with a text of its own.
fn sound(object_streams: bool) -> Vec<u8> {
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_base_font(b"F1", b"Helvetica"));
    for text in TEXTS {
        builder.add_page(200.0, 300.0, |page| {
            page.text(b"F1", 14.0, 20.0, 250.0, text)
        });
    }
    let document = Document::open(builder.finish()).expect("it opens");
    let mut editor = document.editor();
    let _ = editor.set_title("Of the coast");
    editor.save(&WriteOptions {
        object_streams,
        // As it is written, so that what is damaged can be found in it.
        compress: false,
        ..WriteOptions::default()
    })
}

/// Where the last `what` is in `bytes`.
fn last(bytes: &[u8], what: &str) -> usize {
    let mut windows = bytes.windows(what.len());
    windows
        .rposition(|window| window == what.as_bytes())
        .expect(what)
}

/// Where the first `what` is in `bytes` that is not before `from`.
fn next(bytes: &[u8], from: usize, what: &str) -> usize {
    let mut windows = bytes[from..].windows(what.len());
    let at = windows.position(|window| window == what.as_bytes());
    from + at.expect(what)
}

/// `bytes` with `with` written over what is at `at`, so that all the rest is where it was.
fn overwritten(bytes: &[u8], at: usize, with: &str) -> Vec<u8> {
    let mut bytes = bytes.to_vec();
    let over = &mut bytes[at..at + with.len()];
    assert_ne!(over, with.as_bytes());
    over.copy_from_slice(with.as_bytes());
    bytes
}

/// A document damaged in one way.
struct Damaged {
    how: &'static str,
    bytes: Vec<u8>,
    /// What the first thing wrong in it is.
    kind: fn(WarningKind) -> bool,
    /// The rung it opens on.
    level: LadderLevel,
}

/// [`sound`], damaged in one way each: what opening it finds, and what only reading its
/// objects does.
fn damaged() -> Vec<Damaged> {
    let (plain, packed) = (sound(false), sound(true));
    let table = last(&plain, "xref\n0 ");
    let end = last(&plain, "startxref\n") + "startxref\n".len();
    // The last digit of where the first object is said to be: the row goes on with the
    // five of its generation.
    let digit = next(&plain, table, " n") - 7;
    let other = if plain[digit] == b'1' { "2" } else { "1" };
    vec![
        Damaged {
            how: "no way to the table",
            bytes: [&plain[..end], b"9", &plain[end..]].concat(),
            kind: |kind| kind == WarningKind::StartxrefUnusable,
            level: LadderLevel::Rescan,
        },
        Damaged {
            how: "cut off before the table",
            bytes: plain[..table].to_vec(),
            kind: |kind| kind == WarningKind::StartxrefMissing,
            level: LadderLevel::Rescan,
        },
        Damaged {
            how: "a row that says another place",
            bytes: overwritten(&plain, digit, other),
            kind: |kind| kind == WarningKind::ObjectHeaderMismatch,
            level: LadderLevel::Patch,
        },
        Damaged {
            how: "bytes before the header",
            bytes: [b"\n\n".as_slice(), &plain].concat(),
            kind: |kind| kind == WarningKind::HeaderNotAtStart,
            level: LadderLevel::Trust,
        },
        // What no open of it finds.
        Damaged {
            how: "a stream of another length",
            bytes: overwritten(&plain, next(&plain, 0, "/Length "), "/Length 9"),
            kind: |kind| matches!(kind, WarningKind::StreamLengthRecovered { .. }),
            level: LadderLevel::Trust,
        },
        Damaged {
            how: "an object with no end",
            bytes: overwritten(&plain, next(&plain, 0, "endobj"), "endofo"),
            kind: |kind| kind == WarningKind::MissingEndobj,
            level: LadderLevel::Trust,
        },
        Damaged {
            how: "a stream of objects that says it has more",
            bytes: overwritten(&packed, next(&packed, 0, "/N "), "/N 9"),
            kind: |kind| kind == WarningKind::ObjStmPairsTruncated,
            level: LadderLevel::Trust,
        },
    ]
}

fn refusing() -> OpenOptions {
    OpenOptions::default().with_repair_refused(true)
}

/// What each page of a document says.
fn texts(document: &Document) -> Vec<String> {
    let pages = (0..document.page_count()).filter_map(|page| document.page(page));
    pages
        .map(|page| page.text().plain_text().trim().to_string())
        .collect()
}

/// A damaged document that is repaired before it is edited keeps every edit, saved in
/// either way and opened again; and the mode that refuses a repair refuses it, by name.
#[test]
fn a_forced_repair_keeps_every_edit() {
    for Damaged {
        how,
        bytes,
        kind,
        level,
    } in damaged()
    {
        let source = Arc::new(SliceSource::new(bytes.clone()));
        for refused in [
            Document::open_with(bytes.clone(), &refusing()),
            Document::open_streaming_with(source, &refusing()),
        ] {
            match refused {
                Err(OpenError::NeedsRepair(why)) => assert!(kind(why.kind), "{how}: {why}"),
                other => panic!("{how}: {other:?}"),
            }
        }

        let document = Document::open(bytes.clone()).expect(how);
        assert_eq!(document.ladder_level(), level, "{how}");
        let first = document.first_repair().expect("it is in hand").expect(how);
        assert!(kind(first.kind), "{how}: {first}");

        let repaired = document.repaired().expect(how);
        assert_eq!(repaired.ladder_level(), LadderLevel::Rescan, "{how}");
        assert_eq!(texts(&repaired), TEXTS, "{how}");
        // Nothing is left to be repaired by what reads it from here on.
        let told = repaired.warnings();
        assert_eq!(repaired.metadata().title.as_deref(), Some("Of the coast"));
        assert_eq!(repaired.warnings(), told, "{how}");

        let mut editor = repaired.editor();
        let _ = editor.set_title("Of the sea");
        assert!(editor.rotate_page(1, 90));
        assert!(editor.delete_page(2));
        assert!(editor.move_page(2, 0));
        for mode in [WriteMode::Rewrite, WriteMode::Incremental] {
            let options = WriteOptions {
                mode,
                ..WriteOptions::default()
            };
            let saved = editor.save(&options);
            let saved = match mode {
                WriteMode::Rewrite => written_support::authored(how, saved),
                _ => Document::open(saved).expect(how),
            };
            assert_eq!(saved.ladder_level(), LadderLevel::Trust, "{how} {mode:?}");
            assert_eq!(
                texts(&saved),
                ["Tide", "Harbour", "Lighthouse"],
                "{how} {mode:?}"
            );
            let page = saved.page(2).expect("it has three");
            assert_eq!(page.rotation(), 90, "{how} {mode:?}");
            assert_eq!(saved.metadata().title.as_deref(), Some("Of the sea"));
            if mode == WriteMode::Rewrite {
                assert_eq!(saved.first_repair(), Ok(None), "{how}");
            }
        }
    }
}

/// A sound document is refused by no mode, and repaired it is what it was, object for
/// object.
#[test]
fn a_sound_document_is_left_what_it_is() {
    let committed = |name: &str| {
        let path = format!("{}/../../testdata/{name}.pdf", env!("CARGO_MANIFEST_DIR"));
        std::fs::read(&path).expect("it is committed")
    };
    let mut inputs = vec![sound(false), sound(true)];
    inputs.extend(
        [
            "annotations",
            "form-fields",
            "outline-3level",
            "simple-text",
        ]
        .map(committed),
    );
    for bytes in inputs {
        let document = Document::open_with(bytes, &refusing()).expect("it is sound");
        assert_eq!(document.first_repair(), Ok(None));
        let repaired = document.repaired().expect("it has objects");
        let kinds: Vec<WarningKind> = repaired.warnings().iter().map(|one| one.kind).collect();
        assert_eq!(kinds, [WarningKind::DocumentRescanned]);
        assert_eq!(texts(&repaired), texts(&document));
        assert_eq!(repaired.metadata(), document.metadata());
        let (was, is) = (document.editor(), repaired.editor());
        assert_eq!(is.page_refs(), was.page_refs());
        for num in 1..=was.document().max_object_number() {
            let at = tinker_pdf::ObjRef { num, gen: 0 };
            // One that no table has is no object of the document, and is in the file.
            if was.get(at).is_some_and(|object| object != Object::Null) {
                assert_eq!(is.get(at), was.get(at), "{num}");
            }
        }
    }
}

/// An encrypted document is repaired once it is open, what its object streams hold with
/// the rest.
#[test]
fn an_encrypted_document_is_repaired_once_it_is_open() {
    let document = Document::open(sound(false)).expect("it opens");
    for object_streams in [false, true] {
        let sealed = document.editor().save(&WriteOptions {
            object_streams,
            encryption: Some(Encryption {
                user_password: "a".to_string(),
                owner_password: "b".to_string(),
                permissions: -4,
                entropy: [0x5A; 48],
            }),
            ..WriteOptions::default()
        });
        let end = last(&sealed, "startxref");
        let damaged = Document::open(&sealed[..end]).expect("it opens");
        assert!(matches!(damaged.repaired(), Err(RepairError::Locked)));
        damaged.authenticate("a").expect("it is the password");
        let repaired = damaged.repaired().expect("it has objects");
        assert_eq!(texts(&repaired), TEXTS);
        assert_eq!(repaired.metadata(), document.metadata());

        // Sound, it is refused for nothing, locked or not.
        let sealed = Document::open_with(sealed, &refusing()).expect("it is sound");
        assert_eq!(sealed.first_repair(), Ok(None));
        sealed.authenticate("b").expect("it is the other");
        assert_eq!(sealed.first_repair(), Ok(None));
    }
}

/// Only a table says that an object was taken out, and a repair has none: it is there
/// again, as the documentation says.
#[test]
fn an_object_that_was_taken_out_is_there_again() {
    let document = Document::open(sound(false)).expect("it opens");
    let mut editor = document.editor();
    let at = editor.allocate();
    editor.put(at, Object::Int(7));
    let mut bytes = editor.save(&WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    });
    let end = last(&bytes, "startxref\n") + "startxref\n".len();
    let previous = bytes[end..].iter().map(|byte| char::from(*byte));
    let previous: String = previous.take_while(char::is_ascii_digit).collect();
    let root = document
        .cos()
        .trailer()
        .get_ref(document.cos().intern(b"Root"));
    let root = root.expect("a trailer names one").num;
    // A revision that has the object among the free ones (7.5.4), and writes nothing.
    let (table, size) = (bytes.len(), at.num + 1);
    let revision = format!(
        "xref\n{} 1\n0000000000 00001 f \ntrailer\n<< /Size {size} /Root {root} 0 R /Prev {previous} >>\n\
         startxref\n{table}\n%%EOF\n",
        at.num,
    );
    bytes.extend(revision.into_bytes());
    let document = Document::open(bytes).expect("it opens");
    assert_eq!(document.ladder_level(), LadderLevel::Trust);
    assert_eq!(document.editor().get(at), Some(Object::Null));
    let repaired = document.repaired().expect("it has objects");
    assert_eq!(repaired.editor().get(at), Some(Object::Int(7)));
    assert_eq!(texts(&repaired), TEXTS);
}

/// A page with twelve marked sequences and a structure tree: `root` is what its root has
/// beside its type, and `elements` are the objects from 6 on.
fn tagged(root: &str, elements: &[&str]) -> Vec<u8> {
    let marks: String = (0..12)
        .map(|mark| format!("/P << /MCID {mark} >> BDC 0 0 1 1 re f EMC\n"))
        .collect();
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R /MarkInfo << /Marked true >> \
           /StructTreeRoot 5 0 R >>"
            .to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 99 99] /Contents 4 0 R >>".to_vec(),
        raw_stream("", marks.as_bytes()),
        format!("<< /Type /StructTreeRoot {root} >>").into_bytes(),
    ];
    objects.extend(elements.iter().map(|element| element.as_bytes().to_vec()));
    raw_pdf(&objects)
}

/// The object `num`, as a file states it.
fn at(num: u32) -> ObjRef {
    ObjRef { num, gen: 0 }
}

/// A tree with something wrong with it, what that is, and the tree it is mended to.
struct Mended {
    how: &'static str,
    /// What the root has, and has once it is mended.
    root: [&'static str; 2],
    is: Vec<&'static str>,
    faults: Vec<(Option<u32>, &'static str, StructureFaultKind)>,
    /// The elements, and those that are added after them.
    becomes: Vec<&'static str>,
}

/// Each thing that can be wrong with a tree.
fn mended() -> Vec<Mended> {
    use StructureFaultKind::{
        Attribute, ColumnSpan, Cycle, Header, Missing, Parent, Repeated, RowSpan, ShortRow,
    };
    let attribute = |key: &str| Attribute {
        key: key.to_string(),
    };
    vec![
        Mended {
            how: "a parent that is another element, none, or nothing",
            root: ["/K [6 0 R]"; 2],
            is: vec![
                "<< /S /Document /P 5 0 R /K [7 0 R 8 0 R 9 0 R 10 0 R] /Pg 3 0 R >>",
                "<< /S /Sect /P 8 0 R /K 0 >>",
                "<< /S /P /K 1 >>",
                "<< /S /P /P 99 0 R /K 2 >>",
                // 7.3.10: an element, and its parent, by a reference to a reference.
                "11 0 R",
                "<< /S /P /P 12 0 R /K 3 >>",
                "6 0 R",
            ],
            faults: vec![
                (
                    Some(7),
                    "Sect",
                    Parent {
                        stated: Some(at(8)),
                        is: at(6),
                    },
                ),
                (
                    Some(8),
                    "P",
                    Parent {
                        stated: None,
                        is: at(6),
                    },
                ),
                (
                    Some(9),
                    "P",
                    Parent {
                        stated: Some(at(99)),
                        is: at(6),
                    },
                ),
            ],
            becomes: vec![
                "<< /S /Document /P 5 0 R /K [7 0 R 8 0 R 9 0 R 10 0 R] /Pg 3 0 R >>",
                "<< /S /Sect /P 6 0 R /K 0 >>",
                "<< /S /P /K 1 /P 6 0 R >>",
                "<< /S /P /P 6 0 R /K 2 >>",
                "11 0 R",
                "<< /S /P /P 12 0 R /K 3 >>",
                "6 0 R",
            ],
        },
        Mended {
            how: "elements that are in themselves",
            root: ["/K 6 0 R"; 2],
            is: vec![
                "<< /S /Document /P 5 0 R /K [7 0 R 6 0 R] /Pg 3 0 R >>",
                "<< /S /Sect /P 6 0 R /K [0 8 0 R 5 0 R] >>",
                "<< /S /P /P 7 0 R /K [1 6 0 R 2] >>",
            ],
            faults: vec![
                (Some(6), "Document", Cycle { kid: at(6) }),
                (Some(7), "Sect", Cycle { kid: at(5) }),
                (Some(8), "P", Cycle { kid: at(6) }),
            ],
            becomes: vec![
                "<< /S /Document /P 5 0 R /K [7 0 R] /Pg 3 0 R >>",
                "<< /S /Sect /P 6 0 R /K [0 8 0 R] >>",
                "<< /S /P /P 7 0 R /K [1 2] >>",
            ],
        },
        Mended {
            how: "kids that are nothing",
            root: ["/K [6 0 R 99 0 R]", "/K [6 0 R]"],
            is: vec![
                "<< /S /Document /P 5 0 R /K [98 0 R 7 0 R 0 8 0 R] /Pg 3 0 R >>",
                "<< /S /P /P 6 0 R /K 97 0 R >>",
                "null",
            ],
            faults: vec![
                (Some(5), "StructTreeRoot", Missing { kid: at(99) }),
                (Some(6), "Document", Missing { kid: at(98) }),
                (Some(6), "Document", Missing { kid: at(8) }),
                (Some(7), "P", Missing { kid: at(97) }),
            ],
            becomes: vec![
                "<< /S /Document /P 5 0 R /K [7 0 R 0] /Pg 3 0 R >>",
                "<< /S /P /P 6 0 R >>",
                "null",
            ],
        },
        Mended {
            how: "elements in two places",
            root: ["/K [6 0 R 7 0 R]"; 2],
            is: vec![
                // The second is where its `/P` says, and the third where it is first.
                "<< /S /Sect /P 5 0 R /K [8 0 R 9 0 R 0 9 0 R] /Pg 3 0 R >>",
                "<< /S /Sect /P 5 0 R /K 10 0 R /Pg 3 0 R >>",
                "<< /S /P /P 7 0 R /K 1 >>",
                "<< /S /P /P 6 0 R /K 2 >>",
                "[8 0 R 3 9 0 R]",
            ],
            faults: vec![
                (Some(6), "Sect", Repeated { kid: at(8) }),
                (Some(6), "Sect", Repeated { kid: at(9) }),
                (Some(7), "Sect", Repeated { kid: at(9) }),
            ],
            becomes: vec![
                "<< /S /Sect /P 5 0 R /K [9 0 R 0] /Pg 3 0 R >>",
                "<< /S /Sect /P 5 0 R /K [8 0 R 3] /Pg 3 0 R >>",
                "<< /S /P /P 7 0 R /K 1 >>",
                "<< /S /P /P 6 0 R /K 2 >>",
                "[8 0 R 3 9 0 R]",
            ],
        },
        Mended {
            how: "cells that span what is not there, and rows that end early",
            root: ["/K 6 0 R"; 2],
            is: vec![
                "<< /S /Table /P 5 0 R /K [7 0 R 8 0 R 9 0 R 17 0 R] /Pg 3 0 R >>",
                "<< /S /TR /P 6 0 R /K [10 0 R 11 0 R] >>",
                "<< /S /TR /P 6 0 R /K [12 0 R 13 0 R 14 0 R] >>",
                "<< /S /TR /P 6 0 R /K 15 0 R >>",
                // Three columns, and it says four.
                "<< /S /TH /P 7 0 R /K 0 /A << /O /Table /ColSpan 2 >> >>",
                "<< /S /TH /P 7 0 R /K 1 /A [<< /O /Layout /Width 9 >> 16 0 R] >>",
                "<< /S /TD /P 8 0 R /K 2 >>",
                // Three rows are left, and it says four.
                "<< /S /TD /P 8 0 R /K 3 /A << /RowSpan 4 /O /Table >> >>",
                "<< /S /TD /P 8 0 R /K 4 >>",
                // The one before it comes down into its second column.
                "<< /S /TD /P 9 0 R /K 5 /A << /O /Table /ColSpan 2 >> >>",
                "<< /O /Table /ColSpan 2 /Scope /Column >>",
                "<< /S /TR /P 6 0 R /K [18 0 R 19 0 R] >>",
                "<< /S /TD /P 17 0 R /K 6 >>",
                "<< /S /TD /P 17 0 R /K 7 >>",
            ],
            faults: vec![
                (Some(11), "TH", ColumnSpan { stated: 2, fits: 1 }),
                (Some(13), "TD", RowSpan { stated: 4, fits: 3 }),
                (Some(15), "TD", ColumnSpan { stated: 2, fits: 1 }),
                (
                    Some(9),
                    "TR",
                    ShortRow {
                        filled: 2,
                        columns: 3,
                    },
                ),
            ],
            becomes: vec![
                "<< /S /Table /P 5 0 R /K [7 0 R 8 0 R 9 0 R 17 0 R] /Pg 3 0 R >>",
                "<< /S /TR /P 6 0 R /K [10 0 R 11 0 R] >>",
                "<< /S /TR /P 6 0 R /K [12 0 R 13 0 R 14 0 R] >>",
                "<< /S /TR /P 6 0 R /K [15 0 R 20 0 R] >>",
                "<< /S /TH /P 7 0 R /K 0 /A << /O /Table /ColSpan 2 >> >>",
                "<< /S /TH /P 7 0 R /K 1 /A [<< /O /Layout /Width 9 >> \
                 << /O /Table /ColSpan 1 /Scope /Column >>] >>",
                "<< /S /TD /P 8 0 R /K 2 >>",
                "<< /S /TD /P 8 0 R /K 3 /A << /RowSpan 3 /O /Table >> >>",
                "<< /S /TD /P 8 0 R /K 4 >>",
                "<< /S /TD /P 9 0 R /K 5 /A << /O /Table /ColSpan 1 >> >>",
                "<< /O /Table /ColSpan 2 /Scope /Column >>",
                "<< /S /TR /P 6 0 R /K [18 0 R 19 0 R] >>",
                "<< /S /TD /P 17 0 R /K 6 >>",
                "<< /S /TD /P 17 0 R /K 7 >>",
                "<< /Type /StructElem /S /TD /P 9 0 R >>",
            ],
        },
        Mended {
            how: "a table too narrow for the cells of one of its rows",
            root: ["/K 6 0 R /ClassMap << /Wide [<< /O /Table /ColSpan 3 >> 0] >>"; 2],
            is: vec![
                "<< /S /Table /P 5 0 R /K [<< /S /Caption /K 0 >> 7 0 R 8 0 R] /Pg 3 0 R >>",
                "<< /S /THead /P 6 0 R /K 9 0 R >>",
                "<< /S /TBody /P 6 0 R /K [10 0 R 11 0 R] >>",
                "<< /S /TR /P 7 0 R /K 12 0 R >>",
                "<< /S /TR /P 8 0 R /K [13 0 R 14 0 R] >>",
                "<< /S /TR /P 8 0 R /K [15 0 R 16 0 R] >>",
                // Its class says three.
                "<< /S /TH /P 9 0 R /K 1 /C /Wide >>",
                "<< /S /TD /P 10 0 R /K 2 >>",
                "<< /S /TD /P 10 0 R /K 3 >>",
                "<< /S /TD /P 11 0 R /K 4 >>",
                "<< /S /TD /P 11 0 R /K 5 >>",
            ],
            faults: vec![(Some(12), "TH", ColumnSpan { stated: 3, fits: 2 })],
            becomes: vec![
                "<< /S /Table /P 5 0 R /K [<< /S /Caption /K 0 >> 7 0 R 8 0 R] /Pg 3 0 R >>",
                "<< /S /THead /P 6 0 R /K 9 0 R >>",
                "<< /S /TBody /P 6 0 R /K [10 0 R 11 0 R] >>",
                "<< /S /TR /P 7 0 R /K 12 0 R >>",
                "<< /S /TR /P 8 0 R /K [13 0 R 14 0 R] >>",
                "<< /S /TR /P 8 0 R /K [15 0 R 16 0 R] >>",
                "<< /S /TH /P 9 0 R /K 1 /C /Wide /A << /O /Table /ColSpan 2 >> >>",
                "<< /S /TD /P 10 0 R /K 2 >>",
                "<< /S /TD /P 10 0 R /K 3 >>",
                "<< /S /TD /P 11 0 R /K 4 >>",
                "<< /S /TD /P 11 0 R /K 5 >>",
            ],
        },
        Mended {
            how: "a row with more cells than the others are wide",
            root: ["/K 6 0 R"; 2],
            is: vec![
                // A table by what its namespace says of its type.
                "<< /S /Grid /NS 12 0 R /P 5 0 R /K [7 0 R 8 0 R << /S /TR >>] /Pg 3 0 R >>",
                "<< /S /TR /P 6 0 R /K [9 0 R] >>",
                "<< /S /TR /P 6 0 R /K [10 0 R 11 0 R] >>",
                "<< /S /TD /P 7 0 R /K 0 >>",
                "<< /S /TD /P 8 0 R /K 1 >>",
                "<< /S /TD /P 8 0 R /K 2 >>",
                "13 0 R",
                "<< /Type /Namespace /NS (urn:grid) /RoleMapNS << /Grid /Table >> >>",
            ],
            faults: vec![
                (
                    Some(7),
                    "TR",
                    ShortRow {
                        filled: 1,
                        columns: 2,
                    },
                ),
                (
                    None,
                    "TR",
                    ShortRow {
                        filled: 0,
                        columns: 2,
                    },
                ),
            ],
            becomes: vec![
                "<< /S /Grid /NS 12 0 R /P 5 0 R /K [7 0 R 8 0 R << /S /TR /K [\
                 << /Type /StructElem /S /TD >> << /Type /StructElem /S /TD >>] >>] \
                 /Pg 3 0 R >>",
                "<< /S /TR /P 6 0 R /K [9 0 R 14 0 R] >>",
                "<< /S /TR /P 6 0 R /K [10 0 R 11 0 R] >>",
                "<< /S /TD /P 7 0 R /K 0 >>",
                "<< /S /TD /P 8 0 R /K 1 >>",
                "<< /S /TD /P 8 0 R /K 2 >>",
                "13 0 R",
                "<< /Type /Namespace /NS (urn:grid) /RoleMapNS << /Grid /Table >> >>",
                "<< /Type /StructElem /S /TD /P 7 0 R >>",
            ],
        },
        Mended {
            how: "attributes of a table with no value of theirs",
            root: [
                "/K 6 0 R /ClassMap << /Side << /O /Table /Scope /row >> >>",
                "/K 6 0 R /ClassMap << /Side << /O /Table /Scope /Row >> >>",
            ],
            is: vec![
                "<< /S /Table /P 5 0 R /K [7 0 R 8 0 R] /Pg 3 0 R \
                 /A << /O /Table /Summary 7 /Short (Rain) >> >>",
                "<< /S /TR /P 6 0 R /K [9 0 R 10 0 R] >>",
                "<< /S /TR /P 6 0 R /K [11 0 R 12 0 R] >>",
                "<< /S /TH /P 7 0 R /K 0 /ID (month) /C /Side \
                 /A << /O /Table /Scope /col /RowSpan 1.0 >> >>",
                "<< /S /TH /P 7 0 R /K 1 /ID (rain) /A << /O /Table /Scope /All /ColSpan 0 >> >>",
                "<< /S /TD /P 8 0 R /K 2 /ID (march) /A << /O /Table /Headers (month) >> >>",
                "<< /S /TD /P 8 0 R /K 3 \
                 /A << /O /Table /Headers [(rain) 4 (march) (snow)] >> >>",
            ],
            faults: vec![
                (None, "Side", attribute("Scope")),
                (Some(6), "Table", attribute("Summary")),
                (Some(9), "TH", attribute("RowSpan")),
                (Some(9), "TH", attribute("Scope")),
                (Some(10), "TH", attribute("ColSpan")),
                (Some(10), "TH", attribute("Scope")),
                (Some(11), "TD", attribute("Headers")),
                (Some(12), "TD", attribute("Headers")),
                (
                    Some(12),
                    "TD",
                    Header {
                        id: b"march".to_vec(),
                    },
                ),
                (
                    Some(12),
                    "TD",
                    Header {
                        id: b"snow".to_vec(),
                    },
                ),
            ],
            becomes: vec![
                "<< /S /Table /P 5 0 R /K [7 0 R 8 0 R] /Pg 3 0 R \
                 /A << /O /Table /Short (Rain) >> >>",
                "<< /S /TR /P 6 0 R /K [9 0 R 10 0 R] >>",
                "<< /S /TR /P 6 0 R /K [11 0 R 12 0 R] >>",
                "<< /S /TH /P 7 0 R /K 0 /ID (month) /C /Side \
                 /A << /O /Table /Scope /Column /RowSpan 1 >> >>",
                "<< /S /TH /P 7 0 R /K 1 /ID (rain) /A << /O /Table >> >>",
                "<< /S /TD /P 8 0 R /K 2 /ID (march) /A << /O /Table /Headers [(month)] >> >>",
                "<< /S /TD /P 8 0 R /K 3 /A << /O /Table /Headers [(rain)] >> >>",
            ],
        },
    ]
}

/// Each defect of a tree is told by its name and the element it is of and mended, and what
/// is saved says of its elements what a tree without it does; a tree that has none is left
/// what it is, byte for byte (14.7.2, 14.8.5.7).
#[test]
fn structure_repairs_hold_to_known_defects() {
    for Mended {
        how,
        root,
        is,
        faults,
        becomes,
    } in mended()
    {
        let input = tagged(root[0], &is);
        let document = Document::open(input.clone()).expect(how);
        let found = structure::check(&document);
        let told: Vec<(Option<u32>, &str, StructureFaultKind)> = found
            .faults
            .iter()
            .map(|fault| {
                let element = fault.element.map(|element| element.num);
                (element, &*fault.name, fault.kind.clone())
            })
            .collect();
        assert_eq!(told, faults, "{how}");
        assert!(found.is_whole, "{how}");
        // Each is told in words that are its own.
        let said: BTreeSet<String> = found.faults.iter().map(ToString::to_string).collect();
        assert_eq!(said.len(), faults.len(), "{how}: {said:?}");

        let mut editor = document.editor();
        assert_eq!(structure::repair(&mut editor), found, "{how}");
        let expected = Document::open(tagged(root[1], &becomes)).expect(how);
        for mode in [WriteMode::Incremental, WriteMode::Rewrite] {
            let options = WriteOptions {
                mode,
                ..WriteOptions::default()
            };
            let saved = written_support::rewritten(how, &input, editor.save(&options));
            assert_eq!(structure::check(&saved).faults, [], "{how} {mode:?}");
            let tree = |document: &Document| format!("{:#?}", document.structure());
            assert_eq!(tree(&saved), tree(&expected), "{how} {mode:?}");
        }
        // Object for object, the elements are those of the tree without it.
        let mut sound = expected.editor();
        for num in 5..=sound.document().max_object_number() {
            let (is, becomes) = (written(&editor, at(num)), written(&sound, at(num)));
            assert_eq!(is, becomes, "{how}: {num}");
        }
        assert_eq!(structure::check(&expected).faults, [], "{how}");
        let found = structure::repair(&mut sound);
        assert!(found.faults.is_empty() && found.is_whole, "{how}");
        assert!(!sound.is_dirty(), "{how}");
        for mode in [WriteMode::Incremental, WriteMode::Rewrite] {
            let options = WriteOptions {
                mode,
                ..WriteOptions::default()
            };
            let untouched = expected.editor().save(&options);
            assert!(sound.save(&options) == untouched, "{how} {mode:?}");
        }
    }
}

/// The object `at` as text, the entries of each dictionary by their keys.
fn written(editor: &DocumentEditor, at: ObjRef) -> String {
    fn text(editor: &DocumentEditor, object: &Object) -> String {
        let name = |name| {
            let bytes = editor.document().name_bytes(name).expect("it has one");
            format!("/{}", String::from_utf8_lossy(&bytes))
        };
        match object {
            Object::Name(of) => name(*of),
            Object::String(string) => format!("({})", String::from_utf8_lossy(&string.bytes)),
            Object::Ref(at) => format!("{} {} R", at.num, at.gen),
            Object::Array(items) => {
                let items: Vec<String> = items.iter().map(|item| text(editor, item)).collect();
                format!("[{}]", items.join(" "))
            }
            Object::Dict(dict) => {
                let entries = dict.iter();
                let mut entries: Vec<String> = entries
                    .map(|(key, value)| format!("{} {}", name(*key), text(editor, value)))
                    .collect();
                entries.sort();
                format!("<< {} >>", entries.join(" "))
            }
            other => format!("{other:?}"),
        }
    }
    let object = editor.get(at).expect("it is there");
    text(editor, &object)
}

/// A document with no structure tree, and one whose tree is written in the catalog.
#[test]
fn a_tree_that_is_none_or_no_object_is_gone_through() {
    let none = Document::open(sound(false)).expect("it opens");
    let mut editor = none.editor();
    assert!(structure::check(&none).is_whole);
    assert!(structure::repair(&mut editor).faults.is_empty());
    assert!(!editor.is_dirty());

    let direct = raw_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R /MarkInfo << /Marked true >> \
           /StructTreeRoot << /Type /StructTreeRoot /K [4 0 R 4 0 R] >> >>"
            .to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 99 99] >>".to_vec(),
        b"<< /S /P >>".to_vec(),
    ]);
    let mut editor = Document::open(direct).expect("it opens").editor();
    let found = structure::repair(&mut editor);
    // There is no object for the `/P` of the element to name.
    let told: Vec<_> = found.faults.iter().map(|fault| &fault.kind).collect();
    assert_eq!(told, [&StructureFaultKind::Repeated { kid: at(4) }]);
    let saved = Document::open(editor.save(&WriteOptions::default())).expect("it opens");
    assert!(structure::check(&saved).faults.is_empty());
    assert_eq!(saved.structure().expect("it has one").elements().len(), 1);
}

/// What an arbitrary element has among its kids.
#[derive(Clone, Debug)]
enum Kid {
    /// The element of this place, the root for 0 and nothing past the last.
    Element(usize),
    Mark(u32),
    /// One that is written in it, with these.
    Inside(&'static str, Vec<usize>),
}

#[derive(Clone, Debug)]
struct Element {
    kind: &'static str,
    parent: Option<usize>,
    kids: Vec<Kid>,
    /// Its columns and rows, and the header it names.
    spans: Option<(i64, i64)>,
    header: Option<usize>,
}

fn element() -> impl Strategy<Value = Element> {
    // Mostly what a table is of, so that some are.
    let kind = prop::sample::select(&["Table", "TR", "TR", "TH", "TD", "TD", "TBody", "P"][..]);
    let inside = (
        prop::sample::select(&["TR", "TD", "P"][..]),
        prop::collection::vec(0..16usize, 0..3),
    );
    let kid = prop_oneof![
        6 => (0..16usize).prop_map(Kid::Element),
        1 => (0..12u32).prop_map(Kid::Mark),
        1 => inside.prop_map(|(kind, kids)| Kid::Inside(kind, kids)),
    ];
    (
        kind,
        prop::option::of(0..16usize),
        prop::collection::vec(kid, 0..5),
        prop::option::of((-1..5i64, -1..5i64)),
        prop::option::of(0..16usize),
    )
        .prop_map(|(kind, parent, kids, spans, header)| Element {
            kind,
            parent,
            kids,
            spans,
            header,
        })
}

impl Element {
    /// It as an object, the element of the place 0 being the root.
    fn text(&self, id: usize) -> String {
        let of = |place: usize| format!("{} 0 R", place + 5);
        let mut out = format!("<< /S /{} /Pg 3 0 R /ID ({id}) /K [", self.kind);
        for kid in &self.kids {
            out += &match kid {
                Kid::Element(place) => of(*place),
                Kid::Mark(mark) => mark.to_string(),
                Kid::Inside(kind, kids) => {
                    let kids: Vec<String> = kids.iter().map(|kid| of(*kid)).collect();
                    format!("<< /S /{kind} /K [{}] >>", kids.join(" "))
                }
            };
            out.push(' ');
        }
        out.push(']');
        if let Some(parent) = self.parent {
            out += &format!(" /P {}", of(parent));
        }
        out += " /A [<< /O /Table";
        if let Some((columns, rows)) = self.spans {
            out += &format!(" /ColSpan {columns} /RowSpan {rows}");
        }
        if let Some(header) = self.header {
            out += &format!(" /Headers [({header})]");
        }
        out + " >>] >>"
    }

    fn elements(&self) -> Vec<usize> {
        let kids = self.kids.iter();
        kids.flat_map(|kid| match kid {
            Kid::Element(place) => vec![*place],
            Kid::Mark(_) => Vec::new(),
            Kid::Inside(_, kids) => kids.clone(),
        })
        .collect()
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 256, ..ProptestConfig::default() })]

    /// Whatever is wrong with a tree, once it is mended nothing is, and each element that
    /// was in it is there once.
    #[test]
    fn a_mended_tree_has_nothing_wrong_with_it(
        first in prop::collection::vec(1..16usize, 1..4),
        elements in prop::collection::vec(element(), 1..15),
    ) {
        let named: Vec<String> = first.iter().map(|place| format!("{} 0 R", place + 5)).collect();
        let texts: Vec<String> = (1..).zip(&elements).map(|(id, one)| one.text(id)).collect();
        let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
        let input = tagged(&format!("/K [{}]", named.join(" ")), &texts);

        let mut reached = BTreeSet::new();
        let mut next = first;
        while let Some(place) = next.pop() {
            let one = place.checked_sub(1).and_then(|at| elements.get(at));
            if let Some(one) = one.filter(|_| reached.insert(place)) {
                next.extend(one.elements());
            }
        }

        let document = Document::open(input).unwrap();
        let mut editor = document.editor();
        let found = structure::repair(&mut editor);
        prop_assert!(found.is_whole);
        prop_assert_eq!(editor.is_dirty(), !found.faults.is_empty());
        let bytes = editor.save(&WriteOptions {
            mode: WriteMode::Incremental,
            ..WriteOptions::default()
        });
        let saved = Document::open(bytes).unwrap();
        prop_assert_eq!(structure::check(&saved).faults, []);
        let tree = saved.structure().unwrap();
        let elements_are = tree.elements().into_iter();
        let mut is: Vec<usize> = elements_are
            .filter_map(|one| usize::try_from(one.reference?.num).ok()?.checked_sub(5))
            .filter(|place| *place <= elements.len())
            .collect();
        is.sort_unstable();
        prop_assert_eq!(is, reached.into_iter().collect::<Vec<_>>());
    }
}
