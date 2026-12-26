//! AES-GCM (SE-02.1) held to NIST's CAVP files and to Wycheproof's.
//!
//! `tests/data/cavp/aes_gcm_128.rsp` and `aes_gcm_256.rsp` say in their
//! headers what they are of and what was left out; the Wycheproof selection
//! has the traps NIST's files do not set, a counter that comes round among
//! them. How the hash is computed, and that it counts alike whatever it is
//! given, is `src/gcm.rs`'s own tests' to show.

mod vectors;

use tinker_pdf_crypto::gcm::{AesGcm, GcmRefusal, TAG_BYTES};
use vectors::{assignments, unhex, Selection, Tally};

const NIST_128: &str = include_str!("data/cavp/aes_gcm_128.rsp");
const NIST_256: &str = include_str!("data/cavp/aes_gcm_256.rsp");

/// One ciphertext of a file, and what is in it where it opens.
#[derive(Default)]
struct Case {
    key: Vec<u8>,
    iv: Vec<u8>,
    sealed: Vec<u8>,
    data: Vec<u8>,
    tag: Vec<u8>,
    plain: Option<Vec<u8>>,
}

/// The cases of a file. The line that ends one is `PT = …` or `FAIL`, and the
/// second names nothing, so the file is read a paragraph at a time.
fn cases(text: &str) -> Vec<Case> {
    let mut out = Vec::new();
    for paragraph in text.split("\n\n").filter(|one| one.contains("Count = ")) {
        let paragraph = &paragraph[paragraph.find("Count = ").expect("there")..];
        let mut case = Case::default();
        for (name, value) in assignments(paragraph) {
            match name {
                "Key" => case.key = unhex(value),
                "IV" => case.iv = unhex(value),
                "CT" => case.sealed = unhex(value),
                "AAD" => case.data = unhex(value),
                "Tag" => case.tag = unhex(value),
                "PT" => case.plain = Some(unhex(value)),
                _ => {}
            }
        }
        let fails = paragraph.lines().any(|line| line == "FAIL");
        assert_eq!(fails, case.plain.is_none(), "one or the other");
        out.push(case);
    }
    out
}

fn tag(bytes: &[u8]) -> [u8; TAG_BYTES] {
    bytes.try_into().expect("sixteen bytes")
}

/// NIST's vectors: every combination of lengths its files have, with a key of
/// each size, opened, and sealed again to the same bytes and the same tag.
#[test]
fn nist_gcm_vectors_pass() {
    for (text, key_bytes) in [(NIST_128, 16), (NIST_256, 32)] {
        let cases = cases(text);
        let held = text
            .lines()
            .filter(|line| line.starts_with("Count"))
            .count();
        assert_eq!((cases.len(), held), (150, 150), "every case is read");
        let (mut opened, mut refused) = (0, 0);
        for (at, case) in cases.iter().enumerate() {
            assert_eq!(case.key.len(), key_bytes);
            let gcm = AesGcm::new(&case.key).expect("a key");
            let result = gcm.open(&case.iv, &case.data, &case.sealed, &tag(&case.tag));
            match &case.plain {
                Some(plain) => {
                    assert_eq!(result.as_ref(), Ok(plain), "{key_bytes}-byte key, #{at}");
                    let sealed = gcm.seal(&case.iv, &case.data, plain).expect("sealed");
                    assert_eq!(sealed, (case.sealed.clone(), tag(&case.tag)), "#{at}");
                    opened += 1;
                }
                None => {
                    assert_eq!(result, Err(GcmRefusal::TagMismatch), "#{at}");
                    refused += 1;
                }
            }
        }
        println!("RAN AES-GCM with a {key_bytes}-byte key: {opened} opened, {refused} refused");
        assert_eq!((opened, refused), (75, 75));
    }
}

#[test]
fn wycheproof_aes_gcm_vectors_pass() {
    let selection = Selection::read(include_bytes!("data/wycheproof/aes_gcm.selection.json"));
    let mut tally = Tally::default();
    for group in selection.groups() {
        assert_eq!(group.field("tagSize").number(), 128);
        for case in Selection::cases(group) {
            let what = format!("#{} {:?} {}", case.id, case.flags, case.comment);
            let gcm = AesGcm::new(&case.octets("key")).expect("a key");
            let (iv, data) = (case.octets("iv"), case.octets("aad"));
            let (plain, sealed) = (case.octets("msg"), case.octets("ct"));
            let tag = tag(&case.octets("tag"));
            let opened = gcm.open(&iv, &data, &sealed, &tag);
            match case.result {
                "valid" => {
                    assert_eq!(opened.as_ref(), Ok(&plain), "{what}");
                    let again = gcm.seal(&iv, &data, &plain).expect("sealed");
                    assert_eq!(again, (sealed, tag), "{what}");
                }
                _ if iv.is_empty() => {
                    assert_eq!(opened, Err(GcmRefusal::NoNonce), "{what}");
                    assert_eq!(
                        gcm.seal(&iv, &data, &plain),
                        Err(GcmRefusal::NoNonce),
                        "{what}"
                    );
                }
                _ => assert_eq!(opened, Err(GcmRefusal::TagMismatch), "{what}"),
            }
            tally.count(&case);
        }
    }
    println!("RAN Wycheproof, AES-GCM: {tally:?}");
    assert_eq!(tally.flags.len(), 8, "every flag the file has");
    assert_eq!(tally.results.get("valid"), Some(&36));
    assert_eq!(tally.results.get("invalid"), Some(&10));
}

/// Every bit of a sealed message is held by its tag: of the nonce, of the data
/// left in clear, of the ciphertext and of the tag, and the length of each,
/// though a byte only moves from the data to the ciphertext.
#[test]
fn a_change_anywhere_is_found() {
    let gcm = AesGcm::new(&[0x42; 32]).expect("a key");
    let (nonce, data, plain) = (
        [7u8; 12],
        *b"in clear",
        *b"a message of two blocks and more",
    );
    let (sealed, tag) = gcm.seal(&nonce, &data, &plain).expect("sealed");
    assert_eq!(gcm.open(&nonce, &data, &sealed, &tag), Ok(plain.to_vec()));

    let parts = [&nonce[..], &data[..], &sealed[..], &tag[..]];
    for part in 0..parts.len() {
        for bit in 0..parts[part].len() * 8 {
            let mut changed = parts.map(<[u8]>::to_vec);
            changed[part][bit / 8] ^= 1 << (bit % 8);
            let [nonce, data, sealed, tag] = changed;
            let tag = <[u8; 16]>::try_from(tag).expect("sixteen");
            assert_eq!(
                gcm.open(&nonce, &data, &sealed, &tag),
                Err(GcmRefusal::TagMismatch),
                "part {part}, bit {bit}"
            );
        }
    }
    let shorter = &sealed[..sealed.len() - 1];
    let moved = [&data[..], &sealed[..1]].concat();
    for (data, sealed) in [(&data[..], shorter), (&moved, &sealed[1..]), (&data, &[])] {
        assert_eq!(
            gcm.open(&nonce, data, sealed, &tag),
            Err(GcmRefusal::TagMismatch)
        );
    }
    let other = AesGcm::new(&[0x43; 32]).expect("a key");
    assert_eq!(
        other.open(&nonce, &data, &sealed, &tag),
        Err(GcmRefusal::TagMismatch),
        "another key"
    );
}

/// PDF has no AES-192, and no other length is a key.
#[test]
fn a_key_of_another_length_is_none() {
    for length in [0, 15, 17, 24, 31, 33, 64] {
        assert!(AesGcm::new(&vec![1; length]).is_none(), "{length}");
    }
}
