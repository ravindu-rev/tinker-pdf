//! The routes into an encrypted document (SE-06.1): a password in whichever
//! encoding the file was made with, the file key itself, and the report of
//! which it was.
//!
//! The documents before revision 5 are `legacy_support`'s, encrypted by its own
//! reading of the standard's algorithms, which is what lets a password be any
//! bytes at all. That a password is tried no more often than it has spellings
//! is `security.rs`'s own test to show, in `tinker-pdf-cos`.

mod legacy_support;
mod written_support;

use legacy_support::{Legacy, PAGE, TITLE};
use tinker_pdf::{
    AuthError, AuthLevel, Document, Encryption, EncryptionCipher, FileKeyError, OpenedBy,
    PasswordEncoding, Recipient, WriteOptions,
};
use written_support::{Key, Locked};

/// Everything in `document` is what was encrypted.
fn reads(what: &str, document: &Document) {
    let text = document.page(0).expect("a page").text().plain_text();
    assert_eq!(text.trim(), PAGE, "{what}: a stream");
    let title = document.metadata().title;
    assert_eq!(title.as_deref(), Some(TITLE), "{what}: a string");
}

fn open(pdf: &[u8]) -> Document {
    Document::open(pdf.to_vec()).expect("opens")
}

/// What opened a document, by its own report.
fn opened_by(document: &Document) -> Option<OpenedBy> {
    document.encryption().expect("encrypted").opened_by
}

/// "déjà vu, 5 €†": every character is in PDFDocEncoding and in code page
/// 1252, at other places; and "déjà †" is in all three, at others again.
const WITH_EURO: &str = "d\u{e9}j\u{e0} vu, 5 \u{20ac}\u{2020}";
const WITHOUT: &str = "d\u{e9}j\u{e0} \u{2020}";

/// SE-06.1's first route: a file is encrypted under bytes, and the password
/// typed for it is characters. Each file here opens for the characters its
/// maker's encoding made the bytes of, as the user's password and as the
/// owner's, at every revision that takes bytes.
#[test]
fn a_password_opens_a_file_made_in_another_encoding() {
    use PasswordEncoding::{MacRoman, PdfDoc, Utf8, WinAnsi};
    for (typed, bytes, encoding) in [
        (WITH_EURO, WITH_EURO.as_bytes().to_vec(), Utf8),
        (WITH_EURO, b"d\xe9j\xe0 vu, 5 \xa0\x81".to_vec(), PdfDoc),
        (WITH_EURO, b"d\xe9j\xe0 vu, 5 \x80\x86".to_vec(), WinAnsi),
        (WITHOUT, b"d\x8ej\x88 \xa0".to_vec(), MacRoman),
    ] {
        for (at, legacy) in Legacy::all(&bytes, b"another").into_iter().enumerate() {
            let what = format!("{}, {encoding:?}", legacy.name());
            let pdf = legacy.document();
            if at == 0 {
                let locked = Locked {
                    bytes: pdf.clone(),
                    key: Key::Password("another"),
                };
                written_support::authored(&what, locked);
            }
            let document = open(&pdf);
            assert_eq!(document.authenticate(typed), Ok(AuthLevel::User), "{what}");
            assert_eq!(opened_by(&document), Some(OpenedBy::UserPassword(encoding)));
            reads(&what, &document);

            let owned = Legacy {
                user: b"another".to_vec(),
                owner: bytes.clone(),
                ..legacy
            };
            let document = open(&owned.document());
            assert_eq!(document.authenticate(typed), Ok(AuthLevel::Owner), "{what}");
            assert_eq!(
                opened_by(&document),
                Some(OpenedBy::OwnerPassword(encoding))
            );
            reads(&what, &document);

            // The wrong characters are wrong in every encoding, and leave the
            // document as it was.
            let document = open(&pdf);
            assert_eq!(
                document.authenticate("d\u{e9}j\u{e0}"),
                Err(AuthError::WrongPassword)
            );
            assert_eq!(opened_by(&document), None);
        }
    }
}

/// A password of ASCII is the same bytes in all of them, and is what it was.
#[test]
fn an_ascii_password_is_what_it_is() {
    for legacy in Legacy::all(b"open", b"own") {
        for (password, level, by) in [
            (
                "open",
                AuthLevel::User,
                OpenedBy::UserPassword(PasswordEncoding::Utf8),
            ),
            (
                "own",
                AuthLevel::Owner,
                OpenedBy::OwnerPassword(PasswordEncoding::Utf8),
            ),
        ] {
            let document = open(&legacy.document());
            assert_eq!(document.authenticate(password), Ok(level));
            assert_eq!(opened_by(&document), Some(by));
            reads(&legacy.name(), &document);
        }
    }
}

