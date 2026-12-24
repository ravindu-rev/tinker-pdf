//! A damaged document repaired before it is edited, and one refused for what would
//! have to be (`docs/features/editing.md`, *Repaired before it is edited*).

mod written_support;

use std::sync::Arc;

use tinker_pdf::{
    Document, DocumentBuilder, Encryption, LadderLevel, Object, OpenError, OpenOptions,
    RepairError, SliceSource, WarningKind, WriteMode, WriteOptions,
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
