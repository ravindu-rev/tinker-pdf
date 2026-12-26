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

use tinker_pdf_crypto::{Curve, DigestAlgorithm, DsaPublicKey, EcPublicKey};
use tinker_pdf_pki::cms::{dsa_signature_value, ecdsa_signature_value};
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

/// ECDSA on the Brainpool curves (SG-04.3), each with the digest as long as its
/// order: points whose sum is a doubling, scalars at the edges of their range,
/// and every way of writing a signature that DER does not have.
#[test]
fn ecdsa_on_the_brainpool_curves() {
    for (selection, curve, named, digest) in [
        (
            selection!("ecdsa_brainpoolP256r1_sha256"),
            Curve::BrainpoolP256r1,
            "brainpoolP256r1",
            DigestAlgorithm::Sha256,
        ),
        (
            selection!("ecdsa_brainpoolP384r1_sha384"),
            Curve::BrainpoolP384r1,
            "brainpoolP384r1",
            DigestAlgorithm::Sha384,
        ),
        (
            selection!("ecdsa_brainpoolP512r1_sha512"),
            Curve::BrainpoolP512r1,
            "brainpoolP512r1",
            DigestAlgorithm::Sha512,
        ),
    ] {
        let tally = run_ecdsa(&selection, curve, named, digest);
        assert_eq!(counts(&tally), (9, 11), "{named}");
    }
}

/// DSA, its signatures as RFC 3279 §2.2.2's `SEQUENCE` and each key with a
/// group of its own: a digest as long as `q`, and one longer that is cut to it.
#[test]
fn dsa() {
    for (selection, bits, digest, expected) in [
        (
            selection!("dsa_2048_224_sha224"),
            2048,
            DigestAlgorithm::Sha224,
            (5, 8),
        ),
        (
            selection!("dsa_2048_224_sha256"),
            2048,
            DigestAlgorithm::Sha256,
            (5, 8),
        ),
        (
            selection!("dsa_3072_256_sha256"),
            3072,
            DigestAlgorithm::Sha256,
            (5, 8),
        ),
    ] {
        let mut tally = Tally::default();
        for group in selection.groups() {
            let key = group.field("publicKey");
            let [p, q, g, y] = ["p", "q", "g", "y"].map(|name| unhex(key.field(name).text()));
            let key = DsaPublicKey::new(&p, &q, &g, &y).expect("a key in its group");
            assert_eq!(key.prime_bits(), bits);
            for case in Selection::cases(group) {
                let signature = case.octets("sig");
                let verified = dsa_signature_value(&signature).is_ok_and(|(r, s)| {
                    key.verify_message(digest, &case.octets("msg"), r, s)
                        .is_ok()
                });
                assert_case("DSA", &case, verified);
                tally.count(&case);
            }
        }
        println!("RAN Wycheproof, DSA of {bits} bits with {digest:?}: {tally:?}");
        assert_eq!(counts(&tally), expected, "{bits} bits with {digest:?}");
    }
}
