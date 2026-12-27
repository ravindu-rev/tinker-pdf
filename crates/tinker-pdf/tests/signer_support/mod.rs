//! A signer that holds a real key: RSASSA-PKCS1-v1_5 over a CMS `SignedData` this file
//! assembles, with the private exponent of a throwaway 2048-bit key OpenSSL generated once
//! (`tests/signature_support/README.md` records the command). The modular exponentiation is
//! `tinker_pdf_crypto::bignum::Modulus::pow`, the arithmetic the verifier runs with the public
//! exponent, so the assembly and the check share a primitive. What keeps that from being
//! circular is that the primitive is held to NIST CAVP's vectors elsewhere, and that the key
//! and the certificate are OpenSSL's: a certificate this engine could not read, or a key whose
//! `e` and `d` were not inverses, would fail rather than agree with itself.
//!
//! No program is spawned (ruling 13): the key and certificate are committed bytes, and
//! everything else happens in this process.

#![allow(dead_code)]

use tinker_pdf::{Chain, DocumentDigest, SignatureCheck, TrustAnchors, Verdict};
#[cfg(feature = "signing")]
use tinker_pdf::{DigestAlgorithm, SignRefused, Signer};
use tinker_pdf_crypto::bignum::{Modulus, Uint};
use tinker_pdf_crypto::sha2::Sha256;

const KEY: &[u8] = include_bytes!("../signature_support/visible-signer-key.der");

/// The signer's own certificate, which it signed itself.
pub const CERTIFICATE: &[u8] = include_bytes!("../signature_support/visible-signer.der");

/// The signer trusted, and nobody else.
pub fn anchors() -> TrustAnchors {
    let mut anchors = TrustAnchors::new();
    let added = anchors.add(CERTIFICATE.to_vec());
    added.expect("the committed certificate parses");
    anchors
}

/// Holds `verdict` to be of a signature this signer made over bytes that are as they were
/// signed, whatever came after them.
#[track_caller]
pub fn holds(verdict: &Verdict) {
    assert_eq!(verdict.document_digest, DocumentDigest::Matches);
    assert_eq!(verdict.signature, SignatureCheck::Verified);
    let is_anchored = matches!(verdict.chain, Chain::AnchoredTo { .. });
    assert!(is_anchored, "{:?}", verdict.chain);
}

/// One DER element: its whole encoding and its contents.
///
/// Enough of X.690 to walk two committed files of known shape. Test code over
/// bytes this repository committed, so an `expect` is a statement about those
/// bytes rather than about a document.
fn element(bytes: &[u8]) -> (&[u8], &[u8]) {
    let first = bytes[1];
    let (length, header) = if first < 0x80 {
        (usize::from(first), 2)
    } else {
        let count = usize::from(first & 0x7F);
        let mut length = 0usize;
        for byte in &bytes[2..2 + count] {
            length = length << 8 | usize::from(*byte);
        }
        (length, 2 + count)
    };
    (&bytes[..header + length], &bytes[header..header + length])
}

/// The children of a constructed element's contents.
fn children(mut contents: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    while !contents.is_empty() {
        let (whole, _) = element(contents);
        out.push(whole);
        contents = &contents[whole.len()..];
    }
    out
}

/// A DER element with `tag` around `contents`.
fn der(tag: u8, contents: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    let n = contents.len();
    if n < 0x80 {
        out.push(n as u8);
    } else {
        let bytes: Vec<u8> = n
            .to_be_bytes()
            .into_iter()
            .skip_while(|b| *b == 0)
            .collect();
        out.push(0x80 | bytes.len() as u8);
        out.extend_from_slice(&bytes);
    }
    out.extend_from_slice(contents);
    out
}

const OID_SIGNED_DATA: &[u8] = &[
    0x06, 0x09, 0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x07, 0x02,
];
const OID_DATA: &[u8] = &[
    0x06, 0x09, 0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x07, 0x01,
];
const OID_SHA256: &[u8] = &[
    0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01,
];
const OID_RSA: &[u8] = &[
    0x06, 0x09, 0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x01, 0x01,
];
const OID_CONTENT_TYPE: &[u8] = &[
    0x06, 0x09, 0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x09, 0x03,
];
const OID_MESSAGE_DIGEST: &[u8] = &[
    0x06, 0x09, 0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x09, 0x04,
];
const NULL: &[u8] = &[0x05, 0x00];

fn sha256(bytes: &[u8]) -> Vec<u8> {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hasher.finish().to_vec()
}

/// RSASSA-PKCS1-v1_5 with the committed key over a CMS `SignedData`
/// (RFC 5652 §5) whose `messageDigest` is the digest the engine hands over.
pub struct RsaSigner {
    modulus: Modulus<32>,
    private_exponent: Uint<32>,
    bytes: usize,
}

impl RsaSigner {
    /// The committed key.
    pub fn committed() -> RsaSigner {
        // RFC 8017 A.1.2: version, n, e, d, ...
        let (_, key) = element(KEY);
        let fields = children(key);
        let n = element(fields[1]).1;
        let d = element(fields[3]).1;
        let modulus = Modulus::new(Uint::from_be_bytes(n).expect("a 2048-bit modulus"))
            .expect("an odd modulus");
        RsaSigner {
            bytes: modulus.byte_len(),
            modulus,
            private_exponent: Uint::from_be_bytes(d).expect("d fits"),
        }
    }

