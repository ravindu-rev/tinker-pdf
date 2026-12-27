//! Encrypt-on-save (phase 09).
//!
//! `WriteOptions::encryption` existed, was documented, and had no reader at
//! all: setting it produced a plaintext file with no error and no warning. A
//! caller who asked for encryption got a document that looked encrypted in
//! their code and was not on disk, which is the worst possible way for a
//! security option to fail.
//!
//! The test that matters is the round trip: write it encrypted, read it back
//! with this engine's own handler, and check both that the password is
//! required and that the content survives it.

mod written_support;

use std::sync::Arc;

use tinker_pdf_cos::write::write_object;
use tinker_pdf_cos::{
    limits, pages, AuthLevel, CosDocument, DefectKind, Dict, DocumentBuilder, DocumentEditor,
    Encryption, LadderLevel, Name, ObjRef, Object, Parallelism, PdfString, StreamData, WarningKind,
    Work, WriteMode, WriteOptions,
};

/// Forty-eight deterministic bytes. Real callers pass real randomness; a test
/// wants the same document every run, and the key derivation cannot tell.
fn entropy() -> [u8; 48] {
    let mut bytes = [0u8; 48];
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte = (index as u8).wrapping_mul(7).wrapping_add(11);
    }
    bytes
}

fn source() -> Arc<CosDocument> {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F0", b"Helvetica");
    builder.set_info(b"Title", "a secret title");
    builder.add_page(200.0, 100.0, |page| {
        page.text(b"F0", 12.0, 10.0, 50.0, "CONFIDENTIAL CONTENT");
    });
    Arc::new(CosDocument::open(built("source", builder)).expect("it opens"))
}

fn encrypted(user: &str, owner: &str, permissions: i32) -> Vec<u8> {
    let editor = DocumentEditor::new(source());
    held_save(
        "encrypted",
        &editor,
        &WriteOptions {
            mode: WriteMode::Rewrite,
            encryption: Some(Encryption {
                user_password: user.to_string(),
                owner_password: owner.to_string(),
                permissions,
                entropy: entropy(),
            }),
            ..WriteOptions::default()
        },
    )
}

/// The headline: the option now does something, and what it does is reversible
/// by this engine's own reader.
#[test]
fn a_written_document_encrypts_and_decrypts() {
    let bytes = encrypted("open-me", "owner-me", -1);
    let doc = CosDocument::open(bytes).expect("it opens");

    assert!(doc.is_encrypted(), "the file declares encryption");
    assert_eq!(doc.auth_level(), AuthLevel::None, "and wants a password");

    assert_eq!(doc.authenticate("open-me"), Ok(AuthLevel::User));

    let collected = pages::collect(&doc);
    assert_eq!(collected.len(), 1);
    let content = pages::content_bytes(&doc, &collected[0]);
    assert!(
        String::from_utf8_lossy(&content).contains("CONFIDENTIAL CONTENT"),
        "and the content decrypts back to itself"
    );
}

/// The content must not be readable without the password. This is the
/// assertion that would have failed before: the bytes were simply plaintext.
#[test]
fn the_content_is_not_in_the_file_in_the_clear() {
    let bytes = encrypted("open-me", "owner-me", -1);
    let text = String::from_utf8_lossy(&bytes);
    assert!(
        !text.contains("CONFIDENTIAL CONTENT"),
        "the page content is ciphertext in the file"
    );
}

/// 7.6.2 encrypts strings as well as streams. Leaving them clear puts titles,
/// form values and annotation contents in plain sight inside a file that
/// claims to be encrypted.
#[test]
fn strings_are_encrypted_too() {
    let bytes = encrypted("open-me", "owner-me", -1);
    assert!(
        !String::from_utf8_lossy(&bytes).contains("a secret title"),
        "the /Info title is ciphertext"
    );

    let doc = CosDocument::open(bytes).expect("it opens");
    assert_eq!(doc.authenticate("open-me"), Ok(AuthLevel::User));
    let metadata = tinker_pdf_cos::metadata(&doc);
    assert_eq!(
        metadata.title.as_deref(),
        Some("a secret title"),
        "and decrypts back"
    );
}

#[test]
fn a_wrong_password_is_refused() {
    let bytes = encrypted("open-me", "owner-me", -1);
    let doc = CosDocument::open(bytes).expect("it opens");
    assert!(doc.authenticate("not-it").is_err());
    assert_eq!(doc.auth_level(), AuthLevel::None);
}

/// The two passwords are distinguishable, which is the whole reason the owner
/// one exists — and the defect that motivated this engine was an API that
/// could not tell them apart.
#[test]
fn the_owner_password_authenticates_as_the_owner() {
    let bytes = encrypted("open-me", "owner-me", -1);
    let doc = CosDocument::open(bytes).expect("it opens");
    assert_eq!(doc.authenticate("owner-me"), Ok(AuthLevel::Owner));
}

/// `/P` survives the round trip, so a document written to forbid printing
/// still forbids it when read back.
#[test]
fn permissions_survive_the_round_trip() {
    // Every bit set except bit 3 (printing), which is 1-based in the spec.
    let no_printing = !0b100i32;
    let bytes = encrypted("open-me", "owner-me", no_printing);

    let doc = CosDocument::open(bytes).expect("it opens");
    assert_eq!(doc.authenticate("open-me"), Ok(AuthLevel::User));
    assert!(!doc.permissions().print(), "printing is denied");
    assert!(doc.permissions().copy(), "and copying is not");
}

/// An empty user password is how a document restricts permissions without
/// asking anyone for anything, and it must still open.
#[test]
fn an_empty_user_password_opens_with_one() {
    let bytes = encrypted("", "owner-me", -1);
    let doc = CosDocument::open(bytes).expect("it opens");
    assert_eq!(doc.authenticate(""), Ok(AuthLevel::User));

    let collected = pages::collect(&doc);
    let content = pages::content_bytes(&doc, &collected[0]);
    assert!(String::from_utf8_lossy(&content).contains("CONFIDENTIAL"));
}

/// **An empty owner password is not a lock every reader opens.**
///
/// Algorithm 2.A tries the owner password first, and every reader tries the
/// empty password first. So a `/O` derived from the empty string handed the
/// owner's authority — and with it the file key — to anybody, whatever the
/// user password was: `user "open-me", owner ""` was a file anyone opened
/// with every permission, and the user password protected nothing. The C
/// ABI documents an empty owner password as "none" and the Python binding
/// defaults to one, so the plainest call made the weakest file. Algorithm 3
/// step (a) answers this for R2 to R4 — "if there is no owner password, use
/// the user password instead" — and the writer now takes that answer for R6:
/// the user password opens the file, with the owner's authority since the two
/// are one, and nothing else does.
#[test]
fn an_empty_owner_password_is_the_user_password() {
    let no_printing = !0b100i32;
    let bytes = encrypted("open-me", "", no_printing);
    let doc = CosDocument::open(bytes.clone()).expect("it opens");
    assert!(
        doc.authenticate("").is_err(),
        "the empty password opens nothing"
    );
    assert_eq!(doc.auth_level(), AuthLevel::None);

    let doc = CosDocument::open(bytes).expect("it opens");
    assert_eq!(
        doc.authenticate("open-me"),
        Ok(AuthLevel::Owner),
        "the user password is the owner's too"
    );
    let collected = pages::collect(&doc);
    let content = pages::content_bytes(&doc, &collected[0]);
    assert!(String::from_utf8_lossy(&content).contains("CONFIDENTIAL"));

    // With neither password there is nothing to substitute: the empty
    // password is both, as it always was, and the restrictions bind nobody.
    let doc = CosDocument::open(encrypted("", "", no_printing)).expect("it opens");
    assert_eq!(doc.authenticate(""), Ok(AuthLevel::Owner));
}

