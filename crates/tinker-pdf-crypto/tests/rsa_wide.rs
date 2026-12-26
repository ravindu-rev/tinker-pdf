//! RSA public keys wider than 4 096 bits (SG-04.5): signatures verified under
//! moduli of up to 16 384 bits, messages encrypted under them, and what is
//! refused past the limit.
//!
//! What holds them is not this repository's (ruling 13): Wycheproof's
//! RSASSA-PKCS1-v1_5 vectors for an 8 192-bit key, and signatures and
//! ciphertexts OpenSSL made once under keys of 4 097, 8 192 and 16 384 bits
//! (`tests/data/openssl/rsa-wide.txt`), a width no published set reaches.

mod vectors;

use tinker_pdf_crypto::bignum::{Modulus, Uint};
use tinker_pdf_crypto::rsa::{MAX_RSA_BYTES, MAX_RSA_MODULUS_BITS};
use tinker_pdf_crypto::{
    DigestAlgorithm, KeyCheck, PssParameters, RsaPrivateComponents, RsaPrivateKey, RsaPublicKey,
    RsaRefusal,
};
use vectors::{assignments, unhex, Selection, Tally};

/// Every kind of trap Wycheproof's file sets for a verifier of an 8 192-bit
/// key, three of each: paddings and `DigestInfo`s altered in every way it has,
/// digests of another algorithm, signatures that are not reduced, are too long,
/// empty or a PSS signature — and the valid ones, which verify.
///
/// The one result the file leaves open, `acceptable`, is a `DigestInfo`
/// without its `NULL` parameters. RFC 8017 §9.2 note 1 prints it with them and
/// this crate compares the whole encoding, so it is refused.
#[test]
fn wycheproof_signatures_under_an_8192_bit_key() {
    let selection = Selection::read(include_bytes!(
        "data/wycheproof/rsa_signature_8192_sha256.selection.json"
    ));
    let mut tally = Tally::default();
    for group in selection.groups() {
        assert_eq!(group.field("sha").text(), "SHA-256");
        let numbers = group.field("publicKey");
        let key = RsaPublicKey::new(
            &unhex(numbers.field("modulus").text()),
            &unhex(numbers.field("publicExponent").text()),
        )
        .expect("an 8 192-bit key is one to verify with");
        assert_eq!(key.modulus_bits(), 8192);
        for case in Selection::cases(group) {
            let verdict = key.verify_pkcs1_v15_message(
                DigestAlgorithm::Sha256,
                &case.octets("msg"),
                &case.octets("sig"),
            );
            assert_eq!(
                verdict.is_ok(),
                case.result == "valid",
                "#{} {:?} {}: {verdict:?}",
                case.id,
                case.flags,
                case.comment
            );
            tally.count(&case);
        }
    }
    println!("RAN Wycheproof, RSA-8192 with SHA-256: {tally:?}");
    let counted = |result: &str| tally.results.get(result).copied();
    assert_eq!(counted("valid"), Some(3));
    assert_eq!(counted("acceptable"), Some(1));
    assert_eq!(counted("invalid"), Some(27));
    assert_eq!(tally.flags.len(), 11, "every flag the file has");
}

/// One key of `rsa-wide.txt`, with what OpenSSL made under it.
struct WideKey {
    bits: usize,
    modulus: Vec<u8>,
    exponent: Vec<u8>,
    signatures: Vec<Signature>,
    /// `M`, `PS` and `C`: a message, the padding it was encrypted with, and
    /// what came of it.
    encryption: [Vec<u8>; 3],
}

struct Signature {
    scheme: String,
    hash: DigestAlgorithm,
    salt_length: usize,
    value: Vec<u8>,
}

