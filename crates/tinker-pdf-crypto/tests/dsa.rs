//! DSA verification (SG-04.4) held to NIST's SigVer file, and what a key's
//! numbers must be before one is used.
//!
//! `tests/data/cavp/dsa_sigver.rsp` says in its header what it is of and what
//! was left out. Wycheproof's vectors, whose signatures are DER, are run where
//! that is read, in `tinker-pdf-pki/tests/wycheproof.rs`.

mod vectors;

use tinker_pdf_crypto::dsa::{DsaPublicKey, DsaRefusal, MAX_DSA_PRIME_BITS};
use tinker_pdf_crypto::DigestAlgorithm;
use vectors::{assignments, unhex};

const SIGVER: &str = include_str!("data/cavp/dsa_sigver.rsp");

/// A group of the file: `[mod = L=1024, N=160, SHA-1]` and its P, Q and G.
#[derive(Clone, Default)]
struct Group {
    bits: usize,
    order: usize,
    digest: Option<DigestAlgorithm>,
    p: Vec<u8>,
    q: Vec<u8>,
    g: Vec<u8>,
}

/// One signature of it.
#[derive(Clone, Default)]
struct Case {
    group: Group,
    message: Vec<u8>,
    y: Vec<u8>,
    r: Vec<u8>,
    s: Vec<u8>,
    result: String,
}

fn digest_named(name: &str) -> DigestAlgorithm {
    match name {
        "SHA-1" => DigestAlgorithm::Sha1,
        "SHA-224" => DigestAlgorithm::Sha224,
        "SHA-256" => DigestAlgorithm::Sha256,
        "SHA-384" => DigestAlgorithm::Sha384,
        "SHA-512" => DigestAlgorithm::Sha512,
        other => panic!("no digest {other}"),
    }
}

fn cases() -> Vec<Case> {
    let mut out = Vec::new();
    let mut case = Case::default();
    for (name, value) in assignments(SIGVER) {
        match name {
            "[]" => {
                // mod = L=2048, N=224, SHA-512
                let mut parts = value.trim_start_matches("mod = ").split(", ");
                let bits = parts.next().and_then(|part| part.strip_prefix("L="));
                let order = parts.next().and_then(|part| part.strip_prefix("N="));
                case.group = Group {
                    bits: bits.expect("L").parse().expect("a number"),
                    order: order.expect("N").parse().expect("a number"),
                    digest: parts.next().map(digest_named),
                    ..Group::default()
                };
            }
            "P" => case.group.p = unhex(value),
            "Q" => case.group.q = unhex(value),
            "G" => case.group.g = unhex(value),
            "Msg" => case.message = unhex(value),
            "Y" => case.y = unhex(value),
            "R" => case.r = unhex(value),
            "S" => case.s = unhex(value),
            "Result" => {
                case.result = value.to_string();
                out.push(case.clone());
            }
            _ => {}
        }
    }
    out
}

/// CAVP's verification vectors: every pair of sizes FIPS 186-4 §4.2 lists,
/// with SHA-1 and the SHA-2 of the FIPS 180-3 the file was made under, so a
/// digest shorter than `q`, as long, and longer.
#[test]
fn cavp_sigver_vectors_pass() {
    let cases = cases();
    let held = SIGVER
        .lines()
        .filter(|line| line.starts_with("Result = "))
        .count();
    assert_eq!((cases.len(), held), (100, 100), "every case is read");

    let (mut valid, mut changed_key, mut changed) = (0, 0, 0);
    for (at, case) in cases.iter().enumerate() {
        let what = format!("#{at}, {} bits, {}", case.group.bits, case.result);
        let digest = case.group.digest.expect("the group names one");
        let key = DsaPublicKey::new(&case.group.p, &case.group.q, &case.group.g, &case.y);
        // A `Y` that was changed is, but for one chance in millions, no longer
        // in the group, and is refused before a signature is looked at.
        if case.result.starts_with("F (2") {
            assert_eq!(key.err(), Some(DsaRefusal::KeyUnusable), "{what}");
            changed_key += 1;
            continue;
        }
        let key = key.unwrap_or_else(|refusal| panic!("{what}: {refusal:?}"));
        assert_eq!(
            (key.prime_bits(), key.order_bits()),
            (case.group.bits, case.group.order),
            "{what}"
        );
        let verified = key.verify_message(digest, &case.message, &case.r, &case.s);
        if case.result.starts_with('P') {
            assert_eq!(verified, Ok(()), "{what}");
            valid += 1;
        } else {
            assert!(verified.is_err(), "{what}");
            changed += 1;
        }
    }
    println!("RAN DSA SigVer: {valid} valid, {changed_key} changed keys, {changed} others");
    assert_eq!((valid, changed_key, changed), (20, 20, 60));
}

/// The first group of 1024 and 160 bits, whose numbers the tests below spoil.
fn first() -> Case {
    cases().swap_remove(0)
}

/// `value + add`, as an octet string of the same width.
fn plus(value: &[u8], add: u8) -> Vec<u8> {
    let mut out = value.to_vec();
    let mut carry = u16::from(add);
    for octet in out.iter_mut().rev() {
        let sum = u16::from(*octet) + carry;
        *octet = sum as u8;
        carry = sum >> 8;
    }
    assert_eq!(carry, 0, "it still fits");
    out
}

/// `value - 1`, for a value whose last octet is not zero.
fn less_one(value: &[u8]) -> Vec<u8> {
    let mut out = value.to_vec();
    let last = out.last_mut().expect("not empty");
    *last = last.checked_sub(1).expect("no borrow");
    out
}