/// A document at revision 6, as this engine writes one.
fn at_revision_6(user: &str) -> Vec<u8> {
    let legacy = Legacy::all(b"", b"").swap_remove(0);
    let source = open(&legacy.document());
    source.authenticate("").expect("the empty password");
    source.editor().save(&WriteOptions {
        encryption: Some(Encryption {
            user_password: user.into(),
            owner_password: "own".into(),
            permissions: -3904,
            entropy: [0x31; 48],
        }),
        ..WriteOptions::default()
    })
}

/// SE-06.1's second route: the key that every password leads to opens the
/// document by itself, at every revision; the document's own key, computed by
/// the test, is the one that is handed out.
#[test]
fn a_document_opens_by_its_file_key() {
    let mut cases: Vec<_> = Legacy::all(b"open", b"own")
        .iter()
        .map(|legacy| {
            (
                legacy.name(),
                legacy.document(),
                "open".to_string(),
                Some(legacy.file_key()),
            )
        })
        .collect();
    cases.push((
        "revision 6".to_string(),
        at_revision_6(WITH_EURO),
        WITH_EURO.to_string(),
        None,
    ));
    for (what, pdf, password, computed) in cases {
        let document = open(&pdf);
        assert_eq!(document.file_key(), None, "{what}: nothing has opened it");
        document.authenticate(&password).expect("the password");
        let key = document.file_key().expect("it is open");
        if let Some(computed) = computed {
            assert_eq!(key, computed, "{what}");
        }

        let document = open(&pdf);
        assert_eq!(
            document.authenticate_with_file_key(&key),
            Ok(AuthLevel::User),
            "{what}: a key says nothing of who holds it"
        );
        assert_eq!(opened_by(&document), Some(OpenedBy::FileKey), "{what}");
        assert_eq!(document.file_key().as_ref(), Some(&key), "{what}");
        reads(&what, &document);

        // Another key, and what is no key of this document at all.
        let mut other = key.clone();
        other[0] ^= 0x80;
        let document = open(&pdf);
        assert_eq!(
            document.authenticate_with_file_key(&other),
            Err(FileKeyError::WrongKey),
            "{what}"
        );
        for length in [0, key.len() - 1, key.len() + 1] {
            assert_eq!(
                document.authenticate_with_file_key(&vec![0x5a; length]),
                Err(FileKeyError::WrongLength {
                    expected: key.len(),
                    found: length
                }),
                "{what}"
            );
        }
        assert_eq!(document.auth_level(), AuthLevel::None, "{what}");
        assert_eq!(document.file_key(), None, "{what}");
    }

    let plain = Document::open(at_plain()).expect("opens");
    assert_eq!(
        plain.authenticate_with_file_key(&[0; 16]),
        Err(FileKeyError::NotEncrypted)
    );
    assert_eq!((plain.file_key(), plain.encryption()), (None, None));
}

/// The same document without encryption.
fn at_plain() -> Vec<u8> {
    let source = open(&Legacy::all(b"", b"")[0].document());
    source.authenticate("").expect("the empty password");
    source.editor().save(&WriteOptions::default())
}

/// A document of a handler this engine does not have is one whose ciphers it
/// does: with the key, it opens. Nothing in it says whether a key is its own.
#[test]
fn a_foreign_handlers_document_opens_by_its_file_key() {
    for legacy in Legacy::all(b"open", b"own") {
        let what = format!("a vendor's, {}", legacy.name());
        // The key for each object is made as the public-key handler makes it.
        let document = open(&legacy.document_of("Vendor.Secure"));
        assert_eq!(
            document.authenticate("open"),
            Err(AuthError::UnsupportedHandler),
            "{what}"
        );
        let key = legacy.file_key();
        assert_eq!(
            document.authenticate_with_file_key(&key),
            Ok(AuthLevel::User),
            "{what}"
        );
        assert_eq!(opened_by(&document), Some(OpenedBy::FileKey));
        reads(&what, &document);

        let other: Vec<u8> = key.iter().map(|byte| !byte).collect();
        let document = open(&legacy.document_of("Vendor.Secure"));
        assert_eq!(
            document.authenticate_with_file_key(&other),
            Ok(AuthLevel::User)
        );
        assert_ne!(document.metadata().title.as_deref(), Some(TITLE), "{what}");
    }

    // /V 3 is "an unpublished algorithm" (Table 20), and there is no /V 7.
    let legacy = &Legacy::all(b"open", b"own")[0];
    for version in [3, 7] {
        let entries = legacy
            .entries()
            .replacen("/V 1", &format!("/V {version}"), 1);
        let pdf = legacy_support::document(&format!("/Filter /Vendor.Secure {entries}"), |_, b| {
            b.to_vec()
        });
        assert_eq!(
            open(&pdf).authenticate_with_file_key(&legacy.file_key()),
            Err(FileKeyError::UnsupportedAlgorithm { version })
        );
    }
}

