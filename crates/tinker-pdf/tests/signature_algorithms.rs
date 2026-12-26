//! Signature algorithms the fetched corpora have no document of, each taken
//! from the `/ByteRange` to an anchored chain.
//!
//! # Which link is held by what
//!
//! **The arithmetic** is `tinker-pdf-crypto`'s, held there to published
//! vectors. **The CMS, the certificates and the signature values are
//! OpenSSL's**, made once by `signature_support/algorithms/make.py` over the
//! bytes `signed_support` lays out, and committed; so what a signer names its
//! algorithm by, what its key's parameters are and which octets were signed are
//! a second implementation's reading of the same documents. **The document
//! round them is this repository's on both sides**, which `ecdsa_verdict.rs`
//! says what is worth.
//!
//! A verdict that accepts is half of each test. The other half is that nothing
//! spoiled is accepted: a changed byte of the document, a changed bit of the
//! signature, and a chain to a root nobody trusts.

mod signed_support;
mod written_support;

use signed_support::{
    certificate_named, covered, key_info, positive, replaced, sequence, signed, tlv, verdict_of, AT,
};
use tinker_pdf::{
    Chain, CmsState, Coverage, Document, DocumentDigest, SignatureCheck, TrustAnchors, Unchecked,
    Weakness,
};

/// A signature OpenSSL made and the root its chain ends at.
struct Made {
    cms: &'static [u8],
    root: &'static [u8],
}

/// `algorithms/<name>.cms` and `algorithms/<name>-root.der`.
macro_rules! made {
    ($name:literal) => {
        Made {
            cms: include_bytes!(concat!("signature_support/algorithms/", $name, ".cms")),
            root: include_bytes!(concat!("signature_support/algorithms/", $name, "-root.der")),
        }
    };
}

/// Writes the bytes every signature here is over, for the script that has
/// OpenSSL sign them.
#[test]
#[ignore = "writes the bytes to sign into $SIGNED_BYTES; run it to make new signatures"]
fn write_what_is_signed() {
    let path = std::env::var("SIGNED_BYTES").expect("the file to write");
    std::fs::write(path, covered()).expect("written");
}

/// The four questions answered as a caller hopes, with `weaknesses` said and
/// no others; and then the same document spoiled three ways, none of which is
/// trusted.
fn verifies(what: &str, made: &Made, weaknesses: &[Weakness]) {
    let pdf = signed(made.cms);
    written_support::authored(what, &pdf);
    let verdict = verdict_of(&pdf, &[made.root]);
    assert_eq!(verdict.coverage, Coverage::WholeFile, "{what}");
    assert_eq!(verdict.cms, CmsState::Read { signers: 1 }, "{what}");
    assert_eq!(verdict.document_digest, DocumentDigest::Matches, "{what}");
    assert_eq!(verdict.signature, SignatureCheck::Verified, "{what}");
    assert!(
        matches!(verdict.chain, Chain::AnchoredTo { links: 0, .. }),
        "{what}: {:?}",
        verdict.chain
    );
    assert_eq!(verdict.weaknesses, weaknesses, "{what}");
    assert!(verdict.is_trusted(), "{what}: {verdict:?}");

    // A byte of the page's content: the document is another one, and the
    // signature is still the signer's over what they signed.
    let mut changed = pdf.clone();
    let at = find(&changed, b"0.2 0.6 0.3 rg");
    changed[at + 2] = b'9';
    let verdict = verdict_of(&changed, &[made.root]);
    assert_eq!(verdict.document_digest, DocumentDigest::Differs, "{what}");
    assert_eq!(verdict.signature, SignatureCheck::Verified, "{what}");
    assert!(!verdict.is_trusted(), "{what}, changed");

    // The last bit of the signature value, which is the last octet of a CMS
    // whose signer has no unsigned attributes.
    let mut forged = made.cms.to_vec();
    if let Some(last) = forged.last_mut() {
        *last ^= 0x01;
    }
    let verdict = verdict_of(&signed(&forged), &[made.root]);
    assert_eq!(verdict.document_digest, DocumentDigest::Matches, "{what}");
    assert_eq!(verdict.signature, SignatureCheck::Failed, "{what}, forged");
    assert!(!verdict.is_trusted());

    // Nobody trusted, and then somebody else.
    let verdict = verdict_of(&pdf, &[]);
    assert_eq!(verdict.chain, Chain::NoAnchors, "{what}");
    let stranger: &[u8] = include_bytes!("signature_support/visible-signer.der");
    let verdict = verdict_of(&pdf, &[stranger]);
    assert!(
        matches!(verdict.chain, Chain::SelfSigned { .. }),
        "{what}: {:?}",
        verdict.chain
    );
    assert!(!verdict.is_trusted());
}