/// Two streams with identical plaintext must not encrypt identically, or the
/// fact that they match leaks without the key.
#[test]
fn identical_content_encrypts_differently() {
    let mut builder = DocumentBuilder::new();
    for _ in 0..2 {
        builder.add_page(100.0, 100.0, |page| {
            page.fill_rect(0.0, 0.0, 50.0, 50.0, 0.0);
        });
    }
    let doc = Arc::new(
        CosDocument::open(built("identical content encrypts differently", builder))
            .expect("it opens"),
    );

    let editor = DocumentEditor::new(doc);
    let bytes = held_save(
        "identical content encrypts differently",
        &editor,
        &WriteOptions {
            mode: WriteMode::Rewrite,
            encryption: Some(Encryption {
                user_password: "x".to_string(),
                owner_password: "y".to_string(),
                permissions: -1,
                entropy: entropy(),
            }),
            ..WriteOptions::default()
        },
    );

    let doc = CosDocument::open(bytes).expect("it opens");
    let first = doc
        .stream_raw(tinker_pdf_cos::ObjRef::new(4, 0))
        .unwrap_or_default();
    let second = doc
        .stream_raw(tinker_pdf_cos::ObjRef::new(6, 0))
        .unwrap_or_default();

    if !first.is_empty() && !second.is_empty() {
        assert_ne!(
            first, second,
            "a per-object initialisation vector keeps identical plaintext apart"
        );
    }
}

/// Encryption together with object streams.
///
/// These two options were tested separately and never together, and together
/// they produced a permanently unreadable file: `/Encrypt` was numbered above
/// the object-stream container, the cross-reference stream was sized from the
/// container alone, and so the one object a reader needs before it can decrypt
/// anything had no entry. The file reopened as *unencrypted with zero pages*
/// while its content was genuinely ciphertext.
#[test]
fn encryption_survives_object_streams() {
    let editor = DocumentEditor::new(source());
    let bytes = held_save(
        "encryption survives object streams",
        &editor,
        &WriteOptions {
            mode: WriteMode::Rewrite,
            object_streams: true,
            compress: true,
            encryption: Some(Encryption {
                user_password: "open-me".to_string(),
                owner_password: "owner-me".to_string(),
                permissions: -1,
                entropy: entropy(),
            }),
            ..WriteOptions::default()
        },
    );

    let doc = CosDocument::open(bytes).expect("it opens");
    assert!(doc.is_encrypted(), "the /Encrypt dictionary is reachable");
    assert_eq!(doc.authenticate("open-me"), Ok(AuthLevel::User));

    let collected = pages::collect(&doc);
    assert_eq!(collected.len(), 1, "and the pages are there");
    let content = pages::content_bytes(&doc, &collected[0]);
    assert!(String::from_utf8_lossy(&content).contains("CONFIDENTIAL"));
}

