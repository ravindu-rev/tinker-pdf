//! What a rewrite does with object streams (7.5.7), by
//! [`WriteOptions::object_streams`] and [`WriteOptions::keep_object_streams`]: a
//! file has none, or every object that can be in one packed anew, or those that came
//! in a stream in it again.

use std::collections::BTreeMap;
use std::sync::Arc;

use tinker_pdf_cos::write::{Encryption, ObjectSyntax, StreamCoding, StreamData};
use tinker_pdf_cos::{
    BrotliLevel, CosDocument, Dict, DocumentEditor, LadderLevel, ObjRef, Object, Parallelism,
};
use tinker_pdf_cos::{WriteMode, WriteOptions, XrefEntry};

mod packed_support;
use packed_support::{packed, LOOSE, STREAMS};
mod written_support;
use written_support::{authored, rewritten, Handed, Key, Locked};

/// The object streams of a file by their numbers, each with the numbers of its
/// objects in the order it has them.
type Streams = BTreeMap<u32, Vec<u32>>;

/// Those of `doc`, by its cross-reference, which has each object in one place.
fn streams(doc: &CosDocument) -> Streams {
    let mut found: BTreeMap<u32, BTreeMap<u32, u32>> = BTreeMap::new();
    for (num, entry) in doc.xref().iter() {
        if let XrefEntry::InStream { stream_num, idx } = entry {
            let of_it = found.entry(stream_num).or_default();
            assert_eq!(of_it.insert(idx, num), None, "two objects at one place");
        }
    }
    let in_order = |(stream, objects): (u32, BTreeMap<u32, u32>)| {
        assert!(objects.keys().copied().eq(0..objects.len() as u32));
        (stream, objects.into_values().collect())
    };
    found.into_iter().map(in_order).collect()
}

/// Those that the file of [`packed`] was written with, as `change` has them.
fn as_they_came(change: impl Fn(&mut Streams)) -> Streams {
    let numbers = |objects: &[packed_support::Numbered]| objects.iter().map(|one| one.0).collect();
    let streams = STREAMS.iter();
    let mut streams = streams.map(|(num, of)| (*num, numbers(of))).collect();
    change(&mut streams);
    streams
}

/// Every object stream kept.
fn keep() -> WriteOptions {
    WriteOptions {
        keep_object_streams: true,
        ..WriteOptions::default()
    }
}

fn editor(bytes: &[u8]) -> DocumentEditor {
    DocumentEditor::new(Arc::new(
        CosDocument::open(bytes.to_vec()).expect("it opens"),
    ))
}

/// What a save of `editor` by `options` writes of `input`, held as a rewrite of it.
fn save(input: &[u8], editor: &DocumentEditor, options: &WriteOptions) -> (Vec<u8>, CosDocument) {
    let bytes = editor.save(options);
    let output: Handed<'_> = match &options.encryption {
        Some(encryption) => Locked {
            bytes: bytes.clone(),
            key: Key::Password(&encryption.user_password),
        }
        .into(),
        None => bytes.clone().into(),
    };
    (bytes, rewritten("the packed file saved", input, output))
}

/// The streams of the packed file, saved by `options` once `edit` has changed it.
fn after(edit: impl Fn(&mut DocumentEditor), options: &WriteOptions) -> Streams {
    let input = packed();
    let mut editor = editor(&input);
    edit(&mut editor);
    streams(&save(&input, &editor, options).1)
}

fn at(num: u32) -> ObjRef {
    ObjRef::new(num, 0)
}

/// Whether `bytes` have `text` somewhere.
fn has(bytes: &[u8], text: &[u8]) -> bool {
    bytes.windows(text.len()).any(|at| at == text)
}

/// Holds that `doc` says of each object of the packed file what that says, and has its
/// one page.
#[track_caller]
fn says_the_same(doc: &CosDocument) {
    let was = CosDocument::open(packed()).expect("it opens");
    let objects = STREAMS.iter().flat_map(|(_, objects)| *objects);
    for (num, _) in LOOSE.iter().chain(objects) {
        let said = |doc: &CosDocument| {
            let object = doc.get(at(*num)).expect("it is there");
            if object.as_stream().is_some() {
                return doc.stream_decoded(at(*num)).expect("its data");
            }
            let mut out = Vec::new();
            tinker_pdf_cos::write::write_object(&mut out, &object, doc.names_table());
            out
        };
        assert!(said(doc) == said(&was), "object {num}");
    }
    assert_eq!(tinker_pdf_cos::pages::collect(doc).len(), 1);
}

