//! A security handler of the host's (SE-08.1), for documents whose `/Filter`
//! names one this engine does not have.
//!
//! The documents are `legacy_support`'s under a vendor's name: encrypted by the
//! standard's own algorithms with a key only the test has, by AES-256 under a
//! key of the test's, and by a cipher that is in no standard at all.

mod legacy_support;
mod written_support;

use std::sync::{Arc, Mutex};

use legacy_support::{Legacy, PAGE, TITLE};
use tinker_pdf::{
    AuthError, AuthLevel, Document, DocumentError, EncryptedItem, EncryptedKind, Encryption,
    EncryptionCipher, EncryptionDictionary, EncryptionEntryValue, HandlerFault, HostKey, ObjRef,
    OpenError, OpenOptions, OpenedBy, SaveRefusal, SecurityHandler, SliceSource, Unlocked,
    WriteMode, WriteOptions,
};
use tinker_pdf_crypto::aes;

/// The host's handler: what it answers, and what it was asked.
struct Vendor {
    answer: Unlocked,
    asked: Mutex<Vec<EncryptionDictionary>>,
    items: Mutex<Vec<EncryptedItem>>,
}

impl Vendor {
    fn answering(answer: Unlocked) -> Arc<Vendor> {
        Arc::new(Vendor {
            answer,
            asked: Mutex::default(),
            items: Mutex::default(),
        })
    }

    fn times_asked(&self) -> usize {
        self.asked.lock().expect("no panic").len()
    }
}

impl SecurityHandler for Vendor {
    fn unlock(&self, dictionary: &EncryptionDictionary) -> Unlocked {
        self.asked
            .lock()
            .expect("no panic")
            .push(dictionary.clone());
        self.answer.clone()
    }

    fn decrypt(&self, item: EncryptedItem, data: &[u8]) -> Option<Vec<u8>> {
        let object = item.object.num;
        self.items.lock().expect("no panic").push(item);
        // What the vendor wrote ahead of everything it encrypted.
        let sealed = data.strip_prefix(b"VS1:")?;
        Some(shifted(object, sealed))
    }
}

/// A cipher that is in no standard: its own inverse.
fn shifted(object: u32, data: &[u8]) -> Vec<u8> {
    let key = |at: usize| (object as u8).wrapping_mul(31) ^ (at as u8).wrapping_mul(7) ^ 0xa5;
    let bytes = data.iter().enumerate();
    bytes.map(|(at, byte)| byte ^ key(at)).collect()
}

/// A document whose every string and stream is under that cipher.
fn private_document() -> Vec<u8> {
    legacy_support::document(
        "/Filter /Vendor.Secure /V 0 /Scheme << /Name (Shift) /Rounds [1 2.5 true null] \
         /Next 3 0 R >>",
        |object, plain| [b"VS1:", &shifted(object, plain)[..]].concat(),
    )
}

fn options(handler: &Arc<Vendor>) -> OpenOptions {
    let handler: Arc<dyn SecurityHandler> = handler.clone();
    OpenOptions::default().with_security_handler(handler)
}

fn reads(what: &str, document: &Document) {
    let text = document.page(0).expect("a page").text().plain_text();
    assert_eq!(text.trim(), PAGE, "{what}: a stream");
    let title = document.metadata().title;
    assert_eq!(title.as_deref(), Some(TITLE), "{what}: a string");
}

/// The documents a key opens, each with the key and the cipher.
fn keyed() -> Vec<(String, Vec<u8>, Vec<u8>, EncryptionCipher)> {
    let mut out: Vec<(String, Vec<u8>, Vec<u8>, EncryptionCipher)> = Legacy::all(b"open", b"own")
        .iter()
        .map(|legacy| {
            let cipher = if legacy.aes {
                EncryptionCipher::Aes128
            } else {
                EncryptionCipher::Rc4
            };
            let pdf = legacy.document_of("Vendor.Secure");
            (legacy.name(), pdf, legacy.file_key(), cipher)
        })
        .collect();
    let key = [0x3c; 32];
    out.push((
        "AES-256".to_string(),
        legacy_support::document("/Filter /Vendor.Secure /V 5", |object, plain| {
            let iv = [object as u8; 16];
            aes::cbc_encrypt_with_iv_prefix(&key, &iv, plain).expect("32 bytes")
        }),
        key.to_vec(),
        EncryptionCipher::Aes256,
    ));
    out
}