/// 7.5.5 Table 15: `/Size` is one more than the highest object number in the
/// file. Taking it from the object set alone left every encrypted file
/// understating it, because `/Encrypt` is written above that set.
#[test]
fn the_trailer_size_counts_the_encryption_dictionary() {
    let bytes = encrypted("open-me", "owner-me", -1);
    let text = String::from_utf8_lossy(&bytes).into_owned();

    let at = text.rfind("/Encrypt ").expect("an /Encrypt reference");
    let number: u32 = text[at + 9..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect::<String>()
        .parse()
        .expect("an object number");

    let at = text.rfind("/Size ").expect("a /Size");
    let size: u32 = text[at + 6..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect::<String>()
        .parse()
        .expect("a number");

    assert!(
        size > number,
        "/Size {size} must exceed the /Encrypt object number {number}"
    );
}

/// **No object number is written twice.**
///
/// 7.3.10 makes an object number the identity of an object, so a file with two
/// `N 0 obj` headers for one `N` has no defined meaning: which one a reader
/// gets depends on which cross-reference entry survived, and the two here were
/// the `/Encrypt` dictionary and the cross-reference stream itself. Both were
/// numbered `max + 2` on an encrypted rewrite that packed objects.
///
/// Nothing caught it because neither object is ever reached *by number* — a
/// reader finds the stream through `startxref` and `/Encrypt` through the
/// trailer — so every existing assertion about this file passed. It surfaced
/// when the cross-reference stream stopped being written densely and the two
/// rows had to share one slot in a map.
#[test]
fn no_object_number_is_written_twice() {
    let editor = DocumentEditor::new(source());
    let bytes = held_save(
        "no object number is written twice",
        &editor,
        &WriteOptions {
            mode: WriteMode::Rewrite,
            object_streams: true,
            compress: true,
            encryption: Some(Encryption {
                user_password: "open-me".to_string(),
                owner_password: "owner-me".to_string(),
                permissions: -1,
                entropy: entropy(),
            }),
            ..WriteOptions::default()
        },
    );

    // Header scan rather than a parse: the point is what is *in the file*, and
    // asking this repository's reader would ask the half that already agrees.
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let mut seen: Vec<u32> = Vec::new();
    for (index, _) in text.match_indices(" 0 obj") {
        let before = &text[..index];
        let digits: String = before
            .chars()
            .rev()
            .take_while(char::is_ascii_digit)
            .collect::<Vec<char>>()
            .into_iter()
            .rev()
            .collect();
        if let Ok(number) = digits.parse::<u32>() {
            seen.push(number);
        }
    }
    assert!(seen.len() > 2, "a rewrite writes objects: {seen:?}");

    let mut sorted = seen.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(
        sorted.len(),
        seen.len(),
        "an object number is written twice: {seen:?}"
    );
}

const STREAM_SECRET: &[u8] = b"A STREAM DICTIONARY SECRET";
const NESTED_SECRET: &[u8] = b"A NESTED CHECKSUM SECRET";

/// Whether `bytes` holds `plaintext` as written in the clear: as a literal
/// string, or as the hex string the writer writes a hex-form one as.
fn in_the_clear(bytes: &[u8], plaintext: &[u8]) -> bool {
    let upper: String = plaintext.iter().map(|b| format!("{b:02X}")).collect();
    let lower = upper.to_ascii_lowercase();
    [plaintext, upper.as_bytes(), lower.as_bytes()]
        .iter()
        .any(|probe| bytes.windows(probe.len()).any(|window| window == *probe))
}

/// `editor`'s first page with its first content stream replaced by `content`
/// under a dictionary carrying two strings: `/Secret` at the top, and
/// `/CheckSum` inside a `/Params` dictionary, where an embedded file stream
/// carries one (7.11.4 Table 45).
fn with_strings_in_a_stream_dictionary(editor: &mut DocumentEditor, content: &[u8]) {
    let doc = editor.shared_document();
    let page = pages::collect(&doc).into_iter().next().expect("a page");
    let target = pages::contents(&doc, &page)
        .into_iter()
        .next()
        .expect("a content stream");
    let mut params = Dict::new();
    params.insert(
        editor.intern(b"CheckSum"),
        Object::String(PdfString::hex(NESTED_SECRET.to_vec())),
    );
    let mut dict = Dict::new();
    dict.insert(
        editor.intern(b"Secret"),
        Object::String(PdfString::literal(STREAM_SECRET.to_vec())),
    );
    dict.insert(editor.intern(b"Params"), Object::Dict(params));
    editor.put_stream(
        target,
        StreamData {
            dict,
            data: content.to_vec(),
        },
    );
}

/// The two strings [`with_strings_in_a_stream_dictionary`] put on the first
/// page's first content stream, as `doc` reads them.
fn stream_dictionary_strings(doc: &CosDocument) -> (Option<Vec<u8>>, Option<Vec<u8>>) {
    let page = pages::collect(doc).into_iter().next().expect("a page");
    let target = pages::contents(doc, &page)
        .into_iter()
        .next()
        .expect("a content stream");
    let object = doc.get(target).expect("the content stream");
    let Object::Stream(stream) = object.as_ref() else {
        panic!("a stream: {object:?}");
    };
    let secret = stream
        .dict
        .get_string(doc.intern(b"Secret"))
        .map(|s| s.bytes.clone());
    let nested = stream
        .dict
        .get_dict(doc.intern(b"Params"))
        .and_then(|params| params.get_string(doc.intern(b"CheckSum")))
        .map(|s| s.bytes.clone());
    (secret, nested)
}

/// 7.6.2: every string is encrypted, and a stream's own dictionary is where
/// an embedded file's `/Params` `/CheckSum` and `/ModDate`, or a form's
/// `/PieceInfo`, sit — and the reader decrypts strings there as it does
/// anywhere. The writer sealed a stream's bytes and wrote its dictionary as
/// given, so every encrypting save put those strings in the clear, and on
/// reopening decrypted the clear bytes as if they were ciphertext. Each path
/// that seals is held to it: a rewrite, one that packs objects, a linearized
/// one, and an incremental update under the key the document was opened with.
#[test]
fn strings_in_a_stream_dictionary_are_encrypted_too() {
    let content = b"BT /F0 12 Tf 10 50 Td (CONFIDENTIAL CONTENT) Tj ET";
    let sealed = |object_streams: bool, linearize: bool| -> Vec<u8> {
        let mut editor = DocumentEditor::new(source());
        with_strings_in_a_stream_dictionary(&mut editor, content);
        held_save(
            "strings in a stream dictionary are encrypted too",
            &editor,
            &WriteOptions {
                mode: WriteMode::Rewrite,
                object_streams,
                linearize,
                compress: object_streams,
                encryption: Some(Encryption {
                    user_password: "open-me".to_string(),
                    owner_password: "owner-me".to_string(),
                    permissions: -1,
                    entropy: entropy(),
                }),
                ..WriteOptions::default()
            },
        )
    };
    let mut saves = vec![
        ("a rewrite", sealed(false, false), "open-me"),
        ("a rewrite packing objects", sealed(true, false), "open-me"),
        ("a linearized rewrite", sealed(false, true), "open-me"),
    ];

    let fixture = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/encrypted-aes256.pdf");
    let original = std::fs::read(&fixture).expect("the fixture");
    let doc = CosDocument::open(original.clone()).expect("it opens");
    doc.authenticate("open-sesame")
        .expect("the password opens it");
    let mut editor = DocumentEditor::new(Arc::new(doc));
    with_strings_in_a_stream_dictionary(&mut editor, content);
    let updated = held_save_opened(
        "strings in a stream dictionary are encrypted too",
        &editor,
        &WriteOptions {
            mode: WriteMode::Incremental,
            ..WriteOptions::default()
        },
        "open-sesame",
    );
    assert!(updated.starts_with(&original), "an update appends");
    saves.push((
        "an incremental update under the inherited key",
        updated,
        "open-sesame",
    ));

    for (how, bytes, password) in saves {
        for secret in [STREAM_SECRET, NESTED_SECRET, &b"CONFIDENTIAL CONTENT"[..]] {
            assert!(
                !in_the_clear(&bytes, secret),
                "{how}: {:?} is in the file in the clear",
                String::from_utf8_lossy(secret)
            );
        }
        let doc = CosDocument::open(bytes).expect("it opens");
        assert_eq!(doc.authenticate(password), Ok(AuthLevel::User), "{how}");
        assert_eq!(
            stream_dictionary_strings(&doc),
            (Some(STREAM_SECRET.to_vec()), Some(NESTED_SECRET.to_vec())),
            "{how}: the strings decrypt back to themselves"
        );
        let page = pages::collect(&doc).into_iter().next().expect("a page");
        assert!(
            String::from_utf8_lossy(&pages::content_bytes(&doc, &page))
                .contains("CONFIDENTIAL CONTENT"),
            "{how}: and so does the stream"
        );
    }
}

/// A stream of [`with_streams_that_say_how_they_are_sealed`].
struct Said {
    /// What it holds.
    data: &'static [u8],
    /// A string of its dictionary.
    note: &'static [u8],
    /// Whether a file that seals its streams has the first in the clear, and
    /// the second.
    is_clear: (bool, bool),
    /// Whether it still has its `/Crypt` filter once written.
    keeps_crypt: bool,
}

const SAID: [Said; 5] = [
    Said {
        data: b"IN THE CLEAR UNDER A FILTER THAT NAMES NOTHING",
        note: b"A NOTE ON THE FIRST",
        is_clear: (true, false),
        keeps_crypt: true,
    },
    Said {
        data: b"IN THE CLEAR UNDER /IDENTITY",
        note: b"A NOTE ON THE SECOND",
        is_clear: (true, false),
        keeps_crypt: true,
    },
    Said {
        data: b"IN THE CLEAR AS CROSS-REFERENCES",
        note: b"A NOTE ON THE THIRD",
        is_clear: (true, true),
        keeps_crypt: false,
    },
    Said {
        data: b"SEALED UNDER A FILTER OF ANOTHER FILE",
        note: b"A NOTE ON THE FOURTH",
        is_clear: (false, false),
        keeps_crypt: false,
    },
    Said {
        data: b"SEALED UNDER A FILTER THE ONE DICTIONARY NAMES",
        note: b"A NOTE ON THE FIFTH",
        is_clear: (false, false),
        keeps_crypt: false,
    },
];

/// `editor` with a stream for each of [`SAID`], which its catalog names: one
/// whose `/Crypt` filter has no parameters; one of a chain whose filters, and
/// whose `/Crypt`'s `/Identity`, are objects of their own; a cross-reference
/// stream, as a file that had one leaves it; one whose `/Crypt` names a crypt
/// filter this file's `/CF` has none of; and one that names it in the only
/// dictionary there is for its two filters.
fn with_streams_that_say_how_they_are_sealed(editor: &mut DocumentEditor) {
    let hex = |data: &[u8]| -> Vec<u8> {
        let digits: String = data.iter().map(|byte| format!("{byte:02x}")).collect();
        format!("{digits}>").into_bytes()
    };
    let name = |editor: &DocumentEditor, bytes: &[u8]| Object::Name(editor.intern(bytes));
    let crypt = name(editor, b"Crypt");
    let ascii = name(editor, b"ASCIIHexDecode");
    let parms = |editor: &mut DocumentEditor, named: &[u8]| {
        let mut parms = Dict::new();
        parms.insert(editor.intern(b"Name"), name(editor, named));
        let r = editor.allocate();
        editor.put(r, Object::Dict(parms));
        Object::Array(vec![Object::Ref(r), Object::Null])
    };
    let chain = editor.allocate();
    editor.put(chain, Object::Array(vec![crypt.clone(), ascii.clone()]));
    let identity = parms(editor, b"Identity");
    let another = parms(editor, b"TheirCryptFilter");
    let mut only = Dict::new();
    let theirs = name(editor, b"TheirCryptFilter");
    only.insert(editor.intern(b"Name"), theirs);

    let mut dicts = vec![Dict::new(); SAID.len()];
    dicts[0].insert(Name::FILTER, crypt.clone());
    dicts[1].insert(Name::FILTER, Object::Ref(chain));
    dicts[1].insert(Name::DECODE_PARMS, identity);
    dicts[2].insert(Name::TYPE, name(editor, b"XRef"));
    dicts[2].insert(Name::FILTER, ascii.clone());
    let both = |first: &Object, last: &Object| Object::Array(vec![first.clone(), last.clone()]);
    dicts[3].insert(Name::FILTER, both(&crypt, &ascii));
    dicts[3].insert(Name::DECODE_PARMS, another);
    dicts[4].insert(Name::FILTER, both(&ascii, &crypt));
    dicts[4].insert(Name::DECODE_PARMS, Object::Dict(only));

    let mut listed = Vec::new();
    for (at, (mut dict, said)) in dicts.into_iter().zip(SAID).enumerate() {
        let r = editor.allocate();
        let data = match at {
            0 => said.data.to_vec(),
            _ => hex(said.data),
        };
        let note = Object::String(PdfString::literal(said.note.to_vec()));
        dict.insert(editor.intern(b"Note"), note);
        editor.put_stream(r, StreamData { dict, data });
        listed.push(Object::Ref(r));
    }
    let root = editor
        .document()
        .trailer()
        .get_ref(Name::ROOT)
        .expect("a catalog");
    let mut catalog = editor
        .get(root)
        .and_then(|object| object.as_dict().cloned())
        .expect("a catalog");
    catalog.insert(editor.intern(b"Said"), Object::Array(listed));
    editor.put(root, Object::Dict(catalog));
}

/// **A stream a reader takes as it stands is written as it stands** (7.6.2).
///
/// A cross-reference stream is never encrypted, nor are the strings of its
/// dictionary (7.5.8.2), nor is a stream whose `/Crypt` filter is `/Identity`
/// (7.4.10), and a reader decrypts none of it: sealed all the same, the bytes
/// are noise to it. A `/Crypt` that names any other
/// filter means one of its own file's `/CF`, which a rewrite does not have and
/// an update does not seal with, so the stream is sealed as every other is and
/// says nothing of it. Every layout a rewrite has, an update under the key the
/// document was opened with, and a rewrite that seals nothing.
#[test]
fn a_stream_a_reader_takes_as_it_stands_is_written_so() {
    let hold = |how: &str, bytes: Vec<u8>, password: Option<&str>| {
        let doc = CosDocument::open(bytes.clone()).expect("it opens");
        if let Some(password) = password {
            assert_eq!(doc.authenticate(password), Ok(AuthLevel::User), "{how}");
        }
        let catalog = doc.catalog().expect("a catalog");
        let said: Vec<ObjRef> = catalog
            .get_array(doc.intern(b"Said"))
            .expect("the streams it names")
            .iter()
            .filter_map(Object::as_objref)
            .collect();
        assert_eq!(said.len(), SAID.len(), "{how}");
        for (r, said) in said.into_iter().zip(SAID) {
            let what = format!("{how}: {}", String::from_utf8_lossy(said.data));
            let read = doc.stream_decoded(r).expect("it decodes");
            assert!(read == said.data, "{what}: read as it was");
            let stated = doc.stream_raw_encrypted(r).expect("a stream").to_vec();
            let is_plain = |sealed_clear: bool| sealed_clear || password.is_none();
            let is_clear = (
                in_the_clear(&stated, said.data),
                in_the_clear(&bytes, said.note),
            );
            let wanted = (is_plain(said.is_clear.0), is_plain(said.is_clear.1));
            assert_eq!(is_clear, wanted, "{what}");
            let stream = doc.get(r).expect("the stream");
            let dict = stream.as_dict().expect("its dictionary");
            let note = dict.get_string(doc.intern(b"Note")).map(|s| &s.bytes[..]);
            assert_eq!(note, Some(said.note), "{what}");
            let filters = match doc.resolve_key(dict, Name::FILTER).as_ref() {
                Object::Array(all) => all.clone(),
                one => vec![one.clone()],
            };
            let crypt = Object::Name(doc.intern(b"Crypt"));
            assert_eq!(filters.contains(&crypt), said.keeps_crypt, "{what}");
        }
    };

    for (how, options) in sealed_rewrites() {
        let mut editor = DocumentEditor::new(source());
        with_streams_that_say_how_they_are_sealed(&mut editor);
        hold(how, held_save(how, &editor, &options), Some("open-me"));
    }

    let mut editor = DocumentEditor::new(source());
    with_streams_that_say_how_they_are_sealed(&mut editor);
    let how = "a rewrite in the clear";
    hold(how, held_save(how, &editor, &WriteOptions::default()), None);

    let (_, mut editor, _) = aes256_fixture_with_streams(1, |_| "0 0 1 1 re f".to_string());
    with_streams_that_say_how_they_are_sealed(&mut editor);
    let how = "an update under the inherited key";
    let update = WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    };
    let saved = held_save_opened(how, &editor, &update, "open-sesame");
    hold(how, saved, Some("open-sesame"));
}

/// **A stream of more filters than are read is sealed as any other**, though every one
/// of them is a `/Crypt` that names nothing: neither the writer nor a reader takes it
/// for a stream in the clear, and both have its bytes as they stand.
#[test]
fn a_stream_of_more_filters_than_are_read_is_sealed() {
    let data = b"SEALED UNDER MORE FILTERS THAN ARE READ";
    let mut editor = DocumentEditor::new(source());
    let crypt = Object::Name(editor.intern(b"Crypt"));
    let mut dict = Dict::new();
    let filters = vec![crypt; limits::MAX_FILTERS + 1];
    dict.insert(Name::FILTER, Object::Array(filters.clone()));
    let at = editor.allocate();
    editor.put_stream(
        at,
        StreamData {
            dict,
            data: data.to_vec(),
        },
    );
    let said = editor.intern(b"Said");
    assert!(editor.update_catalog(|catalog| {
        catalog.insert(said, Object::Ref(at));
    }));
    let input = editor.save(&WriteOptions::default());
    written_support::expecting(
        "its input",
        input.clone(),
        &[written_support::Expected::Defect(
            DefectKind::RepairedWhileReading(WarningKind::FilterUnknown),
        )],
    );
    let input = Arc::new(CosDocument::open(input).expect("it opens"));

    for (how, options) in sealed_rewrites() {
        let editor = DocumentEditor::new(Arc::clone(&input));
        let bytes = held_save(how, &editor, &options);
        assert!(!in_the_clear(&bytes, data), "{how}: it is sealed");
        let doc = CosDocument::open(bytes).expect("it opens");
        assert_eq!(doc.authenticate("open-me"), Ok(AuthLevel::User), "{how}");
        let catalog = doc.catalog().expect("a catalog");
        let at = catalog.get_ref(doc.intern(b"Said")).expect("the stream");
        let read = doc.stream_decoded(at).expect("it is read");
        assert!(read == data, "{how}: read as it stands");
        let stream = doc.get(at).expect("the stream");
        let stated = stream
            .as_dict()
            .and_then(|dict| dict.get_array(Name::FILTER));
        assert_eq!(stated.map(<[Object]>::len), Some(filters.len()), "{how}");
    }
}

/// **An update leaves metadata in the clear where its file does** (7.6.4,
/// `/EncryptMetadata false`), so that a tool that reads no PDF finds the
/// packet and a reader, which does not decrypt it, reads what was written. A
/// rewrite makes an `/Encrypt` of its own, which has metadata sealed.
#[test]
fn an_update_leaves_metadata_in_the_clear_where_its_file_does() {
    let mut bytes = encrypted("open-me", "owner-me", -1);
    let (sealed, clear) = (
        b"/EncryptMetadata true/CF <<",
        b"/EncryptMetadata false/CF<<",
    );
    let at = bytes
        .windows(sealed.len())
        .position(|window| window == sealed)
        .expect("the entry the writer states");
    bytes[at..at + sealed.len()].copy_from_slice(clear);
    let opened = |bytes: Vec<u8>| {
        let doc = CosDocument::open(bytes).expect("it opens");
        assert_eq!(doc.authenticate("open-me"), Ok(AuthLevel::User));
        Arc::new(doc)
    };

    let packet = b"<?xpacket begin=''?><x:xmpmeta xmlns:x='adobe:ns:meta/'/><?xpacket end='w'?>";
    let mut editor = DocumentEditor::new(opened(bytes));
    let mut dict = Dict::new();
    dict.insert(Name::TYPE, Object::Name(editor.intern(b"Metadata")));
    dict.insert(Name::SUBTYPE, Object::Name(editor.intern(b"XML")));
    let r = editor.allocate();
    let data = packet.to_vec();
    editor.put_stream(r, StreamData { dict, data });
    let root = editor.document().trailer().get_ref(Name::ROOT);
    let root = root.expect("a catalog");
    let mut catalog = editor
        .get(root)
        .and_then(|object| object.as_dict().cloned())
        .expect("a catalog");
    catalog.insert(editor.intern(b"Metadata"), Object::Ref(r));
    editor.put(root, Object::Dict(catalog));

    let update = WriteOptions {
        mode: WriteMode::Incremental,
        compress: true,
        ..WriteOptions::default()
    };
    let updated = held_save_opened("metadata in an update", &editor, &update, "open-me");
    assert!(in_the_clear(&updated, packet), "a scanner finds the packet");
    let doc = opened(updated);
    assert_eq!(
        tinker_pdf_cos::xmp_metadata(&doc).as_deref(),
        Some(&packet[..])
    );
    let page = pages::collect(&doc).swap_remove(0);
    let content = pages::content_bytes(&doc, &page);
    assert!(String::from_utf8_lossy(&content).contains("CONFIDENTIAL CONTENT"));

    // One that came with a filter has it still, and is in the clear, where the
    // save is to leave metadata as it is.
    let coded = tinker_pdf_filters::zlib_compress(&packet.repeat(3));
    let mut dict = editor.get(r).and_then(|object| object.as_dict().cloned());
    let dict = dict.as_mut().expect("its dictionary");
    dict.insert(Name::FILTER, Object::Name(editor.intern(b"FlateDecode")));
    let (dict, data) = (dict.clone(), coded.clone());
    let given = StreamData {
        dict: dict.clone(),
        data,
    };
    editor.put_stream(r, given);
    for verbatim_metadata in [false, true] {
        let update = WriteOptions {
            undo_filters: true,
            compress: false,
            verbatim_metadata,
            ..update.clone()
        };
        let updated = held_save_opened("metadata left", &editor, &update, "open-me");
        assert_eq!(in_the_clear(&updated, &coded), verbatim_metadata);
        assert_eq!(in_the_clear(&updated, packet), !verbatim_metadata);
        let xmp = tinker_pdf_cos::xmp_metadata(&opened(updated));
        assert_eq!(xmp, Some(packet.repeat(3)));
    }
    // One that would not decode, its checksum another's, keeps its filter, and is in
    // the clear as well.
    let mut mistold = coded;
    *mistold.last_mut().expect("its checksum") ^= 1;
    let data = mistold.clone();
    editor.put_stream(r, StreamData { dict, data });
    let undone = WriteOptions {
        undo_filters: true,
        compress: false,
        ..update
    };
    let mut editor = DocumentEditor::new(opened(editor.save(&undone)));
    let dict = editor.get(r).and_then(|object| object.as_dict().cloned());
    let mut dict = dict.expect("its dictionary");
    dict.insert(editor.intern(b"Touched"), Object::Bool(true));
    assert!(editor.put_dict_stated(r, dict));
    let updated = held_save_opened("mistold metadata", &editor, &undone, "open-me");
    assert!(in_the_clear(&updated, &mistold));
    let xmp = tinker_pdf_cos::xmp_metadata(&opened(updated));
    assert_eq!(xmp, Some(packet.repeat(3)), "a reader makes do with it");

    for (how, options) in sealed_rewrites() {
        let editor = DocumentEditor::new(Arc::clone(&doc));
        let rewritten = held_save_opened(how, &editor, &options, "open-me");
        assert!(!in_the_clear(&rewritten, packet), "{how}: it is sealed");
        let xmp = tinker_pdf_cos::xmp_metadata(&opened(rewritten));
        assert_eq!(xmp.as_deref(), Some(&packet[..]), "{how}");
    }
}

/// The page index a count builds is dropped when a password arrives. The tree
/// sits in an encrypted object stream, so the count before the password finds
/// no page and indexes none; the count after it walks again and finds the page
/// rather than reading the empty index back.
#[test]
fn the_page_index_is_dropped_when_a_password_arrives() {
    let editor = DocumentEditor::new(source());
    let bytes = held_save(
        "the page index is dropped when a password arrives",
        &editor,
        &WriteOptions {
            mode: WriteMode::Rewrite,
            object_streams: true,
            encryption: Some(Encryption {
                user_password: "open-me".to_string(),
                owner_password: "owner-me".to_string(),
                permissions: -1,
                entropy: entropy(),
            }),
            ..WriteOptions::default()
        },
    );
    let doc = CosDocument::open(bytes).expect("it opens");

    assert_eq!(
        pages::count(&doc),
        0,
        "the tree is ciphertext before the password"
    );
    let again = Work::new();
    assert_eq!(pages::count_counted(&doc, Some(&again)), 0);
    assert_eq!(
        again.stats().page_walks,
        0,
        "the second count reads the index"
    );

    assert_eq!(doc.authenticate("open-me"), Ok(AuthLevel::User));
    let after = Work::new();
    assert_eq!(
        pages::count_counted(&doc, Some(&after)),
        1,
        "the password's count finds the page"
    );
    assert_eq!(after.stats().page_walks, 1, "by walking the tree again");
    let page = pages::at(&doc, 0).expect("the page is in the new index");
    assert!(
        String::from_utf8_lossy(&pages::content_bytes(&doc, &page))
            .contains("CONFIDENTIAL CONTENT"),
        "and reads decrypted"
    );
}

/// A document of `count` pages, page `at` filling `rects(at)` rectangles, so
/// that its content stream's length goes with the count. Its only streams
/// are its pages' contents, as `identical_content_encrypts_differently`'s
/// pages' are.
fn pages_of_rectangles(
    label: &str,
    count: usize,
    rects: impl Fn(usize) -> usize,
) -> Arc<CosDocument> {
    let mut builder = DocumentBuilder::new();
    for at in 0..count {
        let n = rects(at);
        builder.add_page(100.0, 100.0, |page| {
            for k in 0..n {
                page.fill_rect(k as f64, 0.0, 50.0, 50.0, 0.0);
            }
        });
    }
    Arc::new(CosDocument::open(built(label, builder)).expect("it opens"))
}

/// The rewrites a save seals its streams through: serially, compressed on
/// four threads, and linearized both ways, each to the user password
/// `open-me`.
fn sealed_rewrites() -> Vec<(&'static str, WriteOptions)> {
    let sealing = |compress: bool, parallelism: Parallelism, linearize: bool| WriteOptions {
        mode: WriteMode::Rewrite,
        compress,
        parallelism,
        linearize,
        encryption: Some(Encryption {
            user_password: "open-me".to_string(),
            owner_password: "owner-me".to_string(),
            permissions: -1,
            entropy: entropy(),
        }),
        ..WriteOptions::default()
    };
    vec![
        ("a rewrite", sealing(false, Parallelism::Serial, false)),
        (
            "a rewrite compressed on four threads",
            sealing(true, Parallelism::Threads(4), false),
        ),
        (
            "a linearized rewrite",
            sealing(false, Parallelism::Serial, true),
        ),
        (
            "a linearized rewrite compressed on four threads",
            sealing(true, Parallelism::Threads(4), true),
        ),
    ]
}

/// The fixture sealed under `/AESV3`, opened with its password, with
/// `count` streams added to its first page's contents, stream `at` holding
/// `content(at)`; and the added streams' object numbers.
fn aes256_fixture_with_streams(
    count: usize,
    content: impl Fn(usize) -> String,
) -> (Vec<u8>, DocumentEditor, Vec<u32>) {
    let fixture = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/encrypted-aes256.pdf");
    let original = std::fs::read(&fixture).expect("the fixture");
    let doc = CosDocument::open(original.clone()).expect("it opens");
    doc.authenticate("open-sesame")
        .expect("the password opens it");
    let doc = Arc::new(doc);
    let page = pages::collect(&doc).into_iter().next().expect("a page");
    let mut contents: Vec<Object> = pages::contents(&doc, &page)
        .into_iter()
        .map(Object::Ref)
        .collect();
    let mut editor = DocumentEditor::new(Arc::clone(&doc));
    let mut added = Vec::with_capacity(count);
    for at in 0..count {
        let r = editor.allocate();
        editor.put_stream(
            r,
            StreamData {
                dict: Dict::new(),
                data: content(at).into_bytes(),
            },
        );
        contents.push(Object::Ref(r));
        added.push(r.num);
    }
    let mut dict = editor
        .get(page.reference)
        .and_then(|object| object.as_dict().cloned())
        .expect("the page's dictionary");
    dict.insert(tinker_pdf_cos::Name::CONTENTS, Object::Array(contents));
    editor.put(page.reference, Object::Dict(dict));
    (original, editor, added)
}

/// Holds each stream of `bytes` — the objects `written` numbers, which must
/// all be streams, or every stream in the file where it is `None` — to
/// sealing alone: its bytes as the file holds them are what AES-256-CBC
/// writes for its plaintext under the file key with the IV it carries.
/// Returns how many streams it held.
#[track_caller]
fn each_stream_is_its_plaintext_sealed_alone(
    label: &str,
    bytes: Vec<u8>,
    password: &str,
    written: Option<&[u32]>,
) -> usize {
    let doc = CosDocument::open(bytes).expect("it opens");
    assert!(doc.authenticate(password).is_ok(), "{label}: it opens");
    let file_key = doc.file_key().expect("a file key");
    let numbers: Vec<u32> = match written {
        Some(numbers) => numbers.to_vec(),
        None => (1..=doc.max_object_number()).collect(),
    };
    let mut held = 0;
    for num in numbers {
        let r = tinker_pdf_cos::ObjRef::new(num, 0);
        let Ok(sealed) = doc.stream_raw_encrypted(r) else {
            assert!(written.is_none(), "{label}: object {num} is a stream");
            continue;
        };
        let sealed = sealed.to_vec();
        let plain = doc.stream_raw(r).expect("the stream decrypts");
        let iv: [u8; 16] = sealed
            .get(..16)
            .and_then(|iv| iv.try_into().ok())
            .expect("an IV");
        let alone = tinker_pdf_crypto::aes::cbc_encrypt_with_iv_prefix(file_key.key(), &iv, &plain)
            .expect("the file key seals");
        assert_eq!(
            alone, sealed,
            "{label}: object {num} is its plaintext sealed alone"
        );
        held += 1;
    }
    held
}

/// **Streams sealed together are the bytes each seals alone** (P-13.7).
///
/// A document of twenty pages whose content streams run from one rectangle
/// to twenty, so that their lengths cross block edges, saved encrypted as a
/// rewrite, compressed on four threads, and linearized both ways — the
/// writer sealing its streams a window at a time, side by side through the
/// AES core — and an update of the AES-256 fixture that adds twenty streams
/// of as many lengths, sealed side by side under the file's own `/AESV3`
/// key. Every stream of each rewrite, and every stream the update added, is
/// its plaintext sealed alone under the file key with the IV it carries, and
/// every page of the rewrites reads back its own rectangles.
#[test]
fn streams_sealed_together_are_the_bytes_each_seals_alone() {
    let label = "streams sealed together are the bytes each seals alone";
    let source = pages_of_rectangles(label, 20, |at| at + 1);
    let expected: Vec<Vec<u8>> = pages::collect(&source)
        .iter()
        .map(|page| pages::content_bytes(&source, page))
        .collect();
    let editor = DocumentEditor::new(Arc::clone(&source));
    for (how, options) in sealed_rewrites() {
        let bytes = held_save(label, &editor, &options);
        let held = each_stream_is_its_plaintext_sealed_alone(how, bytes.clone(), "open-me", None);
        assert!(
            held >= 20,
            "{how}: {held} streams, the twenty pages' among them"
        );
        let doc = CosDocument::open(bytes).expect("it opens");
        assert_eq!(doc.authenticate("open-me"), Ok(AuthLevel::User), "{how}");
        let read: Vec<Vec<u8>> = pages::collect(&doc)
            .iter()
            .map(|page| pages::content_bytes(&doc, page))
            .collect();
        assert_eq!(read, expected, "{how}: every page reads its own content");
    }

    let (original, editor, added) =
        aes256_fixture_with_streams(20, |at| format!("q Q % {}\n", "y".repeat(7 * at)));
    let updated = held_save_opened(
        label,
        &editor,
        &WriteOptions {
            mode: WriteMode::Incremental,
            ..WriteOptions::default()
        },
        "open-sesame",
    );
    assert!(updated.starts_with(&original), "an update appends");
    assert_eq!(
        each_stream_is_its_plaintext_sealed_alone(
            "an update under the inherited AESV3 key",
            updated,
            "open-sesame",
            Some(&added),
        ),
        20
    );
}

/// **A save seals its streams a lane each** (P-13.7).
///
/// Passes of the AES core are counted on the save's tally
/// (`Stats::stream_seal_passes`). A document whose only streams are twenty
/// equal pages' contents, saved encrypted each way `sealed_rewrites` names,
/// and the AES-256 fixture with twenty equal streams added and saved as an
/// update under its own key, seal their twenty streams in no more passes than
/// one stream's blocks times the twenty over the core's lanes, rounded up —
/// where sealing each alone takes twenty times one stream's blocks — and in
/// some. A counted save writes the bytes an uncounted one does, and a save
/// that does not encrypt counts no pass.
#[test]
fn a_save_seals_its_streams_a_lane_each() {
    let label = "a save seals its streams a lane each";
    let source = pages_of_rectangles(label, 20, |_| 3);
    let streams: Vec<Vec<u8>> = (1..=source.max_object_number())
        .filter_map(|num| source.stream_raw(tinker_pdf_cos::ObjRef::new(num, 0)).ok())
        .collect();
    assert_eq!(
        streams.len(),
        20,
        "the document's only streams are its pages' contents"
    );
    assert!(
        streams.windows(2).all(|pair| pair[0] == pair[1]),
        "and they are equal"
    );
    let lanes = tinker_pdf_crypto::aes::SIDE_BY_SIDE;

    // The passes of a counted save, held to the bound for twenty equal
    // streams, `sealed` the bytes one of them seals to.
    let hold = |how: &str, passes: u64, sealed: usize| {
        let blocks = (sealed - 16) / 16;
        let bound = blocks * 20usize.div_ceil(lanes);
        assert!(
            passes > 0 && passes as usize <= bound,
            "{how}: {passes} passes, where one stream's {blocks} blocks times twenty over {lanes} lanes is {bound}"
        );
        assert!(
            (passes as usize) < 20 * blocks,
            "{how}: {passes} passes, fewer than sealing each alone"
        );
    };

    let editor = DocumentEditor::new(Arc::clone(&source));
    for (how, options) in sealed_rewrites() {
        let work = Work::new();
        let counted = editor.save_counted(&options, Some(&work));
        let bytes = held_save(label, &editor, &options);
        assert_eq!(counted, bytes, "{how}: counting moves no byte");
        let doc = CosDocument::open(bytes).expect("it opens");
        assert_eq!(doc.authenticate("open-me"), Ok(AuthLevel::User), "{how}");
        let lengths: std::collections::BTreeSet<usize> = pages::collect(&doc)
            .iter()
            .flat_map(|page| pages::contents(&doc, page))
            .map(|r| doc.stream_raw_encrypted(r).expect("a content stream").len())
            .collect();
        assert_eq!(
            lengths.len(),
            1,
            "{how}: equal streams seal to one length, {lengths:?}"
        );
        let sealed = lengths.first().copied().unwrap_or(0);
        hold(how, work.stats().stream_seal_passes, sealed);
    }

    let (_, editor, added) = aes256_fixture_with_streams(20, |_| "q Q % equal\n".repeat(9));
    let options = WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    };
    let work = Work::new();
    let counted = editor.save_counted(&options, Some(&work));
    let bytes = held_save_opened(label, &editor, &options, "open-sesame");
    assert_eq!(counted, bytes, "the update: counting moves no byte");
    let doc = CosDocument::open(bytes).expect("it opens");
    assert!(doc.authenticate("open-sesame").is_ok());
    let lengths: std::collections::BTreeSet<usize> = added
        .iter()
        .map(|num| {
            doc.stream_raw_encrypted(tinker_pdf_cos::ObjRef::new(*num, 0))
                .expect("an added stream")
                .len()
        })
        .collect();
    assert_eq!(
        lengths.len(),
        1,
        "the update: equal streams seal to one length, {lengths:?}"
    );
    hold(
        "an update under the inherited AESV3 key",
        work.stats().stream_seal_passes,
        lengths.first().copied().unwrap_or(0),
    );

    let work = Work::new();
    let _ = DocumentEditor::new(source).save_counted(
        &WriteOptions {
            mode: WriteMode::Rewrite,
            ..WriteOptions::default()
        },
        Some(&work),
    );
    assert_eq!(
        work.stats().stream_seal_passes,
        0,
        "a save that does not encrypt seals nothing"
    );
}