/// **The three policies**: by default a file has no object stream, whatever the one it
/// was made from had; packed anew, every object that is no stream is in one; and kept,
/// each object is in the stream that it came in, at the place it had. Kept and packed,
/// what came in none is in one of its own.
#[test]
fn a_policy_says_where_every_object_goes() {
    let input = packed();
    let editor = editor(&input);
    assert_eq!(streams(editor.document()), as_they_came(|_| {}));
    let save = |options| save(&input, &editor, &options);

    let (bytes, doc) = save(WriteOptions::default());
    says_the_same(&doc);
    assert_eq!(streams(&doc), Streams::new());
    assert!(!has(&bytes, b"/ObjStm") && has(&bytes, b"\ntrailer\n"));

    let generate = WriteOptions {
        object_streams: true,
        ..WriteOptions::default()
    };
    let (_, doc) = save(generate.clone());
    says_the_same(&doc);
    assert_eq!(
        streams(&doc),
        Streams::from([(11, vec![1, 2, 3, 7, 8, 9, 10])])
    );

    let (bytes, doc) = save(keep());
    says_the_same(&doc);
    assert_eq!(streams(&doc), as_they_came(|_| {}));
    assert!(has(&bytes, b"\n5 0 obj\n") && has(&bytes, b"\n6 0 obj\n"));
    assert_eq!(doc.trailer().get_int(tinker_pdf_cos::Name::SIZE), Some(12));

    let (_, doc) = save(WriteOptions {
        keep_object_streams: true,
        ..generate
    });
    says_the_same(&doc);
    let with_the_rest = as_they_came(|streams| {
        streams.insert(11, vec![3, 9]);
    });
    assert_eq!(streams(&doc), with_the_rest);
}

/// **What an edit makes of an object does not move it, and what is left of a stream stays
/// in it**: one that is changed is where it was; one that is new, or lay by itself, lies by
/// itself, or in a stream of its own where the others are packed; a stream that has one
/// object left has that one, and one that has none is not written.
#[test]
fn an_object_that_was_edited_stays_in_its_stream() {
    let change = |editor: &mut DocumentEditor| {
        editor.put(at(8), Object::Dict(Dict::new()));
        editor.put(at(9), Object::Dict(Dict::new()));
        let new = editor.allocate();
        assert_eq!(new.num, 12);
        editor.put(new, Object::Int(12));
    };
    assert_eq!(after(change, &keep()), as_they_came(|_| {}));
    let both = WriteOptions {
        object_streams: true,
        ..keep()
    };
    let packed_too = as_they_came(|streams| {
        streams.insert(13, vec![3, 9, 12]);
    });
    assert_eq!(after(change, &both), packed_too);

    let one_left = as_they_came(|streams| {
        streams.insert(6, vec![10]);
    });
    assert_eq!(after(|editor| editor.delete(at(8)), &keep()), one_left);
    // The page's resources are in it, which the page does without.
    let emptied = |editor: &mut DocumentEditor| {
        editor.delete(at(8));
        editor.delete(at(10));
    };
    let one_stream = as_they_came(|streams| {
        streams.remove(&6);
    });
    assert_eq!(after(emptied, &keep()), one_stream);

    // An object that has become a stream can be in none.
    let coded = |editor: &mut DocumentEditor| {
        let stream = StreamData {
            dict: Dict::new(),
            data: b"no dictionary any more".to_vec(),
        };
        editor.put_stream(at(8), stream);
    };
    assert_eq!(after(coded, &keep()), one_left);
}

/// **Kept streams go with every other option**: sealed, compressed, on threads, compactly
/// spelled, with what nothing reaches left out, and beside the extension of a coding, whose
/// catalog a reader has to find without it.
#[test]
fn kept_streams_go_with_the_other_options() {
    let input = packed();
    let editor = editor(&input);
    let same = as_they_came(|_| {});
    let sealed = Encryption {
        user_password: "open".to_string(),
        owner_password: "owner".to_string(),
        permissions: -1,
        entropy: [9; 48],
    };
    let compressed = WriteOptions {
        compress: true,
        ..keep()
    };
    for (options, expected) in [
        (compressed.clone(), &same),
        (
            WriteOptions {
                syntax: ObjectSyntax::Compact,
                ..compressed.clone()
            },
            &same,
        ),
        (
            WriteOptions {
                syntax: ObjectSyntax::Pretty,
                armour: true,
                ..keep()
            },
            &same,
        ),
        (
            WriteOptions {
                syntax: ObjectSyntax::Line,
                original_numbers: true,
                ..keep()
            },
            &same,
        ),
        (
            WriteOptions {
                garbage_collect: true,
                deduplicate_streams: true,
                ..keep()
            },
            &same,
        ),
        (
            WriteOptions {
                encryption: Some(sealed),
                ..compressed.clone()
            },
            &same,
        ),
        (
            WriteOptions {
                coding: StreamCoding::Brotli(BrotliLevel::Ratio),
                ..compressed.clone()
            },
            &as_they_came(|streams| {
                streams.insert(5, vec![7, 2]);
            }),
        ),
        (
            WriteOptions {
                linearize: true,
                ..keep()
            },
            &Streams::new(),
        ),
    ] {
        let (bytes, doc) = save(&input, &editor, &options);
        if !options.linearize && options.coding == StreamCoding::Flate {
            says_the_same(&doc);
        }
        assert_eq!(streams(&doc), *expected, "{options:?}");
        let on_threads = editor.save(&WriteOptions {
            parallelism: Parallelism::Threads(4),
            ..options.clone()
        });
        assert!(on_threads == bytes);
        // And of what was written, once more.
        if options.encryption.is_none() {
            let again = CosDocument::open(bytes).expect("it opens");
            let again = DocumentEditor::new(Arc::new(again)).save(&keep());
            let again = authored("saved again", again);
            assert_eq!(streams(&again), *expected, "{options:?}, again");
        }
    }
}