/// The message every signature of the file is over, and its keys.
fn openssl_keys() -> (Vec<u8>, Vec<WideKey>) {
    let mut message = Vec::new();
    let mut keys: Vec<WideKey> = Vec::new();
    let mut scheme = String::new();
    let mut hash = DigestAlgorithm::Sha256;
    let mut salt_length = 0;
    for (name, value) in assignments(include_str!("data/openssl/rsa-wide.txt")) {
        if name == "Msg" {
            message = unhex(value);
            continue;
        }
        if name == "[]" {
            keys.push(WideKey {
                bits: value
                    .strip_prefix("mod = ")
                    .and_then(|bits| bits.parse().ok())
                    .expect("a modulus size"),
                modulus: Vec::new(),
                exponent: Vec::new(),
                signatures: Vec::new(),
                encryption: Default::default(),
            });
            continue;
        }
        let key = keys.last_mut().expect("a key precedes everything else");
        match name {
            "n" => key.modulus = unhex(value),
            "e" => key.exponent = unhex(value),
            "Scheme" => scheme = value.to_string(),
            "Hash" => {
                hash = match value {
                    "SHA256" => DigestAlgorithm::Sha256,
                    "SHA384" => DigestAlgorithm::Sha384,
                    "SHA512" => DigestAlgorithm::Sha512,
                    other => panic!("a hash the file was not expected to name: {other}"),
                }
            }
            "SaltLength" => salt_length = value.parse().expect("a salt length"),
            "S" => key.signatures.push(Signature {
                scheme: scheme.clone(),
                hash,
                salt_length,
                value: unhex(value),
            }),
            "M" => key.encryption[0] = unhex(value),
            "PS" => key.encryption[1] = unhex(value),
            "C" => key.encryption[2] = unhex(value),
            other => panic!("a field this reader does not know: {other}"),
        }
    }
    (message, keys)
}

fn verify(
    key: &RsaPublicKey,
    signature: &Signature,
    message: &[u8],
    value: &[u8],
) -> Result<(), RsaRefusal> {
    match signature.scheme.as_str() {
        "PKCS1" => key.verify_pkcs1_v15_message(signature.hash, message, value),
        "PSS" => key.verify_pss_message(
            PssParameters {
                hash: signature.hash,
                mask_hash: signature.hash,
                salt_length: signature.salt_length,
            },
            message,
            value,
        ),
        other => panic!("a scheme the file was not expected to name: {other}"),
    }
}

/// SG-04.5's exit: signatures by keys of 4 097, 8 192 and 16 384 bits verify,
/// under both schemes, and one changed bit of the message, of the signature's
/// first octet or of its last is refused.
///
/// 4 097 bits is where a key stops fitting the narrow width, and its PSS
/// encoding is an octet shorter than the signature, so that the octet in front
/// has to be zero.
#[test]
fn signatures_up_to_the_widest_key_verify() {
    let (message, keys) = openssl_keys();
    let mut verified = Vec::new();
    for wide in &keys {
        let key = RsaPublicKey::new(&wide.modulus, &wide.exponent).expect("a key to verify with");
        assert_eq!(key.modulus_bits(), wide.bits);
        for signature in &wide.signatures {
            let what = format!(
                "{} with {:?} under {} bits",
                signature.scheme, signature.hash, wide.bits
            );
            assert_eq!(
                verify(&key, signature, &message, &signature.value),
                Ok(()),
                "{what}"
            );
            assert!(
                verify(&key, signature, b"another message", &signature.value).is_err(),
                "{what}, over another message"
            );
            for at in [0, signature.value.len() - 1] {
                let mut spoiled = signature.value.clone();
                spoiled[at] ^= 0x01;
                assert!(
                    verify(&key, signature, &message, &spoiled).is_err(),
                    "{what}, a bit of octet {at} changed"
                );
            }
            let mut short = signature.value.clone();
            short.pop();
            assert_eq!(
                verify(&key, signature, &message, &short),
                Err(RsaRefusal::SignatureLength {
                    expected: wide.bits.div_ceil(8),
                    found: wide.bits.div_ceil(8) - 1,
                }),
                "{what}, an octet short"
            );
            verified.push((wide.bits, signature.scheme.clone()));
        }
        // `s = n` is no signature, whatever it raises to.
        let first = wide.signatures.first().expect("a signature a key");
        assert_eq!(
            verify(&key, first, &message, &wide.modulus),
            Err(RsaRefusal::SignatureOutOfRange)
        );
    }
    println!("RAN OpenSSL's signatures: {verified:?}");
    let expected = [
        (4097, "PKCS1"),
        (4097, "PSS"),
        (8192, "PSS"),
        (16384, "PKCS1"),
        (16384, "PKCS1"),
        (16384, "PSS"),
        (16384, "PSS"),
    ];
    assert_eq!(
        verified,
        expected.map(|(bits, scheme)| (bits, scheme.to_string()))
    );
}

/// A message encrypted under a wide key, with the padding OpenSSL encrypted it
/// with, is OpenSSL's ciphertext octet for octet: what sealing a document's
/// key to a recipient whose certificate has one takes.
#[test]
fn a_message_is_encrypted_under_a_wide_key() {
    let (_, keys) = openssl_keys();
    assert_eq!(keys.len(), 3);
    for wide in &keys {
        let key = RsaPublicKey::new(&wide.modulus, &wide.exponent).expect("a key to encrypt to");
        let [message, padding, ciphertext] = &wide.encryption;
        assert_eq!(
            key.pkcs1_v15_padding_len(message.len()),
            Some(padding.len()),
            "{} bits",
            wide.bits
        );
        assert_eq!(
            key.encrypt_pkcs1_v15(message, padding).as_ref(),
            Ok(ciphertext),
            "{} bits",
            wide.bits
        );
    }
}