/// What `builder` writes, held to the validate-on-save helper as a document
/// this engine wrote from nothing it did not write.
#[track_caller]
fn built(label: &str, builder: tinker_pdf_cos::DocumentBuilder) -> Vec<u8> {
    let bytes = builder.finish();
    written_support::authored(label, &bytes);
    bytes
}

/// What the object streams of an encrypted document hold is found once a password reads
/// them, where the document has lost its tables too, and it is one to edit then: nothing
/// that is added to it has the number of something it holds.
#[test]
fn a_password_finds_what_is_in_the_object_streams_of_a_damaged_document() {
    let bytes = held_save(
        "sealed object streams",
        &DocumentEditor::new(source()),
        &WriteOptions {
            object_streams: true,
            encryption: Some(Encryption {
                user_password: "open-me".to_string(),
                owner_password: "owner-me".to_string(),
                permissions: -1,
                entropy: entropy(),
            }),
            ..WriteOptions::default()
        },
    );
    let table = bytes.windows(9).rposition(|at| at == b"startxref");
    let cut = &bytes[..table.expect("it says where its table is")];
    let whole = CosDocument::open(bytes.clone()).expect("it opens");
    let damaged = CosDocument::open(cut).expect("it opens");
    assert_eq!(damaged.ladder_level(), LadderLevel::Rescan);
    let told: Vec<WarningKind> = damaged.warnings().iter().map(|one| one.kind).collect();
    assert_eq!(
        told,
        [
            WarningKind::StartxrefMissing,
            WarningKind::DocumentRescanned,
            WarningKind::TrailerSynthesized,
        ],
        "a stream that is not to be read yet is not said to be broken"
    );
    assert!(
        pages::collect(&damaged).is_empty(),
        "what it holds is not known yet"
    );

    let said = |doc: &CosDocument, num: u32| {
        let mut bytes = Vec::new();
        if let Ok(object) = doc.get(ObjRef::new(num, 0)) {
            write_object(&mut bytes, &object, doc.names_table());
        }
        String::from_utf8_lossy(&bytes).into_owned()
    };
    for password in ["open-me", "owner-me"] {
        let level = whole.authenticate(password);
        assert_eq!(damaged.authenticate(password), level, "{password}");
        assert_eq!(pages::collect(&damaged).len(), 1, "{password}");
        assert_eq!(damaged.max_object_number(), whole.max_object_number());
        for num in 1..=whole.max_object_number() {
            assert_eq!(said(&damaged, num), said(&whole, num), "{num}, {password}");
        }
    }

    let mut editor = DocumentEditor::new(Arc::new(damaged));
    let added = editor.allocate();
    assert_eq!(added.num, whole.max_object_number() + 1);
    editor.put(added, Object::Int(7));
    let update = WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    };
    let saved = held_save_opened("an update of it", &editor, &update, "open-me");
    let saved = CosDocument::open(saved).expect("it opens");
    assert_eq!(saved.ladder_level(), LadderLevel::Trust);
    assert_eq!(saved.authenticate("open-me"), Ok(AuthLevel::User));
    let page = pages::collect(&saved).swap_remove(0);
    let content = pages::content_bytes(&saved, &page);
    assert!(String::from_utf8_lossy(&content).contains("CONFIDENTIAL CONTENT"));
    assert_eq!(saved.get(added).ok().as_deref(), Some(&Object::Int(7)));
}

