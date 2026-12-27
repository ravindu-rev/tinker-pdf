//! The canonical fixtures, opened end to end.
//!
//! These four files are mutool-written and honest, so every one of them must
//! open at [`LadderLevel::Trust`] with an empty warning list. A warning here
//! is a regression in this crate, not damage in the file.

mod written_support;

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

use tinker_pdf_cos::{CosDocument, LadderLevel, Name, ObjRef, Object, XrefEntry};

fn fixture(name: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata")
        .join(name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("reading {}: {e}", path.display()))
}

fn open(name: &str) -> CosDocument {
    CosDocument::open(fixture(name)).unwrap_or_else(|e| panic!("opening {name}: {e}"))
}

/// Walks `/Root` → `/Pages` → `/Kids` with a visited set, counting leaves.
///
/// A test predicate, not an API: page-tree semantics belong to phase 04. The
/// visited set is the point — a `/Kids` cycle must terminate the walk, not the
/// process.
fn count_pages(doc: &CosDocument) -> usize {
    let root = doc.resolve_key(doc.trailer(), Name::ROOT);
    let Some(catalog) = root.as_dict() else {
        return 0;
    };
    let pages = doc.resolve_key(catalog, Name::PAGES);
    let mut visited: BTreeSet<ObjRef> = BTreeSet::new();
    let mut leaves = 0usize;
    let mut stack: Vec<Arc<Object>> = vec![pages];
    while let Some(node) = stack.pop() {
        let Some(dict) = node.as_dict() else { continue };
        match dict.get(Name::KIDS) {
            Some(kids) => {
                let kids = doc.resolve(kids);
                let Some(items) = kids.as_array() else {
                    continue;
                };
                for kid in items {
                    if let Some(r) = kid.as_objref() {
                        if !visited.insert(r) {
                            continue;
                        }
                    }
                    stack.push(doc.resolve(kid));
                }
            }
            None => leaves += 1,
        }
    }
    leaves
}

#[test]
fn simple_text_opens_clean_and_resolves_everything() {
    let doc = open("simple-text.pdf");
    assert_eq!(doc.ladder_level(), LadderLevel::Trust);
    assert_eq!(doc.warnings(), Vec::new(), "an honest file must be silent");

    // 13 entries: object 0 free plus objects 1..=12.
    assert_eq!(doc.xref().len(), 13);
    for (num, entry) in doc.xref().iter() {
        let object = doc.get(ObjRef::new(num, 0)).expect("a value");
        match entry {
            XrefEntry::Free { .. } => assert!(object.is_null()),
            _ => assert!(!object.is_null(), "object {num} resolved to null"),
        }
    }
    assert_eq!(doc.warnings(), Vec::new(), "resolving must stay silent");
    assert_eq!(count_pages(&doc), 3);
    assert_eq!(doc.revisions().len(), 1);
    assert_eq!(doc.revisions()[0].byte_range.start, 0);
    assert!(doc.encrypt_params().is_none());
}

#[test]
fn outline_fixture_has_six_pages() {
    let doc = open("outline-3level.pdf");
    assert_eq!(doc.ladder_level(), LadderLevel::Trust);
    assert_eq!(doc.warnings(), Vec::new());
    assert_eq!(count_pages(&doc), 6);
    for (num, _) in doc.xref().iter() {
        let _ = doc.get(ObjRef::new(num, 0)).expect("a value");
    }
    assert_eq!(doc.warnings(), Vec::new());
}

#[test]
fn a_content_stream_decodes_to_text_operators() {
    let doc = open("simple-text.pdf");
    // Object 6 is the first page's content stream.
    let decoded = doc.stream_decoded(ObjRef::new(6, 0)).expect("a stream");
    let text = String::from_utf8_lossy(&decoded);
    assert!(text.contains("BT"), "{text}");
    assert!(text.contains("Tj"), "{text}");
    assert!(text.contains("ET"), "{text}");

    // Nothing was compressed, so all three tiers agree byte for byte.
    let raw = doc.stream_raw(ObjRef::new(6, 0)).expect("a stream");
    let encrypted = doc
        .stream_raw_encrypted(ObjRef::new(6, 0))
        .expect("a stream");
    assert_eq!(raw, decoded);
    assert_eq!(encrypted, &raw[..]);
    assert_eq!(doc.warnings(), Vec::new());
}