/// An odd number of `bits` bits.
fn odd_of(bits: usize) -> Vec<u8> {
    let mut octets = vec![0xffu8; bits.div_ceil(8)];
    octets[0] = 0xff >> (octets.len() * 8 - bits);
    octets
}

/// **The ledger's firing test** for `MAX_RSA_MODULUS_BITS`: a modulus one bit
/// past it is `ModulusTooWide`, and so is one a mebibyte long. The refusal is
/// told from the octets, before anything is computed: such a modulus is even
/// here, and its exponent unusable, and neither is what is said of it.
///
/// Zeros in front of an integer are no part of its width, and a modulus of
/// exactly the limit is a key.
#[test]
fn a_modulus_past_the_widest_is_refused_before_any_arithmetic() {
    let widest = odd_of(MAX_RSA_MODULUS_BITS);
    assert_eq!(widest.len(), MAX_RSA_BYTES);
    let key = RsaPublicKey::new(&widest, &[3]).expect("the widest modulus there is");
    assert_eq!(key.modulus_bits(), MAX_RSA_MODULUS_BITS);
    let mut padded = vec![0u8; 5];
    padded.extend_from_slice(&widest);
    assert!(RsaPublicKey::new(&padded, &[3]).is_ok());

    for bits in [MAX_RSA_MODULUS_BITS + 1, MAX_RSA_MODULUS_BITS + 8, 1 << 23] {
        let mut wider = odd_of(bits);
        if let Some(last) = wider.last_mut() {
            *last = 0xfe;
        }
        assert_eq!(
            RsaPublicKey::new(&wider, &[1]).err(),
            Some(RsaRefusal::ModulusTooWide),
            "{bits} bits"
        );
    }
}

/// What an exponent may be grows with neither the modulus nor the document:
/// past 4 096 bits of modulus it has at most 256, and beside any other what
/// 4 096 bits hold.
#[test]
fn an_exponent_wider_than_its_modulus_is_taken_with_is_refused() {
    let refused = Some(RsaRefusal::ExponentTooWide);
    for (modulus_bits, widest) in [(4097, 256), (MAX_RSA_MODULUS_BITS, 256), (4096, 4096)] {
        let modulus = odd_of(modulus_bits);
        assert!(
            RsaPublicKey::new(&modulus, &odd_of(widest)).is_ok(),
            "{widest} bits beside {modulus_bits}"
        );
        let mut padded = vec![0u8; 3];
        padded.extend_from_slice(&odd_of(widest));
        assert!(RsaPublicKey::new(&modulus, &padded).is_ok());
        assert_eq!(
            RsaPublicKey::new(&modulus, &odd_of(widest + 1)).err(),
            refused,
            "{} bits beside {modulus_bits}",
            widest + 1
        );
    }
    // The other refusals are the narrow keys'.
    let modulus = odd_of(8192);
    assert_eq!(
        RsaPublicKey::new(&modulus, &[1]).err(),
        Some(RsaRefusal::ExponentUnusable)
    );
    let mut even = modulus.clone();
    even[1023] = 0xfe;
    assert_eq!(
        RsaPublicKey::new(&even, &[3]).err(),
        Some(RsaRefusal::ModulusUnusable)
    );
}