    fn rsa(&self, message: &[u8]) -> Vec<u8> {
        // RFC 8017 9.2: 00 01 FF..FF 00 DigestInfo.
        let info = der(
            0x30,
            &[
                der(0x30, &[OID_SHA256, NULL].concat()),
                der(0x04, &sha256(message)),
            ]
            .concat(),
        );
        let mut block = vec![0x00, 0x01];
        block.resize(self.bytes - info.len() - 1, 0xFF);
        block.push(0x00);
        block.extend_from_slice(&info);
        let m = Uint::from_be_bytes(&block).expect("fits");
        let s = self.modulus.pow(&m, &self.private_exponent);
        let mut out = vec![0; self.bytes];
        assert!(s.to_be_bytes(&mut out));
        out
    }

    /// The `SignedData` that says that `digest` is what is signed.
    fn signed_data(&self, digest: &[u8]) -> Vec<u8> {
        // The certificate's issuer and serial number name the signer (RFC
        // 5652 §5.3's IssuerAndSerialNumber).
        let (_, certificate) = element(CERTIFICATE);
        let tbs = element(children(certificate)[0]).1;
        let tbs_fields = children(tbs);
        let (serial, issuer) = (tbs_fields[1], tbs_fields[3]);

        let content_type = der(0x30, &[OID_CONTENT_TYPE, &der(0x31, OID_DATA)].concat());
        let message_digest = der(
            0x30,
            &[OID_MESSAGE_DIGEST, &der(0x31, &der(0x04, digest))].concat(),
        );
        // DER's SET OF is sorted by encoding; the content-type attribute is
        // the shorter and sorts first.
        let attributes = [content_type, message_digest].concat();
        // §5.4: the signature is over the attributes as a SET, and they are
        // stored under [0] IMPLICIT.
        let signature = self.rsa(&der(0x31, &attributes));

        let algorithm = der(0x30, &[OID_SHA256, NULL].concat());
        let signer_info = der(
            0x30,
            &[
                der(0x02, &[1]),
                der(0x30, &[issuer, serial].concat()),
                algorithm.clone(),
                der(0xA0, &attributes),
                der(0x30, &[OID_RSA, NULL].concat()),
                der(0x04, &signature),
            ]
            .concat(),
        );
        let signed_data = der(
            0x30,
            &[
                der(0x02, &[1]),
                der(0x31, &algorithm),
                der(0x30, OID_DATA),
                der(0xA0, CERTIFICATE),
                der(0x31, &signer_info),
            ]
            .concat(),
        );
        der(0x30, &[OID_SIGNED_DATA, &der(0xA0, &signed_data)].concat())
    }
}

#[cfg(feature = "signing")]
impl Signer for RsaSigner {
    fn digest_algorithm(&self) -> DigestAlgorithm {
        DigestAlgorithm::Sha256
    }

    fn sign(&self, digest: &[u8]) -> Result<Vec<u8>, SignRefused> {
        Ok(self.signed_data(digest))
    }
}

/// `file`, which has one `/ByteRange [0 0000000000 0000000000 0000000000]` and one `/Contents` of
/// zeros, with the range stated that is all of it but those: a signature that is not there yet.
#[track_caller]
pub fn covered_in_place(file: Vec<u8>) -> Vec<u8> {
    covered(file).0
}

/// [`covered_in_place`], and the signature put in its place.
#[track_caller]
pub fn signed_in_place(file: Vec<u8>) -> Vec<u8> {
    let (mut file, start, end) = covered(file);
    let digest = sha256(&[&file[..start], &file[end..]].concat());
    let value = RsaSigner::committed().signed_data(&digest);
    let value: String = value.iter().map(|byte| format!("{byte:02X}")).collect();
    assert!(value.len() <= end - start - 2, "it fits");
    file[start + 1..start + 1 + value.len()].copy_from_slice(value.as_bytes());
    file
}

/// [`covered_in_place`], with where the string of the `/Contents` starts and where it ends.
#[track_caller]
fn covered(mut file: Vec<u8>) -> (Vec<u8>, usize, usize) {
    let place = |what: &[u8]| {
        let places = file.windows(what.len()).enumerate();
        let mut places = places.filter(|(_, at)| *at == what).map(|(at, _)| at);
        let place = places.next().expect("room for it");
        assert_eq!(places.next(), None, "one alone");
        place
    };
    let start = place(b"/Contents <0000") + b"/Contents ".len();
    let zeros = file[start..].iter().position(|byte| *byte == b'>');
    let end = start + zeros.expect("its end") + 1;
    let blank = b"/ByteRange [0 0000000000 0000000000 0000000000]";
    let range = place(blank);
    let rest = file.len() - end;
    let covers = format!("/ByteRange [0 {start:010} {end:010} {rest:010}]");
    file[range..range + blank.len()].copy_from_slice(covers.as_bytes());
    (file, start, end)
}