#[test]
fn the_forensic_tier_is_the_declared_range() {
    let bytes = fixture("simple-text.pdf");
    let doc = CosDocument::open(bytes.clone()).expect("opens");
    let object = doc.get(ObjRef::new(6, 0)).expect("a value");
    let stream = object.as_stream().expect("a stream");
    let start = stream.data_start as usize;
    let len = stream.len_hint.expect("a direct /Length") as usize;
    // Independently extracted from the buffer, not through the API.
    assert_eq!(
        doc.stream_raw_encrypted(ObjRef::new(6, 0))
            .expect("a stream"),
        &bytes[start..start + len]
    );
}

#[test]
fn a_non_stream_object_reports_it() {
    let doc = open("simple-text.pdf");
    let err = doc
        .stream_decoded(ObjRef::new(1, 0))
        .expect_err("a catalog");
    assert_eq!(err, tinker_pdf_cos::CosError::NotAStream(ObjRef::new(1, 0)));
    // A reference to nothing is null, not a stream, and still not a panic.
    assert!(doc.stream_raw(ObjRef::new(9999, 0)).is_err());
}

#[test]
fn the_encrypted_fixture_reaches_the_crypto_handoff() {
    let doc = open("encrypted-aes256.pdf");
    assert_eq!(doc.ladder_level(), LadderLevel::Trust);

    let params = doc.encrypt_params().expect("an /Encrypt dictionary");
    assert_eq!(params.filter.as_deref(), Some(&b"Standard"[..]));
    assert_eq!(params.v, Some(5));
    assert_eq!(params.r, Some(6));
    assert_eq!(params.length, Some(256));
    assert_eq!(params.p, Some(-4));
    assert!(params.encrypt_metadata);
    assert_eq!(params.stm_f.as_deref(), Some(&b"StdCF"[..]));
    assert_eq!(params.str_f.as_deref(), Some(&b"StdCF"[..]));
    assert_eq!(params.o.as_ref().map(Vec::len), Some(48));
    assert_eq!(params.u.as_ref().map(Vec::len), Some(48));
    assert_eq!(params.oe.as_ref().map(Vec::len), Some(32));
    assert_eq!(params.ue.as_ref().map(Vec::len), Some(32));
    assert_eq!(params.perms.as_ref().map(Vec::len), Some(16));
    assert_eq!(params.id_first.as_ref().map(Vec::len), Some(16));
    // The /Encrypt dictionary is direct here, so there is no object to exempt.
    assert_eq!(params.encrypt_ref, None);

    let filters = &params.crypt_filters;
    assert_eq!(filters.len(), 1);
    assert_eq!(filters[0].name, b"StdCF".to_vec());
    assert_eq!(filters[0].cfm.as_deref(), Some(&b"AESV3"[..]));
    assert_eq!(filters[0].auth_event.as_deref(), Some(&b"DocOpen"[..]));
    assert_eq!(filters[0].length, Some(32));

    // Nobody has opened it, so that its strings are empty and its streams still
    // ciphertext, which is fine: the contract is that nothing panics and every
    // object is reachable.
    for (num, _) in doc.xref().iter() {
        let _ = doc.get(ObjRef::new(num, 0)).expect("a value");
    }
    let info = doc.resolve_key(doc.trailer(), Name::ROOT);
    assert!(info.as_dict().is_some());
    let content = doc.stream_decoded(ObjRef::new(6, 0)).expect("a stream");
    assert_eq!(content.len(), 96);
}

#[test]
fn the_permissions_fixture_opens_too() {
    let doc = open("permissions-noprint.pdf");
    assert_eq!(doc.ladder_level(), LadderLevel::Trust);
    let params = doc.encrypt_params().expect("an /Encrypt dictionary");
    assert_eq!(params.filter.as_deref(), Some(&b"Standard"[..]));
    assert_eq!(params.p, Some(-2056));
}

#[test]
fn every_fixture_opens_without_warnings() {
    for name in [
        "simple-text.pdf",
        "outline-3level.pdf",
        "encrypted-aes256.pdf",
        "permissions-noprint.pdf",
    ] {
        let doc = open(name);
        for (num, _) in doc.xref().iter() {
            let _ = doc.get(ObjRef::new(num, 0)).expect("a value");
        }
        assert_eq!(
            doc.warnings(),
            Vec::new(),
            "{name} produced warnings: {:?}",
            doc.warnings()
        );
        assert_eq!(doc.ladder_level(), LadderLevel::Trust, "{name}");
    }
}