/// SE-08.1, by key: the host gives the file key and says the cipher, and the
/// document is open when it is opened, buffered and streamed alike.
#[test]
fn a_hosts_key_opens_a_vendors_document() {
    for (what, pdf, key, cipher) in keyed() {
        for owner in [false, true] {
            let mut host = HostKey::new(key.clone(), cipher);
            host.owner = owner;
            let vendor = Vendor::answering(Unlocked::Key(host));
            let options = options(&vendor);
            let level = if owner {
                AuthLevel::Owner
            } else {
                AuthLevel::User
            };
            let source = Arc::new(SliceSource::new(pdf.clone()));
            for document in [
                Document::open_with(pdf.clone(), &options).expect("opens"),
                Document::open_streaming_with(source, &options).expect("opens"),
            ] {
                assert_eq!(document.auth_level(), level, "{what}");
                assert_eq!(document.readable(), Ok(()), "{what}");
                reads(&what, &document);
                assert_eq!(
                    document.permissions().print(),
                    owner || !is_restricted(&pdf)
                );
                // It is open, and a password has nothing to add.
                assert_eq!(document.authenticate("anything"), Ok(level), "{what}");
                assert_eq!(document.file_key().as_ref(), Some(&key), "{what}");

                let report = document.encryption().expect("encrypted");
                assert_eq!(report.handler, "Vendor.Secure");
                assert_eq!(report.opened_by, Some(OpenedBy::SecurityHandler));
                assert_eq!((report.streams, report.strings), (cipher, cipher), "{what}");
                assert_eq!(report.key_bits, key.len() * 8, "{what}");
            }
            assert_eq!(vendor.times_asked(), 2, "{what}: once for each document");
            assert_eq!(vendor.items.lock().expect("no panic").len(), 0, "{what}");
        }
    }
}

/// Whether the document's `/P` keeps its user from printing: `Legacy`'s does,
/// and one without a `/P` keeps nobody from anything.
fn is_restricted(pdf: &[u8]) -> bool {
    pdf.windows(4).any(|window| window == b"/P -")
}

/// SE-08.1, an object at a time: the host has the cipher as well, and is handed
/// every string and stream with the object it is in, and nothing else.
#[test]
fn a_host_decrypts_a_document_an_object_at_a_time() {
    let vendor = Vendor::answering(Unlocked::PerObject { owner: false });
    let document = Document::open_with(private_document(), &options(&vendor)).expect("opens");
    assert_eq!(document.auth_level(), AuthLevel::User);
    reads("private", &document);

    let items = vendor.items.lock().expect("no panic").clone();
    let mut items: Vec<_> = items
        .iter()
        .map(|item| (item.object.num, item.kind))
        .collect();
    items.sort_by_key(|(num, _)| *num);
    items.dedup();
    assert_eq!(
        items,
        [(4, EncryptedKind::Stream), (6, EncryptedKind::String)],
        "the page and the title, and never the encryption dictionary"
    );

    let report = document.encryption().expect("encrypted");
    assert_eq!(report.streams, EncryptionCipher::Private);
    assert_eq!((report.key_bits, document.file_key()), (0, None));

    // The dictionary came as a value, whole, with the file's identifier.
    let asked = vendor.asked.lock().expect("no panic");
    let [dictionary] = &asked[..] else {
        panic!("asked once");
    };
    assert_eq!(dictionary.handler(), b"Vendor.Secure");
    assert_eq!(dictionary.get(b"V"), Some(EncryptionEntryValue::Int(0)));
    assert_eq!(dictionary.get(b"Missing"), None);
    assert_eq!(
        dictionary.identifier.as_deref(),
        Some(&legacy_support::ID[..])
    );
    let Some(EncryptionEntryValue::Dict(scheme)) = dictionary.get(b"Scheme") else {
        panic!("{dictionary:?}");
    };
    let of = |key: &[u8]| {
        scheme
            .iter()
            .find(|entry| entry.key == key)
            .map(|e| &e.value)
    };
    assert_eq!(
        of(b"Name"),
        Some(&EncryptionEntryValue::String(b"Shift".to_vec()))
    );
    assert_eq!(
        of(b"Rounds"),
        Some(&EncryptionEntryValue::Array(vec![
            EncryptionEntryValue::Int(1),
            EncryptionEntryValue::Real(2.5),
            EncryptionEntryValue::Bool(true),
            EncryptionEntryValue::Null,
        ]))
    );
    assert_eq!(
        of(b"Next"),
        Some(&EncryptionEntryValue::Ref(ObjRef::new(3, 0)))
    );
}