/// SE-06.1's report: how a document is encrypted, whether or not it is open,
/// and what opened it.
#[test]
fn a_document_says_how_it_is_encrypted() {
    use EncryptionCipher::{Aes128, Aes256, Rc4};
    let mut cases: Vec<_> = Legacy::all(b"open", b"own")
        .iter()
        .zip([(1, 2, 40), (2, 3, 128), (4, 4, 128), (4, 4, 128)])
        .map(|(legacy, numbers)| {
            let cipher = if legacy.aes { Aes128 } else { Rc4 };
            (legacy.document(), numbers, cipher)
        })
        .collect();
    cases.push((at_revision_6("open"), (5, 6, 256), Aes256));
    for (pdf, (version, revision, bits), cipher) in cases {
        let document = open(&pdf);
        for by in [None, Some(OpenedBy::UserPassword(PasswordEncoding::Utf8))] {
            if by.is_some() {
                document.authenticate("open").expect("the password");
            }
            let report = document.encryption().expect("encrypted");
            assert_eq!(report.handler, "Standard");
            assert_eq!(report.sub_filter, None);
            assert_eq!(
                (report.version, report.revision, report.key_bits),
                (version, Some(revision), bits)
            );
            assert_eq!((report.streams, report.strings), (cipher, cipher));
            assert!(report.metadata);
            assert_eq!(report.permissions.raw(), -3904);
            assert_eq!(report.opened_by, by);
        }
    }
}

/// The report can be printed: neither the password that opened the document
/// nor the key it led to is in it, in any spelling a `Debug` gives bytes.
#[test]
fn the_report_holds_no_secret() {
    for (pdf, password) in [
        (
            Legacy::all(b"correct-horse", b"own")[3].document(),
            "correct-horse",
        ),
        (at_revision_6("correct-horse"), "correct-horse"),
    ] {
        let document = open(&pdf);
        document.authenticate(password).expect("the password");
        let key = document.file_key().expect("open");
        let printed = [
            format!("{:?}", document.encryption()),
            format!("{:#?}", document.encryption()),
            format!("{:?}", document.cos().file_key()),
        ];
        for printed in printed {
            assert!(!printed.contains("horse"), "{printed}");
            assert!(!printed.contains(&legacy_support::hex(&key[..4])));
            let listed: Vec<String> = key[..4].iter().map(u8::to_string).collect();
            assert!(!printed.contains(&listed.join(", ")), "{printed}");
        }
    }
}

/// A recipient's key and a file key open one public-key document, and each is
/// reported as what it is.
#[test]
fn a_public_key_document_says_what_opened_it() {
    const FIXTURE: &[u8] = include_bytes!("pubsec_support/pubsec-rc4-128.pdf");
    const CONTENT_KEY: &[u8] = include_bytes!("pubsec_support/content-key.bin");
    struct Holder;
    impl Recipient for Holder {
        fn unseal(&self, _: &[u8], _: Option<&[u8]>, _: Option<&[u8]>) -> Option<Vec<u8>> {
            Some(CONTENT_KEY.to_vec())
        }
    }
    let document = open(FIXTURE);
    document
        .authenticate_with_recipient(&Holder)
        .expect("the holder");
    let report = document.encryption().expect("encrypted");
    assert_eq!(report.handler, "Adobe.PubSec");
    assert_eq!(report.opened_by, Some(OpenedBy::Recipient));
    assert_eq!(
        (report.key_bits, report.streams),
        (128, EncryptionCipher::Rc4)
    );
    let key = document.file_key().expect("open");
    let title = document.metadata().title;

    let document = open(FIXTURE);
    assert_eq!(
        document.authenticate_with_file_key(&key),
        Ok(AuthLevel::User)
    );
    assert_eq!(opened_by(&document), Some(OpenedBy::FileKey));
    assert_eq!(document.metadata().title, title);
    assert_eq!(title.as_deref(), Some("PubSec fixture"));
}