/// **An edit of a document that nobody has opened keeps the texts that it writes again**
/// (7.6.2). A reader is told nothing by them, and an editor has them as they stand, so that
/// whoever opens the document later reads what they said. And every editor of a document has
/// the same one to edit, whether it was made before somebody opened that or after.
#[test]
fn an_edit_of_a_locked_document_keeps_its_texts() {
    let title = |doc: &CosDocument| tinker_pdf_cos::metadata(doc).title.expect("it has one");
    let file = encrypted("open-me", "owner-me", -1);
    let doc = Arc::new(CosDocument::open(file.clone()).expect("it opens"));
    assert_eq!(title(&doc), "");

    let mut editor = DocumentEditor::new(Arc::clone(&doc));
    let info = doc.trailer().get_ref(Name::INFO).expect("it has one");
    let mut said = editor
        .get(info)
        .expect("the information")
        .as_dict()
        .cloned();
    let said = said.as_mut().expect("a dictionary");
    let [trapped, no] = [&b"Trapped"[..], b"False"].map(|name| editor.intern(name));
    said.insert(trapped, Object::Name(no));
    editor.put(info, Object::Dict(said.clone()));
    let update = WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    };
    assert_eq!(editor.check_save(&update), Ok(()));
    let label = "an edit of a locked document keeps its texts";
    let saved = held_save_opened(label, &editor, &update, "open-me");
    assert!(saved.starts_with(&file) && saved.len() > file.len());
    let saved = CosDocument::open(saved).expect("it opens");
    assert_eq!(title(&saved), "");
    assert_eq!(saved.authenticate("open-me"), Ok(AuthLevel::User));
    assert_eq!(title(&saved), "a secret title");

    assert_eq!(doc.authenticate("open-me"), Ok(AuthLevel::User));
    let later = DocumentEditor::new(Arc::clone(&doc));
    assert!(std::ptr::eq(editor.document(), later.document()));
    assert!(doc.is_edited_as(later.document()));
    assert_eq!(
        [title(&doc), title(later.document())],
        ["a secret title"; 2]
    );
}