/// **A file sealed by its owner keeps its object streams** once it is written in the clear,
/// and sealed again.
#[test]
fn a_sealed_file_keeps_its_object_streams() {
    let input = packed();
    let sealed = |byte| WriteOptions {
        encryption: Some(Encryption {
            user_password: "open".to_string(),
            owner_password: String::new(),
            permissions: -1,
            entropy: [byte; 48],
        }),
        ..keep()
    };
    let (locked, _) = save(&input, &editor(&input), &sealed(9));
    let doc = CosDocument::open(locked).expect("it opens");
    doc.authenticate("open").expect("its password");
    let editor = DocumentEditor::new(Arc::new(doc));
    for options in [keep(), sealed(7)] {
        let (_, doc) = save(&input, &editor, &options);
        says_the_same(&doc);
        assert_eq!(streams(&doc), as_they_came(|_| {}));
    }
}

/// **Where there is nothing to keep, a save writes what it writes without the option**: of a
/// file with no object stream, and of an update, which leaves every object where it is.
#[test]
fn a_save_with_nothing_to_keep_is_the_save_without() {
    let input = packed();
    let loose = editor(&input).save(&WriteOptions::default());
    assert!(editor(&loose).save(&keep()) == editor(&loose).save(&WriteOptions::default()));

    let update = |keep_object_streams| {
        let mut editor = editor(&input);
        editor.put(at(8), Object::Int(8));
        editor.save(&WriteOptions {
            mode: WriteMode::Incremental,
            keep_object_streams,
            ..WriteOptions::default()
        })
    };
    let updated = update(true);
    assert!(updated == update(false) && updated.starts_with(&input));
    let doc = rewritten("an update of the packed file", &input, &updated);
    // Object 8 is after it now, and a rewrite of the two has it where it is.
    let one_left = as_they_came(|streams| {
        streams.insert(6, vec![10]);
    });
    assert_eq!(streams(&doc), one_left);
    let (_, doc) = save(&updated, &editor(&updated), &keep());
    assert_eq!(streams(&doc), one_left);
}

/// **A stream whose number an edit has taken is written under a new one**, and no object
/// has another's number.
#[test]
fn a_stream_whose_number_is_taken_has_another() {
    let taken = |editor: &mut DocumentEditor| editor.put(at(6), Object::Int(6));
    let moved = as_they_came(|streams| {
        let objects = streams.remove(&6).expect("it is there");
        streams.insert(11, objects);
    });
    assert_eq!(after(taken, &keep()), moved);
    let sealed = WriteOptions {
        encryption: Some(Encryption {
            user_password: "open".to_string(),
            owner_password: String::new(),
            permissions: -1,
            entropy: [9; 48],
        }),
        object_streams: true,
        ..keep()
    };
    // The first new stream, the /Encrypt dictionary, and the next one.
    let moved = as_they_came(|streams| {
        let objects = streams.remove(&6).expect("it is there");
        streams.extend([(11, objects), (13, vec![3, 6, 9])]);
    });
    assert_eq!(after(taken, &sealed), moved);
}

/// **A damaged file whose objects the repair scanner found again keeps its streams**: they
/// are where it found them.
#[test]
fn a_repaired_file_keeps_its_object_streams() {
    let mut input = packed();
    let end = input.len() - b"NN\n%%EOF\n".len();
    input[end..].copy_from_slice(b"99\n%%EOF\n");
    let editor = editor(&input);
    assert_eq!(editor.document().ladder_level(), LadderLevel::Rescan);
    let (_, doc) = save(&input, &editor, &keep());
    says_the_same(&doc);
    assert_eq!(streams(&doc), as_they_came(|_| {}));
}