fn find(haystack: &[u8], needle: &[u8]) -> usize {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
        .expect("the bytes are there")
}

// ---- RSA wider than 4 096 bits ----------------------------------------------

const RSA_16384: Made = made!("rsa-16384");

/// SG-04.5 on a whole document: the signer's modulus has 16 384 bits, and the
/// root that issued its certificate 8 192.
#[test]
fn a_document_signed_by_a_16384_bit_rsa_key_verifies() {
    verifies("rsa-16384", &RSA_16384, &[]);
    let certificate = certificate_named(RSA_16384.cms, "Signer");
    let info = key_info(&certificate);
    assert!(info.len() > 2048, "{} octets of key", info.len());
}

/// An `rsaEncryption` key with a modulus of `octets` octets, every bit set.
fn rsa_key_of(octets: usize) -> Vec<u8> {
    let algorithm = tlv(
        0x30,
        &[
            0x06, 0x09, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01, 0x05, 0x00,
        ],
    );
    let key = sequence(&[
        &positive(&vec![0xff; octets]),
        &positive(&[0x01, 0x00, 0x01]),
    ]);
    let mut bits = vec![0u8];
    bits.extend_from_slice(&key);
    sequence(&[&algorithm, &tlv(0x03, &bits)])
}

/// A key past the limit is not an RSA key that failed to verify, nor a key
/// that is not RSA: the verdict says how wide this build goes, and nothing was
/// computed with it. As an issuer's it ends the path.
#[test]
fn a_modulus_past_the_limit_is_named_and_never_used() {
    let certificate = certificate_named(RSA_16384.cms, "Signer");
    let wide = |octets| {
        let (other, count) = replaced(&certificate, &key_info(&certificate), &rsa_key_of(octets));
        assert_eq!(count, 1);
        let (cms, count) = replaced(RSA_16384.cms, &certificate, &other);
        assert_eq!(count, 1);
        verdict_of(&signed(&cms), &[RSA_16384.root])
    };
    let verdict = wide(2049);
    assert_eq!(verdict.document_digest, DocumentDigest::Matches);
    match &verdict.signature {
        SignatureCheck::NotChecked(Unchecked::UnsupportedKey(why)) => {
            assert!(why.contains("wider than the 16384 bits"), "{why}");
        }
        other => panic!("{other:?}"),
    }
    assert!(!verdict.is_trusted());
    // One octet less is a key, and the signature is not its.
    assert_eq!(wide(2048).signature, SignatureCheck::Failed);

    let (root, count) = replaced(RSA_16384.root, &key_info(RSA_16384.root), &rsa_key_of(2049));
    assert_eq!(count, 1);
    let verdict = verdict_of(&signed(RSA_16384.cms), &[&root]);
    assert!(
        matches!(verdict.chain, Chain::Broken { .. }),
        "{:?}",
        verdict.chain
    );
    assert_eq!(verdict.signature, SignatureCheck::Verified);
    assert!(!verdict.is_trusted());
}

/// The instant the verdicts are asked at is one every certificate is valid at,
/// so none of them is judged on a window by accident.
#[test]
fn every_certificate_is_valid_when_it_is_asked() {
    for made in [&RSA_16384] {
        let document = Document::open(signed(made.cms)).expect("opens");
        let mut anchors = TrustAnchors::new();
        anchors.add(made.root.to_vec()).expect("parses");
        for (at, outside) in [(AT, false), (0, true)] {
            let verdicts = document.verify_signatures(&anchors, Some(at));
            let said = verdicts[0]
                .weaknesses
                .iter()
                .any(|weakness| matches!(weakness, Weakness::OutsideValidity { .. }));
            assert_eq!(said, outside, "at {at}");
        }
    }
}
