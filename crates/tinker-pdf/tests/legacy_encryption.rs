//! Encryption on save below revision 6 (SE-01.1): asked for by name, warned
//! of, and read back by the reader and by a second implementation of the
//! algorithms.
//!
//! `/O`, `/U` and the file key of every document written here are computed again
//! by `legacy_support` from what the file itself states and the passwords, so
//! that the writer is held to another reading of the clauses than its own.

mod legacy_support;
mod written_support;

use tinker_pdf::write::{self, SaveOptions};
use tinker_pdf::{
    AuthError, AuthLevel, Document, DocumentBuilder, Encryption, EncryptionCipher,
    EncryptionWeakness, LegacyCipher, LegacyEncryption, LegacyPasswordError, ObjRef, OpenedBy,
    PasswordEncoding, PublicKeyEncryption, SaveRefusal, SealError, SinkRefusal, WriteMode,
    WriteOptions,
};
use written_support::{Key, Locked};

/// Two documents another program would have written: one with a stream and an
/// information dictionary, and one with annotations, their appearances and
/// strings in every kind of object.
const SOURCES: [(&str, &[u8]); 2] = [
    (
        "simple-text",
        include_bytes!("../../../testdata/simple-text.pdf"),
    ),
    (
        "annotations",
        include_bytes!("../../../testdata/annotations.pdf"),
    ),
];

const CIPHERS: [LegacyCipher; 3] = [
    LegacyCipher::Rc4Of40Bits,
    LegacyCipher::Rc4Of128Bits,
    LegacyCipher::Aes128,
];

fn encryption(user: &str, owner: &str) -> Encryption {
    Encryption {
        user_password: user.into(),
        owner_password: owner.into(),
        permissions: -3904,
        entropy: [0x5c; 48],
    }
}

fn legacy(cipher: LegacyCipher, user: &str, owner: &str) -> LegacyEncryption {
    LegacyEncryption::new(cipher, encryption(user, owner)).expect("ASCII")
}

/// `source` saved by `options`, through the facade's save.
fn saved(source: &[u8], options: WriteOptions) -> write::Saved {
    let document = Document::open(source.to_vec()).expect("opens");
    let options = SaveOptions {
        write: options,
        ..SaveOptions::default()
    };
    write::save(&mut document.editor(), &options)
}

/// What every stream of `document` holds, decoded, in no order of the file's: a
/// layout may number its objects anew.
fn streams(document: &Document) -> Vec<Vec<u8>> {
    let cos = document.cos();
    let numbers = cos.xref().iter().map(|(num, _)| num);
    let mut out: Vec<Vec<u8>> = numbers
        .filter_map(|num| {
            let object = cos.get(ObjRef::new(num, 0)).ok()?;
            let stream = object.as_stream()?;
            let kind = stream.dict.get_name(tinker_pdf::Name::TYPE);
            let kind = kind.and_then(|kind| cos.name_bytes(kind));
            // How this file is laid out, and not what is in the document.
            if matches!(kind.as_deref(), Some(b"ObjStm" | b"XRef")) {
                return None;
            }
            cos.stream_decoded(ObjRef::new(num, 0)).ok()
        })
        .collect();
    out.sort();
    out
}