/// A group is its owner's choice, so what is wrong with one is found when the
/// key is made. Under each generator here but the last, and under a key of 1,
/// anybody could write a signature that verifies.
#[test]
fn a_group_that_is_not_one_is_refused_by_name() {
    let Case { group, y, .. } = first();
    let refused = |p: &[u8], q: &[u8], g: &[u8], y: &[u8]| DsaPublicKey::new(p, q, g, y).err();
    let Group { p, q, g, .. } = &group;
    assert_eq!(refused(p, q, g, &y), None, "the group as it is");

    // p: even, short, or wider than is read.
    assert_eq!(
        refused(&less_one(p), q, g, &y),
        Some(DsaRefusal::PrimeUnusable)
    );
    assert_eq!(refused(&p[..63], q, g, &y), Some(DsaRefusal::PrimeUnusable));
    assert_eq!(refused(&[], q, g, &y), Some(DsaRefusal::PrimeUnusable));
    let mut wide = vec![0xff; MAX_DSA_PRIME_BITS / 8 + 1];
    assert_eq!(refused(&wide, q, g, &y), Some(DsaRefusal::PrimeTooWide));
    wide[0] = 1;
    assert_eq!(
        refused(&wide, q, g, &y),
        Some(DsaRefusal::PrimeTooWide),
        "one bit too many"
    );

    // q: even, of a width no edition has, or no divisor of p - 1.
    for (order, what) in [
        (less_one(q), "even"),
        (q[1..].to_vec(), "152 bits"),
        ([&[1], &q[..]].concat(), "161 bits"),
        (vec![0xff; 33], "264 bits"),
        (plus(q, 2), "the next odd number"),
        (Vec::new(), "none"),
    ] {
        assert_eq!(
            refused(p, &order, g, &y),
            Some(DsaRefusal::SubgroupUnusable),
            "{what}"
        );
    }

    // g and y: 0, 1, p - 1, whose order is 2, p, and a number of the group
    // that is not in the subgroup.
    for (value, what) in [
        (Vec::new(), "0"),
        (vec![1], "1"),
        (less_one(p), "p - 1"),
        (p.clone(), "p"),
        (plus(p, 2), "p + 2"),
        (plus(g, 1), "outside the subgroup"),
        (
            vec![0xff; MAX_DSA_PRIME_BITS / 8 + 1],
            "wider than p may be",
        ),
    ] {
        assert_eq!(
            refused(p, q, &value, &y),
            Some(DsaRefusal::GeneratorUnusable),
            "g = {what}"
        );
        assert_eq!(
            refused(p, q, g, &value),
            Some(DsaRefusal::KeyUnusable),
            "y = {what}"
        );
    }

    // Leading zeros are no part of a number.
    let padded = |value: &[u8]| [&[0; 700], value].concat();
    assert_eq!(
        refused(&padded(p), &padded(q), &padded(g), &padded(&y)),
        None
    );
}

/// FIPS 186-4 §4.7 step 1, and a digest that is not one.
#[test]
fn a_signature_out_of_range_is_refused_before_any_arithmetic() {
    let Case {
        group,
        message,
        y,
        r,
        s,
        result,
    } = first();
    assert!(result.starts_with('P'));
    let key = DsaPublicKey::new(&group.p, &group.q, &group.g, &y).expect("a key");
    let digest = DigestAlgorithm::Sha1.digest(&message);
    assert_eq!(key.verify(digest.as_bytes(), &r, &s), Ok(()));
    for (value, what) in [
        (Vec::new(), "0"),
        (vec![0; 40], "0, and long"),
        (group.q.clone(), "q"),
        (plus(&group.q, 1), "q + 1"),
        (vec![0xff; 33], "wider than q may be"),
    ] {
        let refused = Err(DsaRefusal::ScalarOutOfRange);
        assert_eq!(key.verify(digest.as_bytes(), &value, &s), refused, "{what}");
        assert_eq!(key.verify(digest.as_bytes(), &r, &value), refused, "{what}");
    }
    assert_eq!(key.verify(&[], &r, &s), Err(DsaRefusal::DigestEmpty));
    assert_eq!(
        key.verify(digest.as_bytes(), &s, &r),
        Err(DsaRefusal::SignatureMismatch),
        "the two swapped"
    );
}

/// A digest longer than `q` counts by its first bits alone, and one shorter
/// than `q` by all it has.
#[test]
fn a_digest_is_cut_to_the_width_of_q() {
    let case = cases()
        .into_iter()
        .find(|case| {
            case.group.q.len() == 20
                && case.group.digest == Some(DigestAlgorithm::Sha256)
                && case.result.starts_with('P')
        })
        .expect("there is one");
    let Group { p, q, g, .. } = &case.group;
    let key = DsaPublicKey::new(p, q, g, &case.y).expect("a key");
    let digest = DigestAlgorithm::Sha256.digest(&case.message);
    let digest = digest.as_bytes();
    assert_eq!(key.verify(digest, &case.r, &case.s), Ok(()));
    assert_eq!(key.verify(&digest[..20], &case.r, &case.s), Ok(()));
    let mut other = digest.to_vec();
    other[20..].fill(0);
    assert_eq!(key.verify(&other, &case.r, &case.s), Ok(()));
    assert_eq!(
        key.verify(&digest[..19], &case.r, &case.s),
        Err(DsaRefusal::SignatureMismatch)
    );
}
