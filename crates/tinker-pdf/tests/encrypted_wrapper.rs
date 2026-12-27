//! Unencrypted wrappers (SE-05.1, ISO 32000-2 7.6.7): a cover document that
//! carries an encrypted one, made here and read back, and read from files laid
//! out by hand.

mod legacy_support;
mod written_support;

use std::sync::Arc;

use legacy_support::{Legacy, PAGE};
use tinker_pdf::portfolio::PortfolioView;
use tinker_pdf::wrapper::{self, NewEncryptedPayload, WrapError};
use tinker_pdf::{
    AttachError, AuthLevel, Document, DocumentBuilder, EmbeddedFile, EncryptedPayload, Encryption,
    EncryptionCipher, EncryptionDictionary, FileRelationship, HostKey, NewAssociatedFile,
    OpenOptions, PayloadEncryption, SecurityHandler, Unlocked, WriteOptions,
};

fn cover() -> Document {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    builder.add_page(300.0, 200.0, |page| {
        let line = "Open the attached file with Vendor Reader.";
        page.text(b"F1", 12.0, 20.0, 100.0, line);
    });
    Document::open(builder.finish()).expect("opens")
}

/// The encrypted documents a wrapper is for: one of a handler few readers have,
/// and one of the standard's.
fn payloads() -> [(&'static str, Vec<u8>); 2] {
    let vendors = Legacy::all(b"open", b"own")[3].document_of("Vendor.Secure");
    let source = Document::open(Legacy::all(b"", b"")[0].document()).expect("opens");
    source.authenticate("").expect("the empty password");
    let standard = source.editor().save(&WriteOptions {
        encryption: Some(Encryption {
            user_password: "open".into(),
            owner_password: "own".into(),
            permissions: -1,
            entropy: [3; 48],
        }),
        ..WriteOptions::default()
    });
    [("Vendor.Secure", vendors), ("Standard", standard)]
}

fn carried(document: &Document, payload: &EncryptedPayload) -> Vec<u8> {
    let stream = payload.stream.expect("in the file");
    document.embedded_file_data(stream).expect("readable").data
}

/// SE-05.1: a wrapper built and reopened yields its payload byte for byte, in
/// every layout a save has, and says what was said of it; what the reader shows
/// is the cover.
#[test]
fn a_wrapper_yields_its_payload_byte_for_byte() {
    for (subtype, data) in payloads() {
        let mut editor = cover().editor();
        let payload =
            NewEncryptedPayload::new(data.clone(), PayloadEncryption::new(subtype).version("3.1"))
                .description("The report itself");
        let stream = wrapper::wrap(&mut editor, &payload).expect("wrapped");
        assert_eq!(
            tinker_pdf_cos::embedded::encrypted_payload(&editor).and_then(|found| found.stream),
            Some(stream),
            "the editor sees it as well"
        );
        let two = WriteOptions {
            version: (2, 0),
            ..WriteOptions::default()
        };
        for options in [
            two.clone(),
            WriteOptions {
                compress: true,
                object_streams: true,
                ..two.clone()
            },
            WriteOptions {
                linearize: true,
                ..two
            },
        ] {
            let bytes = editor.save(&options);
            let wrapped = written_support::authored(&format!("a wrapper of {subtype}"), bytes);
            assert!(!wrapped.is_encrypted(), "anybody opens the cover");
            assert_eq!(wrapped.page_count(), 1);
            let shown = wrapped.page(0).expect("the cover").text().plain_text();
            assert!(shown.contains("Vendor Reader"), "{shown}");

            let found = wrapped.encrypted_payload().expect("it carries one");
            assert_eq!(found.name, "payload.pdf");
            assert_eq!(found.filename, "payload.pdf");
            assert_eq!(found.description.as_deref(), Some("The report itself"));
            assert_eq!(found.subtype.as_deref(), Some(subtype));
            assert_eq!(found.version.as_deref(), Some("3.1"));
            assert!(found.is_initial);
            assert!(carried(&wrapped, &found) == data, "{subtype}");

            let portfolio = wrapped.portfolio().expect("a collection");
            assert_eq!(portfolio.view, PortfolioView::Hidden);
            assert_eq!(portfolio.initial.as_deref(), Some("payload.pdf"));

            // 7.6.7: and it is an entry of the catalog's `/AF`.
            let [associated] = &wrapped.associated_files()[..] else {
                panic!("one file");
            };
            assert_eq!(associated.stream, found.stream);
            assert_eq!(
                associated.relationship,
                Some(FileRelationship::EncryptedPayload)
            );
            assert_eq!(associated.mime_type.as_deref(), Some("application/pdf"));
        }
    }
}

/// Issue 529 of the errata strikes the rule that a payload be the only embedded
/// file: what the cover has attached and associated stays beside it, and the
/// payload is under the name its caller gave it.
#[test]
fn what_the_cover_has_stays_beside_the_payload() {
    let [(vendor, sealed), _] = payloads();
    let mut builder = DocumentBuilder::with_version(2, 0);
    builder.add_page(300.0, 200.0, |_| {});
    let data = NewAssociatedFile::new(
        "data.csv",
        "text/csv",
        FileRelationship::Data,
        b"1,2".to_vec(),
    );
    assert!(builder.associate_file(data));
    let cover = Document::open(builder.finish()).expect("opens");
    let mut editor = cover.editor();
    let notes = EmbeddedFile {
        name: "notes.txt".into(),
        filename: "notes.txt".into(),
        data: b"How to open it.".to_vec(),
        ..EmbeddedFile::default()
    };
    editor.attach_file(&notes).expect("attached");
    let payload = NewEncryptedPayload::new(sealed.clone(), PayloadEncryption::new(vendor))
        .named("part-1.pdf");
    wrapper::wrap(&mut editor, &payload).expect("wrapped");
    let bytes = editor.save(&WriteOptions {
        version: (2, 0),
        ..WriteOptions::default()
    });
    let wrapped = written_support::authored("a wrapper with files", bytes);
    let names: Vec<String> = wrapped
        .attachments()
        .into_iter()
        .map(|file| file.name)
        .collect();
    assert_eq!(names, ["notes.txt", "part-1.pdf"]);
    let associated: Vec<_> = wrapped
        .associated_files()
        .into_iter()
        .map(|file| (file.filename, file.relationship))
        .collect();
    assert_eq!(
        associated,
        [
            (Some("data.csv".into()), Some(FileRelationship::Data)),
            (
                Some("part-1.pdf".into()),
                Some(FileRelationship::EncryptedPayload)
            ),
        ]
    );
    let found = wrapped.encrypted_payload().expect("it carries one");
    assert_eq!(found.name, "part-1.pdf");
    assert!(carried(&wrapped, &found) == sealed);
}

/// What a wrapper is for: the payload is found, and opened by whoever can.
#[test]
fn a_payload_opens_for_whoever_can_open_it() {
    let [(vendor, vendors), (standard, standards)] = payloads();
    let wrapped = |subtype: &str, data: Vec<u8>| {
        let mut editor = cover().editor();
        let payload = NewEncryptedPayload::new(data, PayloadEncryption::new(subtype));
        wrapper::wrap(&mut editor, &payload).expect("wrapped");
        let wrapped = Document::open(editor.save(&WriteOptions::default())).expect("opens");
        let found = wrapped.encrypted_payload().expect("it carries one");
        assert_eq!(found.version, None);
        carried(&wrapped, &found)
    };
    let text = |document: &Document| {
        let text = document.page(0).expect("a page").text().plain_text();
        text.trim().to_owned()
    };

    let document = Document::open(wrapped(standard, standards)).expect("opens");
    assert_eq!(document.authenticate("open"), Ok(AuthLevel::User));
    assert_eq!(text(&document), PAGE);

    struct Vendor(Vec<u8>);
    impl SecurityHandler for Vendor {
        fn unlock(&self, dictionary: &EncryptionDictionary) -> Unlocked {
            assert_eq!(dictionary.handler(), b"Vendor.Secure");
            Unlocked::Key(HostKey::new(self.0.clone(), EncryptionCipher::Aes128))
        }
    }
    let key = Legacy::all(b"open", b"own")[3].file_key();
    let options = OpenOptions::default().with_security_handler(Arc::new(Vendor(key)));
    let document = Document::open_with(wrapped(vendor, vendors), &options).expect("opens");
    assert_eq!(text(&document), PAGE);
}

/// What cannot be one is refused by name, and nothing is written.
#[test]
fn what_cannot_be_wrapped_is_refused() {
    let [(vendor, sealed), _] = payloads();
    let refused = |editor: &mut tinker_pdf::DocumentEditor, payload: NewEncryptedPayload| {
        let before = editor.save(&WriteOptions::default());
        let error = wrapper::wrap(editor, &payload).expect_err("refused");
        let after = editor.save(&WriteOptions::default());
        assert!(after == before, "nothing was written");
        error
    };
    let good = || NewEncryptedPayload::new(sealed.clone(), PayloadEncryption::new(vendor));

    let plain = include_bytes!("../../../testdata/simple-text.pdf").to_vec();
    for data in [plain, b"no document at all".to_vec(), Vec::new()] {
        let payload = NewEncryptedPayload::new(data, PayloadEncryption::new(vendor));
        let error = refused(&mut cover().editor(), payload);
        assert_eq!(error, WrapError::NotEncrypted);
    }
    for payload in [
        NewEncryptedPayload::new(sealed.clone(), PayloadEncryption::new("")),
        NewEncryptedPayload::new(sealed.clone(), PayloadEncryption::new(vendor).version("")),
        NewEncryptedPayload::new(sealed.clone(), PayloadEncryption::new("a\0b")),
    ] {
        assert_eq!(refused(&mut cover().editor(), payload), WrapError::Name);
    }

    let locked = Document::open(Legacy::all(b"", b"own")[2].document()).expect("opens");
    locked.authenticate("").expect("the empty password");
    assert_eq!(
        refused(&mut locked.editor(), good()),
        WrapError::CoverEncrypted
    );

    let mut editor = cover().editor();
    wrapper::wrap(&mut editor, &good()).expect("wrapped");
    assert_eq!(
        refused(&mut editor, good()),
        WrapError::File(AttachError::NameTaken("payload.pdf".into()))
    );
}

/// A document with files laid out by hand: the names tree's entries, the file
/// specifications as objects from 10 on, and the catalog's further entries.
fn laid_out(names: &str, specs: &[&str], catalog: &str) -> Document {
    let mut pdf = format!(
        "%PDF-2.0\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R \
         /Names << /EmbeddedFiles << /Names [{names}] >> >> {catalog} >>\nendobj\n\
         2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n\
         3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 10 10] >>\nendobj\n\
         4 0 obj\n<< /Type /EmbeddedFile /Length 5 >>\nstream\nfirst\nendstream\nendobj\n\
         5 0 obj\n<< /Type /EmbeddedFile /Length 6 >>\nstream\nsecond\nendstream\nendobj\n"
    );
    for (at, spec) in specs.iter().enumerate() {
        pdf.push_str(&format!("{} 0 obj\n<< {spec} >>\nendobj\n", 10 + at));
    }
    pdf.push_str("trailer\n<< /Root 1 0 R /Size 20 >>\n%%EOF\n");
    Document::open(pdf.into_bytes()).expect("opens")
}

/// The one a collection opens first is the payload where several files say they
/// are one; a file that does not say it is none, whatever the collection opens;
/// and what is not said reads as nothing said.
#[test]
fn a_payload_is_found_by_what_its_file_says() {
    let first = "/Type /Filespec /F (a.pdf) /EF << /F 4 0 R >> \
                 /AFRelationship /EncryptedPayload /EP << /Type /EncryptedPayload /Subtype /A >>";
    let second = "/Type /Filespec /F (b.pdf) /EF << /F 5 0 R >> \
                  /AFRelationship /EncryptedPayload /EP << /Subtype /B /Version /2 >>";
    let data = "/Type /Filespec /F (c.csv) /EF << /F 5 0 R >> /AFRelationship /Data";
    let bare = "/Type /Filespec /F (d.pdf) /AFRelationship /EncryptedPayload";
    let both = "(one) 10 0 R (two) 11 0 R";

    let document = laid_out(
        both,
        &[first, second],
        "/Collection << /View /H /D (two) >>",
    );
    let found = document.encrypted_payload().expect("two of them");
    assert_eq!((&found.name[..], &found.filename[..]), ("two", "b.pdf"));
    assert_eq!(found.subtype.as_deref(), Some("B"));
    assert_eq!(found.version.as_deref(), Some("2"));
    assert!(found.is_initial);
    assert_eq!(carried(&document, &found), b"second");

    // No collection, or one that opens something else: the first there is.
    for catalog in ["", "/Collection << /View /H /D (three) >>"] {
        let document = laid_out(both, &[first, second], catalog);
        let found = document.encrypted_payload().expect("two of them");
        assert_eq!((&found.name[..], found.is_initial), ("one", false));
    }
    let names = "(one) 10 0 R (two) 11 0 R";
    let document = laid_out(names, &[data, second], "/Collection << /D (one) >>");
    let found = document.encrypted_payload().expect("the second");
    assert_eq!((&found.name[..], found.is_initial), ("two", false));

    // A payload that is not in the file, and says nothing of itself.
    let document = laid_out("(one) 10 0 R", &[bare], "");
    let found = document.encrypted_payload().expect("it says it is one");
    assert_eq!(
        (found.stream, found.subtype, found.version),
        (None, None, None)
    );

    // A portfolio of ordinary files is no wrapper, and neither is a document
    // without files.
    let document = laid_out(
        "(one) 10 0 R",
        &[data],
        "/Collection << /View /H /D (one) >>",
    );
    assert_eq!(document.encrypted_payload(), None);
    assert_eq!(cover().encrypted_payload(), None);
}

/// A builder's associated file may be an encrypted payload too, where it says
/// by what it is encrypted, and is refused as before where it does not.
#[test]
fn an_associated_file_may_be_an_encrypted_payload() {
    let [(vendor, sealed), _] = payloads();
    let file = |relationship| {
        NewAssociatedFile::new(
            "report.pdf",
            "application/pdf",
            relationship,
            sealed.clone(),
        )
    };
    assert!(!file(FileRelationship::EncryptedPayload).is_writable());
    let mut contradicting =
        file(FileRelationship::EncryptedPayload).encrypted_by(PayloadEncryption::new(vendor));
    assert!(contradicting.is_writable());
    contradicting.relationship = FileRelationship::Data;
    assert!(!contradicting.is_writable(), "/EP is of a payload alone");
    let nameless = file(FileRelationship::Data).encrypted_by(PayloadEncryption::new(""));
    assert!(!nameless.is_writable());

    let mut builder = DocumentBuilder::with_version(2, 0);
    builder.add_page(300.0, 200.0, |_| {});
    let payload = file(FileRelationship::Unspecified).encrypted_by(PayloadEncryption::new(vendor));
    assert!(builder.associate_file(payload));
    let document = written_support::authored("a payload associated", builder.finish());
    let [associated] = &document.associated_files()[..] else {
        panic!("one file");
    };
    assert_eq!(
        associated.relationship,
        Some(FileRelationship::EncryptedPayload)
    );
    let spec = document
        .cos()
        .get(associated.specification.expect("an object"));
    let spec = spec.expect("it is there");
    let cos = document.cos();
    let ep = cos.resolve_key(spec.as_dict().expect("a dictionary"), cos.intern(b"EP"));
    let ep = ep.as_dict().expect("an /EP");
    let said = |key: &[u8]| {
        let name = ep.get_name(cos.intern(key))?;
        cos.name_bytes(name).map(|bytes| bytes.to_vec())
    };
    assert_eq!(said(b"Type").as_deref(), Some(&b"EncryptedPayload"[..]));
    assert_eq!(said(b"Subtype").as_deref(), Some(vendor.as_bytes()));
}
