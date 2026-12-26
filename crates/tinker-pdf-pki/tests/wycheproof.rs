//! Signature values as certificates and CMS carry them, held to Wycheproof's
//! vectors: the DER this crate reads and the arithmetic of
//! `tinker-pdf-crypto`, together, since most of what the files try on a
//! verifier is a signature encoded otherwise than DER encodes it.
//!
//! The vectors are the crypto crate's
//! (`crates/tinker-pdf-crypto/tests/data/wycheproof/`, THIRDPARTY.md):
//! selections that keep some of every kind of trap a file sets.

#[path = "../../tinker-pdf-crypto/tests/vectors/mod.rs"]
mod vectors;

use tinker_pdf_crypto::{Curve, DigestAlgorithm, EcPublicKey};
use tinker_pdf_pki::cms::ecdsa_signature_value;
use vectors::{unhex, Case, Selection, Tally};

macro_rules! selection {
    ($name:literal) => {
        Selection::read(include_bytes!(concat!(
            "../../tinker-pdf-crypto/tests/data/wycheproof/",
            $name,
            ".selection.json"
        )))
    };
}

/// Holds a case to the file's word for it.
fn assert_case(what: &str, case: &Case<'_>, verified: bool) {
    assert_eq!(
        verified,
        case.result == "valid",
        "{what} #{} {:?} {}",
        case.id,
        case.flags,
        case.comment
    );
}

/// Runs an ECDSA selection: each key as SEC 1 encodes it uncompressed, each
/// signature as RFC 3279 §2.2.3's `SEQUENCE`.
fn run_ecdsa(selection: &Selection, curve: Curve, named: &str, digest: DigestAlgorithm) -> Tally {
    let mut tally = Tally::default();
    for group in selection.groups() {
        let key = group.field("publicKey");
        assert_eq!(key.field("curve").text(), named);
        let point = unhex(key.field("uncompressed").text());
        let (form, coordinates) = point.split_first().expect("a point");
        assert_eq!(*form, 0x04);
        let (x, y) = coordinates.split_at(coordinates.len() / 2);
        let key = EcPublicKey::new(curve, x, y).expect("a point on its curve");
        for case in Selection::cases(group) {
            let signature = case.octets("sig");
            let verified = ecdsa_signature_value(&signature).is_ok_and(|(r, s)| {
                key.verify_message(digest, &case.octets("msg"), r, s)
                    .is_ok()
            });
            assert_case(named, &case, verified);
            tally.count(&case);
        }
    }
    println!("RAN Wycheproof, ECDSA on {named} with {digest:?}: {tally:?}");
    tally
}

fn counts(tally: &Tally) -> (usize, usize) {
    let of = |result: &str| tally.results.get(result).copied().unwrap_or(0);
    (of("valid"), of("invalid"))
}

/// ECDSA over SHA-3 (RFC 9688 §3.2) and SHAKE256 (RFC 8702 §3.2.2): a digest
/// as long as the curve's order, one longer, which FIPS 186-4 §6.4 has cut to
/// it, and SHAKE256's 64 octets under a 384-bit order.
#[test]
fn ecdsa_over_sha3_and_shake256() {
    for (selection, curve, named, digest, expected) in [
        (
            selection!("ecdsa_secp256r1_sha3_256"),
            Curve::P256,
            "secp256r1",
            DigestAlgorithm::Sha3_256,
            (8, 12),
        ),
        (
            selection!("ecdsa_secp384r1_sha3_384"),
            Curve::P384,
            "secp384r1",
            DigestAlgorithm::Sha3_384,
            (8, 11),
        ),
        (
            selection!("ecdsa_secp384r1_sha3_512"),
            Curve::P384,
            "secp384r1",
            DigestAlgorithm::Sha3_512,
            (8, 13),
        ),
        (
            selection!("ecdsa_secp384r1_shake256"),
            Curve::P384,
            "secp384r1",
            DigestAlgorithm::Shake256,
            (8, 13),
        ),
    ] {
        let tally = run_ecdsa(&selection, curve, named, digest);
        assert_eq!(counts(&tally), expected, "{named} with {digest:?}");
    }
}