/// A handler that has AES-256's key and decrypts with it itself.
struct AnObjectAtATime {
    key: Vec<u8>,
    items: Mutex<Vec<EncryptedItem>>,
}

impl SecurityHandler for AnObjectAtATime {
    fn unlock(&self, _: &EncryptionDictionary) -> Unlocked {
        Unlocked::PerObject { owner: false }
    }

    fn decrypt(&self, item: EncryptedItem, data: &[u8]) -> Option<Vec<u8>> {
        self.items.lock().expect("no panic").push(item);
        Some(aes::cbc_decrypt_with_iv_prefix(&self.key, data).0)
    }
}

/// 7.5.8.2 and 7.6.2 have a cross-reference stream in clear, and the strings of an
/// object stream decrypted with it: a host is handed neither, and so reads a
/// document that has them by either way.
#[test]
fn a_host_is_handed_only_what_is_encrypted() {
    let source = Document::open(Legacy::all(b"", b"")[0].document()).expect("opens");
    source.authenticate("").expect("the empty password");
    let standard = source.editor().save(&WriteOptions {
        object_streams: true,
        compress: true,
        encryption: Some(Encryption {
            user_password: "open".into(),
            owner_password: "own".into(),
            permissions: -1,
            entropy: [0x2f; 48],
        }),
        ..WriteOptions::default()
    });
    let document = Document::open(standard.clone()).expect("opens");
    document.authenticate("open").expect("the password");
    let key = document.file_key().expect("it is open");

    // The same document under another handler's name, which is as long.
    let name = b"/Filter /Standard";
    let at = standard
        .windows(name.len())
        .position(|window| window == name)
        .expect("the encryption dictionary is in clear");
    let mut vendors = standard;
    vendors[at..at + name.len()].copy_from_slice(b"/Filter /Vendor.S");

    let by_key = HostKey::new(key.clone(), EncryptionCipher::Aes256);
    let by_key = Vendor::answering(Unlocked::Key(by_key));
    let document = Document::open_with(vendors.clone(), &options(&by_key)).expect("opens");
    reads("by key", &document);

    let handler = Arc::new(AnObjectAtATime {
        key,
        items: Mutex::default(),
    });
    let options = OpenOptions::default().with_security_handler(handler.clone());
    let document = Document::open_with(vendors, &options).expect("opens");
    reads("an object at a time", &document);
    let cos = document.cos();
    let items = handler.items.lock().expect("no panic");
    assert!(!items.is_empty());
    let mut kinds = Vec::new();
    for item in items.iter() {
        assert_eq!(item.kind, EncryptedKind::Stream, "{item:?}");
        let object = cos.get(item.object).expect("it is there");
        let dict = &object.as_stream().expect("a stream").dict;
        let kind = dict.get_name(tinker_pdf::Name::TYPE);
        kinds.extend(kind.and_then(|kind| cos.name_bytes(kind)));
    }
    let has = |kind: &[u8]| kinds.iter().any(|found| **found == *kind);
    assert!(has(b"ObjStm") && !has(b"XRef"), "{items:?}");
}

/// What a host cannot decrypt is read as empty, and the rest of the document as
/// it is.
#[test]
fn what_a_host_cannot_decrypt_is_empty() {
    let vendor = Vendor::answering(Unlocked::PerObject { owner: false });
    // The title without what the vendor writes ahead of everything.
    let pdf = legacy_support::document("/Filter /Vendor.Secure /V 0", |object, plain| {
        if object == 6 {
            return plain.to_vec();
        }
        [b"VS1:", &shifted(object, plain)[..]].concat()
    });
    let document = Document::open_with(pdf, &options(&vendor)).expect("opens");
    let text = document.page(0).expect("a page").text().plain_text();
    assert_eq!(text.trim(), PAGE);
    assert_eq!(document.metadata().title.unwrap_or_default(), "");
}

/// With no host's handler, or one that has nothing for the document, it is
/// locked, and what is said of it is why no password will do.
#[test]
fn an_unanswered_document_is_locked_and_says_why() {
    let nothing = Vendor::answering(Unlocked::No);
    for options in [OpenOptions::default(), options(&nothing)] {
        let document = Document::open_with(private_document(), &options).expect("opens");
        assert_eq!(document.auth_level(), AuthLevel::None);
        assert_eq!(
            document.readable(),
            Err(DocumentError::UnsupportedEncryption)
        );
        assert_eq!(
            document.authenticate("open"),
            Err(AuthError::UnsupportedHandler)
        );
        let report = document.encryption().expect("encrypted");
        assert_eq!(report.opened_by, None);
    }
    assert_eq!(nothing.times_asked(), 1);
}