/// The layouts a rewrite has.
fn layouts() -> [(&'static str, WriteOptions); 4] {
    let plain = WriteOptions::default;
    [
        ("plain", plain()),
        (
            "compressed",
            WriteOptions {
                compress: true,
                ..plain()
            },
        ),
        (
            "packed",
            WriteOptions {
                object_streams: true,
                compress: true,
                ..plain()
            },
        ),
        (
            "linearized",
            WriteOptions {
                linearize: true,
                ..plain()
            },
        ),
    ]
}

/// SE-01.1: each cipher, in every layout, reads back through the reader with
/// every stream and every string as it was, for each of its passwords and for
/// nothing else; and what is weak about it is said.
#[test]
fn each_legacy_encryption_reads_back_and_is_warned_of() {
    use EncryptionWeakness::{KeyOf40Bits, PasswordsByMd5, Rc4};
    for (name, source) in SOURCES {
        let before = Document::open(source.to_vec()).expect("opens");
        for cipher in CIPHERS {
            for (layout, options) in layouts() {
                let what = format!("{name}, {cipher:?}, {layout}");
                // A linearized file has its hint stream besides.
                let of_the_layout = usize::from(options.linearize);
                let saved = saved(
                    source,
                    WriteOptions {
                        legacy_encryption: Some(legacy(cipher, "open", "own")),
                        ..options
                    },
                );
                let weak = match cipher {
                    LegacyCipher::Rc4Of40Bits => vec![KeyOf40Bits, Rc4, PasswordsByMd5],
                    LegacyCipher::Rc4Of128Bits => vec![Rc4, PasswordsByMd5],
                    _ => vec![PasswordsByMd5],
                };
                assert_eq!(saved.encryption_weaknesses, weak, "{what}");
                written_support::rewritten(
                    &what,
                    source,
                    Locked {
                        bytes: saved.bytes.clone(),
                        key: Key::Password("open"),
                    },
                );

                let locked = Document::open(saved.bytes.clone()).expect("opens");
                assert_eq!(locked.authenticate(""), Err(AuthError::WrongPassword));
                let theirs = streams(&before);
                let read = streams(&locked);
                let is_clear = |stream: &Vec<u8>| !stream.is_empty() && theirs.contains(stream);
                assert!(!read.iter().any(is_clear), "{what}: ciphertext");
                for (password, level) in [("open", AuthLevel::User), ("own", AuthLevel::Owner)] {
                    let after = Document::open(saved.bytes.clone()).expect("opens");
                    assert_eq!(after.authenticate(password), Ok(level), "{what}");
                    let read = streams(&after);
                    assert_eq!(read.len(), theirs.len() + of_the_layout, "{what}");
                    let is_there = |stream: &Vec<u8>| read.contains(stream);
                    assert!(theirs.iter().all(is_there), "{what}: the streams");
                    assert_eq!(after.metadata(), before.metadata(), "{what}");
                    for index in 0..before.page_count() {
                        let page = |document: &Document| document.page(index).expect("a page");
                        let text = |document: &Document| page(document).text().plain_text();
                        assert_eq!(text(&after), text(&before), "{what}: page {index}");
                        let notes = |document: &Document| -> Vec<Option<String>> {
                            let notes = page(document).annotations();
                            notes.into_iter().map(|note| note.contents).collect()
                        };
                        assert_eq!(notes(&after), notes(&before), "{what}: page {index}");
                    }
                }
                holds_to_the_algorithms(&what, &saved.bytes, cipher);
            }
        }
    }
}

/// `/O`, `/U` and the file key of `pdf`, which "open" and "own" open, are what
/// Algorithms 2 to 5 make of what the file says and of those passwords; and
/// its numbers are the ones Tables 20, 21 and 25 give the cipher.
fn holds_to_the_algorithms(what: &str, pdf: &[u8], cipher: LegacyCipher) {
    let document = Document::open(pdf.to_vec()).expect("opens");
    document.authenticate("open").expect("the user");
    let report = document.encryption().expect("encrypted");
    let (version, revision, bytes, by) = match cipher {
        LegacyCipher::Rc4Of40Bits => (1, 2, 5, EncryptionCipher::Rc4),
        LegacyCipher::Rc4Of128Bits => (2, 3, 16, EncryptionCipher::Rc4),
        _ => (4, 4, 16, EncryptionCipher::Aes128),
    };
    assert_eq!(
        (report.version, report.revision, report.key_bits),
        (version, Some(i64::from(revision)), bytes * 8),
        "{what}"
    );
    assert_eq!((report.streams, report.strings), (by, by), "{what}");
    assert_eq!(report.permissions.raw(), -3904, "{what}");

    let params = document.cos().encrypt_params().expect("encrypted");
    let id = params.id_first.as_deref().expect("an /ID");
    let o = legacy_support::o_entry(revision, bytes, b"open", b"own");
    assert_eq!(params.o.as_ref(), Some(&o), "{what}: Algorithm 3");
    let key = legacy_support::file_key(revision, bytes, b"open", &o, -3904, id);
    assert_eq!(
        document.file_key(),
        Some(key.clone()),
        "{what}: Algorithm 2"
    );
    let u = legacy_support::u_entry(revision, &key, id);
    let compared = if revision == 2 { 32 } else { 16 };
    let stated = params.u.as_deref().expect("a /U");
    assert_eq!(stated.len(), 32, "{what}");
    assert_eq!(
        stated[..compared],
        u[..compared],
        "{what}: Algorithms 4 and 5"
    );
}

/// Nothing but the option asks for one, and a file is never weaker than its
/// maker knew: the default is no encryption, `encryption` is revision 6 and
/// says of nothing that it is weak.
#[test]
fn revision_6_is_what_is_written_unless_an_older_one_is_named() {
    let (_, source) = SOURCES[0];
    assert!(WriteOptions::default().legacy_encryption.is_none());
    let plain = saved(source, WriteOptions::default());
    assert_eq!(plain.encryption_weaknesses, []);
    assert!(!Document::open(plain.bytes).expect("opens").is_encrypted());

    let newest = WriteOptions {
        encryption: Some(encryption("open", "own")),
        ..WriteOptions::default()
    };
    let sealed = saved(source, newest.clone());
    assert_eq!(sealed.encryption_weaknesses, []);
    let revision = |bytes: Vec<u8>| {
        let document = Document::open(bytes).expect("opens");
        document.encryption().expect("encrypted").revision
    };
    assert_eq!(revision(sealed.bytes), Some(6));

    // Both: the older one was named.
    let both = WriteOptions {
        legacy_encryption: Some(legacy(LegacyCipher::Aes128, "open", "own")),
        ..newest
    };
    assert_eq!(revision(saved(source, both).bytes), Some(4));
}

/// A password is written in PDFDocEncoding, and one that cannot be is refused, by
/// where and not by what.
#[test]
fn a_password_is_written_in_pdfdocencoding() {
    let (_, source) = SOURCES[0];
    for cipher in CIPHERS {
        let options = WriteOptions {
            legacy_encryption: Some(
                legacy_of(cipher, "d\u{e9}j\u{e0} \u{20ac}", "own").expect("it has"),
            ),
            ..WriteOptions::default()
        };
        let document = Document::open(saved(source, options).bytes).expect("opens");
        assert_eq!(
            document.authenticate("d\u{e9}j\u{e0} \u{20ac}"),
            Ok(AuthLevel::User)
        );
        assert_eq!(
            document.encryption().expect("encrypted").opened_by,
            Some(OpenedBy::UserPassword(PasswordEncoding::PdfDoc))
        );

        // PDFDocEncoding has no Cyrillic.
        let error = legacy_of(cipher, "ab\u{43f}", "own").expect_err("no code");
        assert_eq!(error, LegacyPasswordError::User { character: 2 });
        assert!(!error.to_string().contains('\u{43f}'), "{error}");
        assert_eq!(
            legacy_of(cipher, "open", "\u{43f}").expect_err("no code"),
            LegacyPasswordError::Owner { character: 0 }
        );
    }
}

fn legacy_of(
    cipher: LegacyCipher,
    user: &str,
    owner: &str,
) -> Result<LegacyEncryption, LegacyPasswordError> {
    LegacyEncryption::new(cipher, encryption(user, owner))
}

/// Algorithm 3 step (a): with no owner password the user's is the owner's too,
/// and the empty one opens nothing it was not given to.
#[test]
fn an_empty_owner_password_is_the_users() {
    let (_, source) = SOURCES[0];
    for cipher in CIPHERS {
        let options = WriteOptions {
            legacy_encryption: Some(legacy(cipher, "open", "")),
            ..WriteOptions::default()
        };
        let document = Document::open(saved(source, options).bytes).expect("opens");
        assert_eq!(document.authenticate(""), Err(AuthError::WrongPassword));
        assert_eq!(document.authenticate("open"), Ok(AuthLevel::Owner));
    }
}

/// Two files with one password have two keys, and an object's twin in one file
/// is not its twin in the ciphertext.
#[test]
fn no_two_files_have_one_key() {
    let (_, source) = SOURCES[0];
    for cipher in CIPHERS {
        let key = |entropy: u8| {
            let encryption = Encryption {
                entropy: [entropy; 48],
                ..encryption("open", "own")
            };
            let options = WriteOptions {
                legacy_encryption: Some(LegacyEncryption::new(cipher, encryption).expect("ASCII")),
                ..WriteOptions::default()
            };
            let document = Document::open(saved(source, options).bytes).expect("opens");
            document.authenticate("open").expect("the user");
            document.file_key()
        };
        assert_ne!(key(1), key(2), "{cipher:?}");
        assert_eq!(key(1), key(1), "{cipher:?}: and the same entropy one file");
    }
}

/// Whatever asks whether a save encrypts counts this one: replacing the
/// encryption of a document takes the owner's authority, a save to recipients
/// refuses a password beside them, and an update of the file is sealed with
/// the file's own key.
#[test]
fn a_legacy_encryption_is_one_everywhere() {
    let (_, source) = SOURCES[0];
    let asked = |cipher| WriteOptions {
        legacy_encryption: Some(legacy(cipher, "open", "own")),
        ..WriteOptions::default()
    };
    for cipher in CIPHERS {
        let first = saved(source, asked(cipher)).bytes;
        let document = Document::open(first.clone()).expect("opens");
        document.authenticate("open").expect("the user");
        let editor = document.editor();
        assert_eq!(
            editor.check_save(&WriteOptions::default()),
            Err(SaveRefusal::WouldDecrypt)
        );
        assert!(matches!(
            editor.check_save(&asked(cipher)),
            Err(SaveRefusal::OwnerAuthorityNeeded { .. })
        ));
        let sealed = PublicKeyEncryption::seal(
            &[include_bytes!("signature_support/visible-signer.der").to_vec()],
            -1,
            &mut Counting(0),
        )
        .expect("an RSA certificate");
        assert_eq!(
            editor.save_sealed(&asked(cipher), &sealed),
            Err(SealError::PasswordAlsoRequested)
        );

        let document = Document::open(first).expect("opens");
        document.authenticate("own").expect("the owner");
        let mut editor = document.editor();
        assert_eq!(editor.check_save(&asked(cipher)), Ok(()));
        assert!(editor.rotate_page(0, 90));
        let updated = editor.save(&WriteOptions {
            mode: WriteMode::Incremental,
            ..WriteOptions::default()
        });
        let document = Document::open(updated).expect("opens");
        assert_eq!(document.authenticate("open"), Ok(AuthLevel::User));
        assert_eq!(document.page(0).expect("a page").rotation(), 90);
        let before = Document::open(source.to_vec()).expect("opens");
        let text = |document: &Document| document.page(0).expect("a page").text().plain_text();
        assert_eq!(text(&document), text(&before), "{cipher:?}");
    }
}

struct Counting(u8);

impl tinker_pdf::EntropySource for Counting {
    fn fill(&mut self, out: &mut [u8]) -> bool {
        for byte in out {
            self.0 = self.0.wrapping_add(29);
            *byte = self.0;
        }
        true
    }
}

/// A file that is written as it is built has its identifier last, and a key of
/// these revisions is made of it first.
#[test]
fn a_streamed_file_has_no_legacy_encryption() {
    let options = WriteOptions {
        legacy_encryption: Some(legacy(LegacyCipher::Aes128, "open", "own")),
        ..WriteOptions::default()
    };
    assert_eq!(
        SinkRefusal::of(&options),
        Some(SinkRefusal::LegacyEncryption)
    );
    let refused = DocumentBuilder::new().stream_to(Vec::new(), &options);
    assert_eq!(refused.err(), Some(SinkRefusal::LegacyEncryption));
}

/// Neither an option that is printed nor what is made of it holds a password.
#[test]
fn an_option_that_is_printed_holds_no_password() {
    let options = WriteOptions {
        encryption: Some(encryption("correct-horse", "battery-staple")),
        legacy_encryption: Some(legacy(
            LegacyCipher::Aes128,
            "correct-horse",
            "battery-staple",
        )),
        ..WriteOptions::default()
    };
    let printed = format!("{options:?}");
    assert!(printed.contains("Aes128") && printed.contains("-3904"));
    for secret in ["horse", "staple", "92, 92"] {
        assert!(!printed.contains(secret), "{printed}");
    }
}