/// The widest exponent beside the widest modulus computes what RSA says, by a
/// number theory that needs no private key: where every `p - 1` of the primes
/// that make `n` divides `L`, `x^(L + 1)` is `x` modulo `n` for every `x`
/// (Fermat, and the Chinese remainder theorem), so under `e = L + 1` a
/// signature's own encoding is the signature.
///
/// `L` is a number of many small factors, 256 bits long, and `n` a product of
/// primes one past its divisors.
#[test]
fn the_widest_exponent_beside_the_widest_modulus_is_raised_to() {
    // L = 2^4 · 3^3 · 5^2 · 7^2 · 11 · 13 · ... , each prime after another
    // while there is room.
    let mut l = Uint::<256>::from_u64(1);
    let mut factors = Vec::new();
    let mut multiply = |factor: u64| {
        let mut sum = Uint::<256>::zero();
        for _ in 0..factor {
            sum = sum.add_carry(&l).0;
        }
        if sum.bits() > 256 {
            return false;
        }
        l = sum;
        factors.push(factor);
        true
    };
    for (prime, times) in [(2, 4), (3, 3), (5, 2), (7, 2)] {
        for _ in 0..times {
            assert!(multiply(prime));
        }
    }
    let mut next = 11;
    loop {
        if (2..next)
            .take_while(|d| d * d <= next)
            .all(|d| next % d != 0)
            && !multiply(next)
        {
            break;
        }
        next += 2;
    }
    // Whatever room is left is filled with twos, so that e has 256 bits.
    while multiply(2) {}
    let (e, _) = l.add_carry(&Uint::from_u64(1));
    assert_eq!(e.bits(), 256);

    // Every divisor of L made of at most three of its odd factors, doubled,
    // and one more: the primes among them.
    let odd: Vec<u64> = {
        let mut odd: Vec<u64> = factors.iter().copied().filter(|f| f % 2 == 1).collect();
        odd.dedup();
        odd
    };
    let is_prime = |n: u64| {
        (3..)
            .step_by(2)
            .take_while(|d| d * d <= n)
            .all(|d| n % d != 0)
    };
    let mut primes = Vec::new();
    for (i, a) in odd.iter().enumerate() {
        for (j, b) in odd.iter().enumerate().skip(i + 1) {
            for c in odd.iter().skip(j + 1) {
                for twos in [2, 4, 8, 16] {
                    let candidate = twos * a * b * c + 1;
                    if is_prime(candidate) {
                        primes.push(candidate);
                    }
                }
            }
        }
    }
    primes.sort_unstable();
    primes.dedup();
    let mut n = Uint::<256>::from_u64(1);
    for &prime in primes.iter().rev() {
        let mut product = Uint::<256>::zero();
        for bit in (0..64).rev() {
            product = product.shl_small(1);
            if prime >> bit & 1 == 1 {
                product = product.add_carry(&n).0;
            }
        }
        n = product;
        if n.bits() > MAX_RSA_MODULUS_BITS - 64 {
            break;
        }
    }
    let bits = n.bits();
    assert!(
        bits > 14_000,
        "{bits} bits of modulus, of {} primes",
        primes.len()
    );

    let octets = |value: &Uint<256>, bits: usize| {
        let mut out = vec![0u8; bits.div_ceil(8)];
        assert!(value.to_be_bytes(&mut out));
        out
    };
    let modulus = Modulus::new(n).expect("odd");
    let x = Uint::<256>::from_be_bytes(&odd_of(bits - 1)).expect("fits");
    assert_eq!(modulus.pow(&x, &e), x, "x^(L + 1) is x");

    let key =
        RsaPublicKey::new(&octets(&n, bits), &octets(&e, e.bits())).expect("both within limits");
    let digest = DigestAlgorithm::Sha256.digest(b"tinker-pdf");
    let k = bits.div_ceil(8);
    let mut encoding = vec![0x00, 0x01];
    let tail = [
        DigestAlgorithm::Sha256.digest_info_prefix(),
        digest.as_bytes(),
    ]
    .concat();
    encoding.resize(k - tail.len() - 1, 0xff);
    encoding.push(0x00);
    encoding.extend_from_slice(&tail);
    assert_eq!(
        key.verify_pkcs1_v15(DigestAlgorithm::Sha256, digest.as_bytes(), &encoding),
        Ok(())
    );
    encoding[k / 2] = 0xfe;
    assert_eq!(
        key.verify_pkcs1_v15(DigestAlgorithm::Sha256, digest.as_bytes(), &encoding),
        Err(RsaRefusal::EncodingMismatch)
    );
}

/// A private key stays as wide as the constant-time path computes: the wide
/// numbers are a public key's alone, and one of 4 097 bits signs nothing.
#[test]
fn a_private_key_is_no_wider_than_it_was() {
    let made = |modulus: &[u8]| {
        RsaPrivateKey::new(&RsaPrivateComponents {
            modulus,
            public_exponent: &[3],
            private_exponent: &[5],
            prime1: &[7],
            prime2: &[11],
            exponent1: &[1],
            exponent2: &[1],
            coefficient: &[1],
        })
        .err()
    };
    assert_eq!(made(&odd_of(4097)), Some(RsaRefusal::ModulusTooWide));
    assert_eq!(
        made(&odd_of(MAX_RSA_MODULUS_BITS)),
        Some(RsaRefusal::ModulusTooWide)
    );
    assert_eq!(
        made(&odd_of(4096)),
        Some(RsaRefusal::KeyCheckFailed(KeyCheck::PrimesDoNotMakeModulus))
    );
}
