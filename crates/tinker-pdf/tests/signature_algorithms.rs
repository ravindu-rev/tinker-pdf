//! Signature algorithms the fetched corpora have no document of, each taken
//! from the `/ByteRange` to an anchored chain.
//!
//! # Which link is held by what
//!
//! **The arithmetic** is `tinker-pdf-crypto`'s, held there to published
//! vectors. **The keys, the certificates and the signature values are
//! OpenSSL's**, made once by `signature_support/algorithms/make.py` over the
//! bytes `signed_support` lays out, and committed, and so is the CMS wherever
//! OpenSSL has an identifier to write; where it has none the script writes the
//! structure, and says for which. **The document round them is this
//! repository's on both sides**, which `ecdsa_verdict.rs` says what is worth.
//!
//! A verdict that accepts is half of each test. The other half is that nothing
//! spoiled is accepted: a changed byte of the document, a changed bit of the
//! signature, and a chain to a root nobody trusts.

mod signed_support;
mod written_support;

use signed_support::{
    certificate_named, children, covered, element, key_info, positive, replaced, sequence, signed,
    tlv, verdict_of, AT,
};
use tinker_pdf::{
    Chain, CmsState, Coverage, DigestAlgorithm, Document, DocumentDigest, SignatureCheck,
    TrustAnchors, Unchecked, Weakness,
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
    let key = sequence(&[
        &positive(&vec![0xff; octets]),
        &positive(&[0x01, 0x00, 0x01]),
    ]);
    let mut bits = vec![0u8];
    bits.extend_from_slice(&key);
    sequence(&[RSA_ENCRYPTION, &tlv(0x03, &bits)])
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

// ---- SHA-3, SHAKE256 and the shorter members of SHA-2 ------------------------

const RSA_SHA3_256: Made = made!("rsa-sha3-256");
const RSA_PSS_SHA3_384: Made = made!("rsa-pss-sha3-384");
const RSA_PSS_SHAKE256: Made = made!("rsa-pss-shake256");
const ECDSA_SHA3_256: Made = made!("ecdsa-sha3-256");
const ECDSA_SHAKE256: Made = made!("ecdsa-shake256");
const RSA_SHA512_256: Made = made!("rsa-sha512-256");

/// SG-04.1 on whole documents: ISO/TS 32001's digests, each under the
/// identifiers its RFC gives it — SHA3-256 by RSASSA-PKCS1-v1_5 and by ECDSA
/// (RFC 9688), SHA3-384 by RSASSA-PSS, and SHAKE256 by ECDSA and by RSASSA-PSS
/// with SHAKE256 for its mask (RFC 8702) — under roots that sign certificates
/// with SHA3-256, SHA3-384 and SHA3-512.
#[test]
fn documents_signed_over_sha3_and_shake256_verify() {
    verifies("rsa-sha3-256", &RSA_SHA3_256, &[]);
    verifies("rsa-pss-sha3-384", &RSA_PSS_SHA3_384, &[]);
    verifies("rsa-pss-shake256", &RSA_PSS_SHAKE256, &[]);
    verifies("ecdsa-sha3-256", &ECDSA_SHA3_256, &[]);
    verifies("ecdsa-shake256", &ECDSA_SHAKE256, &[]);
}

/// SHA-512/256 for the document, and SHA-224 under the certificate's
/// signature.
#[test]
fn a_document_digested_by_a_shorter_member_of_sha_2_verifies() {
    verifies("rsa-sha512-256", &RSA_SHA512_256, &[]);
}

/// What a caller asks for by name is what the signer named by identifier: the
/// covered bytes' digest under each algorithm is the `messageDigest` OpenSSL
/// or the script took of them.
#[test]
fn a_callers_digest_is_the_signers() {
    for (made, algorithm) in [
        (&RSA_SHA3_256, DigestAlgorithm::Sha3_256),
        (&RSA_PSS_SHA3_384, DigestAlgorithm::Sha3_384),
        (&RSA_PSS_SHAKE256, DigestAlgorithm::Shake256),
        (&RSA_SHA512_256, DigestAlgorithm::Sha512_256),
        (&RSA_16384, DigestAlgorithm::Sha256),
        (&DSA_1024_SHA1, DigestAlgorithm::Sha1),
    ] {
        let document = Document::open(signed(made.cms)).expect("opens");
        let signature = document.signatures().remove(0);
        let digest = signature.digest(&document, algorithm).expect("in the file");
        assert_eq!(digest.len(), algorithm.length());
        let content = tinker_pdf_pki::ContentInfo::parse(signature.cms()).expect("parses");
        let signer = &content.signed_data().signer_infos()[0];
        assert_eq!(signer.message_digest(), Some(&digest[..]), "{algorithm:?}");
        assert_eq!(signer.digest_algorithm(), Ok(algorithm.into()));
    }
}

/// `id-RSASSA-PSS-SHAKE256`, which has no parameters.
const RSASSA_PSS_SHAKE256: &[u8] = &[
    0x30, 0x0a, 0x06, 0x08, 0x2b, 0x06, 0x01, 0x05, 0x05, 0x07, 0x06, 0x1f,
];
/// `rsaEncryption` and its `NULL`.
const RSA_ENCRYPTION: &[u8] = &[
    0x30, 0x0d, 0x06, 0x09, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01, 0x05, 0x00,
];

/// RSASSA-PKCS1-v1_5 has no encoding of a SHAKE256 digest, so a signer that
/// names the two together is one nothing was checked for, and not one whose
/// signature failed.
#[test]
fn pkcs1_v15_over_shake256_is_named_and_not_failed() {
    let (cms, count) = replaced(RSA_PSS_SHAKE256.cms, RSASSA_PSS_SHAKE256, RSA_ENCRYPTION);
    assert_eq!(count, 1, "the signer's own identifier");
    let verdict = verdict_of(&signed(&cms), &[RSA_PSS_SHAKE256.root]);
    assert_eq!(verdict.document_digest, DocumentDigest::Matches);
    match &verdict.signature {
        SignatureCheck::NotChecked(Unchecked::UnsupportedAlgorithm(why)) => {
            assert!(why.contains("SHAKE256"), "{why}");
        }
        other => panic!("{other:?}"),
    }
}

/// RFC 8692 §4: a key published under `id-RSASSA-PSS-SHAKE256` signs by that
/// scheme and by no other. The arithmetic would accept each of these; the
/// identifier the key is published under does not.
#[test]
fn a_key_restricted_to_pss_under_shake256_signs_nothing_else() {
    let restricted = |made: &Made| {
        let certificate = certificate_named(made.cms, "Signer");
        let info = key_info(&certificate);
        let (_, header, contents) = element(&info);
        assert_eq!(header, 4);
        let parts = children(contents);
        assert_eq!(parts[0], RSA_ENCRYPTION);
        let other = sequence(&[RSASSA_PSS_SHAKE256, parts[1]]);
        let (other, count) = replaced(&certificate, &info, &other);
        assert_eq!(count, 1);
        let (cms, count) = replaced(made.cms, &certificate, &other);
        assert_eq!(count, 1);
        verdict_of(&signed(&cms), &[made.root])
    };
    assert_eq!(
        restricted(&RSA_PSS_SHAKE256).signature,
        SignatureCheck::Verified
    );
    assert_eq!(
        restricted(&RSA_PSS_SHA3_384).signature,
        SignatureCheck::Failed
    );
    assert_eq!(restricted(&RSA_SHA3_256).signature, SignatureCheck::Failed);
}

// ---- DSA --------------------------------------------------------------------

const DSA_1024_SHA1: Made = made!("dsa-1024-sha1");
const DSA_2048_160: Made = made!("dsa-2048-160-sha256");
const DSA_3072_SHA256: Made = made!("dsa-3072-sha256");
const DSA_INHERITED: Made = made!("dsa-inherited");
/// A signature nobody the root certified made, under the name of
/// `DSA_INHERITED`'s signer: `make.py`'s `dsa_forged` says how.
const DSA_INHERITED_FORGED: &[u8] =
    include_bytes!("signature_support/algorithms/dsa-inherited-forged.cms");

/// SG-04.4 on whole documents: the algorithm as old signatures have it, 1 024
/// bits with SHA-1, under a root of 2 048 and 224 bits with SHA-224; and as
/// FIPS 186-4 §4.2 last had it, under a root of another algorithm.
#[test]
fn documents_signed_with_dsa_verify() {
    verifies(
        "dsa-1024-sha1",
        &DSA_1024_SHA1,
        &[
            Weakness::Sha1Digest,
            Weakness::Sha1Signature,
            Weakness::ShortDsaKey { bits: 1024 },
        ],
    );
    verifies("dsa-3072-sha256", &DSA_3072_SHA256, &[]);
}

/// SP 800-131A's line for a DSA key goes by both of its lengths: a prime of
/// 2 048 bits is long enough and a group of a 160-bit order in it is not. The
/// signature verifies and what is weak about it is said. `dsa-inherited`'s key,
/// of 2 048 and 256 bits, is on the other side of the line, and its test has no
/// weakness to say.
#[test]
fn a_dsa_key_is_as_short_as_the_shorter_of_its_lengths() {
    verifies(
        "dsa-2048-160-sha256",
        &DSA_2048_160,
        &[Weakness::ShortDsaKey { bits: 2048 }],
    );
}

/// Why a signature was not checked, where it is the key's fault.
fn unsupported_key(verdict: &tinker_pdf::Verdict) -> &str {
    match &verdict.signature {
        SignatureCheck::NotChecked(Unchecked::UnsupportedKey(why)) => why,
        other => panic!("{other:?}"),
    }
}

/// RFC 3279 §2.3.2: a certificate that gives its key no parameters leaves them
/// to its issuer's. They come from the certificate the caller trusts, or from
/// one the message carries where nobody is trusted; and where neither is there
/// the key cannot be used, which is said.
#[test]
fn a_dsa_key_without_parameters_has_its_issuers() {
    verifies("dsa-inherited", &DSA_INHERITED, &[]);
    let signer = certificate_named(DSA_INHERITED.cms, "Signer");
    let info = key_info(&signer);
    let (_, _, contents) = element(&info);
    assert_eq!(
        children(contents)[0],
        [0x30, 0x09, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x38, 0x04, 0x01],
        "the identifier and nothing after it"
    );

    let (alone, count) = replaced(DSA_INHERITED.cms, DSA_INHERITED.root, &[]);
    assert_eq!(count, 1);
    let alone = signed(&alone);
    let verdict = verdict_of(&alone, &[DSA_INHERITED.root]);
    assert!(
        verdict.is_trusted(),
        "the caller has the issuer: {verdict:?}"
    );
    let verdict = verdict_of(&alone, &[]);
    assert!(unsupported_key(&verdict).contains("left to its issuer's"));
    assert_eq!(verdict.document_digest, DocumentDigest::Matches);
}

/// Whoever says a key's group can sign for it, so the group is taken from the
/// certificate the trust is taken from, whatever else the message carries under
/// the issuer's name.
///
/// Where nobody is trusted the message's own issuer is asked, and there the
/// forgery holds: which shows that it is one, and is worth what every
/// signature is whose chain is `NoAnchors`.
#[test]
fn a_group_is_taken_from_nobody_but_the_issuer_who_is_trusted() {
    let forged = signed(DSA_INHERITED_FORGED);
    let verdict = verdict_of(&forged, &[]);
    assert_eq!(verdict.document_digest, DocumentDigest::Matches);
    assert_eq!(verdict.signature, SignatureCheck::Verified);
    assert_eq!(verdict.chain, Chain::NoAnchors);

    let verdict = verdict_of(&forged, &[DSA_INHERITED.root]);
    assert_eq!(verdict.signature, SignatureCheck::Failed);
    assert!(matches!(verdict.chain, Chain::AnchoredTo { .. }));
    assert!(!verdict.is_trusted());

    // The signer's certificate trusted by itself vouches for no issuer, and
    // so for no group: neither for the forgery nor for the signer's own.
    let signer = certificate_named(DSA_INHERITED.cms, "Signer");
    for document in [forged, signed(DSA_INHERITED.cms)] {
        let verdict = verdict_of(&document, &[&signer]);
        assert!(unsupported_key(&verdict).contains("left to its issuer's"));
        assert!(!verdict.is_trusted());
    }
}

/// A key in a group that is not one is named and never used: under a generator
/// of 1 everything verifies.
#[test]
fn a_dsa_key_that_cannot_be_one_is_named() {
    let signer = certificate_named(DSA_3072_SHA256.cms, "Signer");
    let info = key_info(&signer);
    let (_, _, contents) = element(&info);
    let parts = children(contents);
    let (_, _, algorithm) = element(parts[0]);
    let fields = children(algorithm);
    let (_, _, group) = element(fields[1]);
    let [p, q, g] = <[&[u8]; 3]>::try_from(children(group)).expect("three numbers");

    let with = |algorithm: Vec<u8>, key: &[u8]| {
        let other = sequence(&[&algorithm, key]);
        let (other, count) = replaced(&signer, &info, &other);
        assert_eq!(count, 1);
        let (cms, count) = replaced(DSA_3072_SHA256.cms, &signer, &other);
        assert_eq!(count, 1);
        verdict_of(&signed(&cms), &[DSA_3072_SHA256.root])
    };
    let group_of = |p: &[u8], q: &[u8], g: &[u8]| sequence(&[fields[0], &sequence(&[p, q, g])]);

    let verdict = with(group_of(p, q, g), parts[1]);
    assert_eq!(verdict.signature, SignatureCheck::Verified, "put together");
    assert!(matches!(verdict.chain, Chain::AnchoredTo { .. }));

    let one = positive(&[1]);
    let wide = positive(&vec![0xff; 513]);
    for (algorithm, key, why) in [
        (group_of(p, q, &one), parts[1], "GeneratorUnusable"),
        (group_of(p, p, g), parts[1], "SubgroupUnusable"),
        (group_of(q, q, g), parts[1], "PrimeUnusable"),
        (group_of(&wide, q, g), parts[1], "wider than the 4096 bits"),
        (
            group_of(p, q, g),
            &tlv(0x03, &[&[0], &one[..]].concat()),
            "KeyUnusable",
        ),
        (
            group_of(p, q, g),
            &tlv(0x03, &[&[0], &sequence(&[&one])[..]].concat()),
            "not in the form",
        ),
    ] {
        let verdict = with(algorithm, key);
        assert!(
            unsupported_key(&verdict).contains(why),
            "{why}: {verdict:?}"
        );
        assert!(!verdict.is_trusted());
    }
}

// ---- The Brainpool curves ---------------------------------------------------

const BRAINPOOL_P256R1: Made = made!("ecdsa-brainpool-p256r1");
const BRAINPOOL_P384R1: Made = made!("ecdsa-brainpool-p384r1");
const BRAINPOOL_P512R1: Made = made!("ecdsa-brainpool-p512r1");

/// SG-04.3 on whole documents: each of the three curves signs one, and issues
/// the certificate of another's signer.
#[test]
fn documents_signed_on_the_brainpool_curves_verify() {
    verifies("ecdsa-brainpool-p256r1", &BRAINPOOL_P256R1, &[]);
    verifies("ecdsa-brainpool-p384r1", &BRAINPOOL_P384R1, &[]);
    verifies("ecdsa-brainpool-p512r1", &BRAINPOOL_P512R1, &[]);
}

/// The curve is the certificate's to name, and a point is a point of that one
/// or no key: two curves have coordinates of 32 octets and two of 48, and a
/// point of one is not taken for a point of the other.
#[test]
fn a_brainpool_point_is_on_no_other_curve_of_its_width() {
    const P256: &[u8] = &[0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07];
    const P384: &[u8] = &[0x06, 0x05, 0x2b, 0x81, 0x04, 0x00, 0x22];
    const P521: &[u8] = &[0x06, 0x05, 0x2b, 0x81, 0x04, 0x00, 0x23];
    let brainpool = |last: u8| {
        [
            0x06, 0x09, 0x2b, 0x24, 0x03, 0x03, 0x02, 0x08, 0x01, 0x01, last,
        ]
    };
    for (made, own, named, why) in [
        (&BRAINPOOL_P256R1, 0x07, P256, "PointNotOnCurve"),
        (&BRAINPOOL_P384R1, 0x0b, P384, "PointNotOnCurve"),
        (&BRAINPOOL_P256R1, 0x07, &brainpool(0x0b)[..], "not the 96"),
        // brainpoolP256t1, the twisted curve beside it, and P-521.
        (
            &BRAINPOOL_P256R1,
            0x07,
            &brainpool(0x08)[..],
            "1.3.36.3.3.2.8.1.1.8",
        ),
        (&BRAINPOOL_P512R1, 0x0d, P521, "1.3.132.0.35"),
    ] {
        let signer = certificate_named(made.cms, "Signer");
        let (other, count) = replaced(&signer, &brainpool(own), named);
        assert_eq!(count, 1);
        let (cms, count) = replaced(made.cms, &signer, &other);
        assert_eq!(count, 1);
        let verdict = verdict_of(&signed(&cms), &[made.root]);
        assert!(
            unsupported_key(&verdict).contains(why),
            "{why}: {verdict:?}"
        );
        assert!(!verdict.is_trusted());
    }
}

/// The instant the verdicts are asked at is one every certificate is valid at,
/// so none of them is judged on a window by accident.
#[test]
fn every_certificate_is_valid_when_it_is_asked() {
    for made in [
        &RSA_16384,
        &RSA_SHA3_256,
        &RSA_PSS_SHA3_384,
        &RSA_PSS_SHAKE256,
        &ECDSA_SHA3_256,
        &ECDSA_SHAKE256,
        &RSA_SHA512_256,
        &DSA_1024_SHA1,
        &DSA_2048_160,
        &DSA_3072_SHA256,
        &DSA_INHERITED,
        &BRAINPOOL_P256R1,
        &BRAINPOOL_P384R1,
        &BRAINPOOL_P512R1,
    ] {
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