/// A document of the engine's own handlers is nobody else's to open, and one
/// that is not encrypted has nothing to ask.
#[test]
fn a_host_is_not_asked_for_what_is_not_its_own() {
    let vendor = Vendor::answering(Unlocked::PerObject { owner: true });
    let standard = Legacy::all(b"open", b"own")[3].document();
    let public: &[u8] = include_bytes!("pubsec_support/pubsec-rc4-128.pdf");
    let plain: &[u8] = include_bytes!("../../../testdata/simple-text.pdf");
    for (pdf, readable) in [
        (standard, Err(DocumentError::PasswordRequired)),
        (public.to_vec(), Err(DocumentError::PasswordRequired)),
        (plain.to_vec(), Ok(())),
    ] {
        let document = Document::open_with(pdf, &options(&vendor)).expect("opens");
        assert_eq!(document.auth_level(), AuthLevel::None);
        assert_eq!(document.readable(), readable);
    }
    assert_eq!(vendor.times_asked(), 0);
}

/// An answer is held to what its cipher takes before anything is decrypted: a
/// key that cannot be one refuses the open by name.
#[test]
fn a_key_that_cannot_be_one_is_a_typed_error() {
    use EncryptionCipher::{Aes128, Aes256, Private, Rc4};
    for (cipher, bytes) in [
        (Rc4, 4),
        (Rc4, 17),
        (Aes128, 15),
        (Aes128, 32),
        (Aes256, 16),
    ] {
        let key = HostKey::new(vec![0x11; bytes], cipher);
        let vendor = Vendor::answering(Unlocked::Key(key));
        let refused = Document::open_with(private_document(), &options(&vendor));
        assert_eq!(
            refused.err(),
            Some(OpenError::SecurityHandler(HandlerFault::KeyLength {
                cipher,
                bytes
            }))
        );
    }
    // The strings' cipher is held to it as the streams' is.
    let mut mixed = HostKey::new(vec![0x11; 32], Aes256);
    mixed.strings = Rc4;
    let vendor = Vendor::answering(Unlocked::Key(mixed));
    assert_eq!(
        Document::open_with(private_document(), &options(&vendor)).err(),
        Some(OpenError::SecurityHandler(HandlerFault::KeyLength {
            cipher: Rc4,
            bytes: 32
        }))
    );
    let private = Vendor::answering(Unlocked::Key(HostKey::new(vec![0x11; 16], Private)));
    assert_eq!(
        Document::open_with(private_document(), &options(&private)).err(),
        Some(OpenError::SecurityHandler(HandlerFault::PrivateCipher))
    );
}

/// An update is sealed under the host's key and opens by it again; an update of
/// what only the host can encrypt is refused; and a rewrite is a document of
/// its own either way.
#[test]
fn a_vendors_document_is_saved_as_what_it_is() {
    let incremental = WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    };
    for (what, pdf, key, cipher) in keyed() {
        let vendor = Vendor::answering(Unlocked::Key(HostKey::new(key, cipher)));
        let options = options(&vendor);
        let document = Document::open_with(pdf, &options).expect("opens");
        let mut editor = document.editor();
        assert!(editor.rotate_page(0, 90));
        let _ = editor.set_title("Another title");
        assert_eq!(editor.check_save(&incremental), Ok(()), "{what}");
        let updated = editor.save(&incremental);
        let clear = b"Another title";
        assert!(
            !updated.windows(clear.len()).any(|window| window == clear),
            "{what}: what was added is encrypted too"
        );
        let document = Document::open_with(updated, &options).expect("opens");
        assert_eq!(document.page(0).expect("a page").rotation(), 90, "{what}");
        let title = document.metadata().title;
        assert_eq!(title.as_deref(), Some("Another title"), "{what}");
    }

    let vendor = Vendor::answering(Unlocked::PerObject { owner: true });
    let document = Document::open_with(private_document(), &options(&vendor)).expect("opens");
    let mut editor = document.editor();
    assert!(editor.rotate_page(0, 90));
    assert_eq!(
        editor.check_save(&incremental),
        Err(SaveRefusal::WouldDecrypt)
    );
    assert_eq!(editor.check_decrypt(), Ok(()), "with the owner's authority");
    let rewritten = editor.save(&WriteOptions::default());
    let document = written_support::authored("a vendor's document, decrypted", rewritten);
    assert!(!document.is_encrypted());
    reads("rewritten", &document);
}