/// `editor` saved with `options`, held to the validate-on-save helper as a
/// rewrite of the bytes it was opened over: an encrypted save with the user
/// password it was sealed with.
#[track_caller]
fn held_save(
    label: &str,
    editor: &tinker_pdf_cos::DocumentEditor,
    options: &tinker_pdf_cos::WriteOptions,
) -> Vec<u8> {
    let bytes = editor.save(options);
    let input = editor.document().bytes();
    match &options.encryption {
        Some(encryption) => written_support::rewritten(
            label,
            input,
            written_support::Locked {
                bytes: bytes.clone(),
                key: written_support::Key::Password(&encryption.user_password),
            },
        ),
        None => written_support::rewritten(label, input, &bytes),
    };
    bytes
}

/// [`held_save`] for an editor over a document opened with `password`: the
/// input is read with it, and so is an incremental update, which keeps the
/// input's encryption.
#[track_caller]
fn held_save_opened(
    label: &str,
    editor: &tinker_pdf_cos::DocumentEditor,
    options: &tinker_pdf_cos::WriteOptions,
    password: &str,
) -> Vec<u8> {
    let bytes = editor.save(options);
    let input = written_support::Locked {
        bytes: editor.document().bytes().to_vec(),
        key: written_support::Key::Password(password),
    };
    let sealed = match &options.encryption {
        Some(encryption) => Some(encryption.user_password.as_str()),
        None if matches!(options.mode, tinker_pdf_cos::WriteMode::Incremental) => Some(password),
        None => None,
    };
    match sealed {
        Some(key) => written_support::rewritten(
            label,
            input,
            written_support::Locked {
                bytes: bytes.clone(),
                key: written_support::Key::Password(key),
            },
        ),
        None => written_support::rewritten(label, input, &bytes),
    };
    bytes
}