/// `WriteOptions::compress` had no reader at all: the flag existed, was
/// documented, defaulted to false, and nothing anywhere consulted it. Every
/// byte the engine wrote was uncompressed, and object streams — whose whole
/// purpose is to compress many small objects together — made files larger
/// than not using them.
#[test]
fn compression_shrinks_a_written_file_and_it_still_opens() {
    use std::sync::Arc;
    use tinker_pdf_cos::{DocumentBuilder, DocumentEditor, WriteMode, WriteOptions};

    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F0", b"Helvetica");
    for page in 0..12 {
        builder.add_page(400.0, 400.0, |p| {
            // Repetitive content, which is what a real page is.
            for line in 0..30 {
                p.text(
                    b"F0",
                    11.0,
                    20.0,
                    380.0 - f64::from(line) * 12.0,
                    &format!("page {page} line {line}: the quick brown fox"),
                );
            }
        });
    }
    let plain = built(
        "compression shrinks a written file and it still opens",
        builder,
    );

    let doc = Arc::new(CosDocument::open(plain.clone()).expect("it opens"));
    let editor = DocumentEditor::new(doc);
    let packed = held_save(
        "compression shrinks a written file and it still opens",
        &editor,
        &WriteOptions {
            mode: WriteMode::Rewrite,
            compress: true,
            object_streams: true,
            ..WriteOptions::default()
        },
    );

    // Object streams alone make a file *larger* — packing many objects into
    // one container only pays once the container is compressed, which is
    // exactly why the two options belong together.
    assert!(
        packed.len() < plain.len() * 2 / 3,
        "compression saved nothing: {} against {}",
        packed.len(),
        plain.len()
    );

    // And the result is still a document, not merely smaller.
    let reopened = CosDocument::open(packed).expect("the compressed file opens");
    assert_eq!(tinker_pdf_cos::pages::count(&reopened), 12);
    let pages = tinker_pdf_cos::pages::collect(&reopened);
    let content = tinker_pdf_cos::pages::content_bytes(&reopened, &pages[3]);
    assert!(
        String::from_utf8_lossy(&content).contains("page 3 line 0"),
        "and its content survived the round trip"
    );
}

/// A stream that already declares a filter is left alone: its bytes are
/// encoded already, and wrapping them again would need the filter array
/// rewritten and would usually make them bigger. Its data is one run of
/// hexadecimal digits and the one `>` that ends it (7.4.2), long enough
/// that deflating it would shrink it.
#[test]
fn an_already_filtered_stream_is_not_compressed_twice() {
    use std::sync::Arc;
    use tinker_pdf_cos::{DocumentEditor, Name, Object, StreamData, WriteMode, WriteOptions};

    let bytes: &[u8] = b"%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\n\
trailer\n<< /Size 3 /Root 1 0 R >>\n%%EOF\n";
    let doc = Arc::new(CosDocument::open(bytes).expect("it opens"));

    let mut editor = DocumentEditor::new(Arc::clone(&doc));
    let r = editor.allocate();
    let mut dict = tinker_pdf_cos::Dict::new();
    dict.insert(Name::FILTER, Object::Name(editor.intern(b"ASCIIHexDecode")));
    let mut data = b"48656C6C6F".repeat(60);
    data.push(b'>');
    editor.put_stream(r, StreamData { dict, data });

    let saved = held_save(
        "an already filtered stream is not compressed twice",
        &editor,
        &WriteOptions {
            mode: WriteMode::Rewrite,
            compress: true,
            ..WriteOptions::default()
        },
    );

    let text = String::from_utf8_lossy(&saved);
    assert!(
        !text.contains("/FlateDecode"),
        "a filtered stream was wrapped again"
    );
    assert!(text.contains("/ASCIIHexDecode"), "and kept its own filter");
}

/// What `builder` writes, held to the validate-on-save helper as a document
/// this engine wrote from nothing it did not write.
#[track_caller]
fn built(label: &str, builder: tinker_pdf_cos::DocumentBuilder) -> Vec<u8> {
    let bytes = builder.finish();
    written_support::authored(label, &bytes);
    bytes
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
