//! One document, laid out here and signed once under every algorithm a suite
//! needs a signature by: `tests/signature_support/algorithms/` holds the CMS
//! OpenSSL made over it for each, and this module puts one into its
//! `/Contents`.
//!
//! The document is a constant, so a signature over it stays one: no writer of
//! the engine's is in it, and a change to one cannot move a byte of what was
//! signed. `write_what_is_signed` in `signature_algorithms.rs` writes the bytes
//! the script beside the signatures hands to OpenSSL.
//!
//! And the DER a test takes apart to spoil one: enough of X.690 to replace one
//! element of a committed blob by another, every length round it written again.

#![allow(dead_code)]

use tinker_pdf::{Document, TrustAnchors, Verdict};

/// How many octets `/Contents` has room for: more than the longest CMS here,
/// a 16 384-bit key's with its chain.
pub const RESERVE: usize = 12 * 1024;

/// 1 January 2027, inside every certificate's validity window. Ruling 4 keeps
/// the platform clock out, so the instant is a number a test writes down.
pub const AT: i64 = 1_798_761_600;

/// The document with `cms` as its signature, the rest of the reservation zero
/// (12.8.1).
pub fn signed(cms: &[u8]) -> Vec<u8> {
    let (head, tail) = around();
    assert!(cms.len() <= RESERVE, "{} octets of CMS", cms.len());
    let mut out = head;
    out.push(b'<');
    for octet in cms {
        out.extend_from_slice(format!("{octet:02X}").as_bytes());
    }
    out.resize(out.len() + 2 * (RESERVE - cms.len()), b'0');
    out.push(b'>');
    out.extend_from_slice(&tail);
    out
}

/// The bytes a signature of [`signed`] covers: all but `/Contents`.
pub fn covered() -> Vec<u8> {
    let (mut head, tail) = around();
    head.extend_from_slice(&tail);
    head
}

/// What stands before the `<` of `/Contents`, and what stands after its `>`.
fn around() -> (Vec<u8>, Vec<u8>) {
    const NUMBERS: &str = "[0000000000 0000000000 0000000000 0000000000]";
    let stream = "0.2 0.6 0.3 rg 20 20 160 160 re f\n";
    let mut offsets = Vec::new();
    // 7.5.2: the header, and a comment of four octets that are not text.
    let mut head = b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec();
    for body in [
        "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [5 0 R] /SigFlags 3 >> >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Resources << >> /Contents 4 0 R \
         /Annots [5 0 R] >>"
            .to_string(),
        format!("<< /Length {} >>\nstream\n{stream}endstream", stream.len()),
        "<< /Type /Annot /Subtype /Widget /FT /Sig /T (Signature) /V 6 0 R /Rect [0 0 0 0] \
         /F 132 /P 3 0 R >>"
            .to_string(),
    ] {
        offsets.push(head.len());
        head.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", offsets.len()).as_bytes());
    }
    offsets.push(head.len());
    head.extend_from_slice(
        b"6 0 obj\n<< /Type /Sig /Filter /Adobe.PPKLite /SubFilter /adbe.pkcs7.detached \
          /M (D:20261226120000Z) /ByteRange ",
    );
    let numbers_at = head.len();
    head.extend_from_slice(NUMBERS.as_bytes());
    head.extend_from_slice(b" /Contents ");

    // The gap holds the string with its delimiters.
    let gap_end = head.len() + 2 * RESERVE + 2;
    let mut tail = String::from(" >>\nendobj\n");
    let xref_at = gap_end + tail.len();
    tail.push_str(&format!(
        "xref\n0 {}\n0000000000 65535 f \n",
        offsets.len() + 1
    ));
    for offset in &offsets {
        tail.push_str(&format!("{offset:010} 00000 n \n"));
    }
    tail.push_str(&format!(
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_at}\n%%EOF\n",
        offsets.len() + 1
    ));

    let numbers = format!(
        "[{:010} {:010} {gap_end:010} {:010}]",
        0,
        head.len(),
        tail.len()
    );
    assert_eq!(numbers.len(), NUMBERS.len());
    head[numbers_at..numbers_at + NUMBERS.len()].copy_from_slice(numbers.as_bytes());
    (head, tail.into_bytes())
}

/// The one verdict of a document with one signature, `roots` trusted.
pub fn verdict_of(pdf: &[u8], roots: &[&[u8]]) -> Verdict {
    let document = Document::open(pdf.to_vec()).expect("the document opens");
    let mut anchors = TrustAnchors::new();
    for root in roots {
        anchors.add(root.to_vec()).expect("the root parses");
    }
    let mut verdicts = document.verify_signatures(&anchors, Some(AT));
    assert_eq!(verdicts.len(), 1, "one signature");
    verdicts.remove(0)
}

// ---- DER, to take apart and to put together --------------------------------

/// One element: its tag, how long its header is, and its contents.
pub fn element(der: &[u8]) -> (u8, usize, &[u8]) {
    let first = der[1];
    let (length, header) = if first < 0x80 {
        (usize::from(first), 2)
    } else {
        let count = usize::from(first & 0x7f);
        let length = der[2..2 + count]
            .iter()
            .fold(0usize, |length, octet| length << 8 | usize::from(*octet));
        (length, 2 + count)
    };
    (der[0], header, &der[header..header + length])
}

/// The elements one after another in a constructed element's contents, each
/// its whole encoding.
pub fn children(mut contents: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    while !contents.is_empty() {
        let (_, header, inner) = element(contents);
        let (whole, rest) = contents.split_at(header + inner.len());
        out.push(whole);
        contents = rest;
    }
    out
}

/// An element with `tag` round `contents`.
pub fn tlv(tag: u8, contents: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    if contents.len() < 0x80 {
        out.push(contents.len() as u8);
    } else {
        let octets = contents.len().to_be_bytes();
        let zeros = octets.iter().take_while(|&&octet| octet == 0).count();
        out.push(0x80 | (octets.len() - zeros) as u8);
        out.extend_from_slice(&octets[zeros..]);
    }
    out.extend_from_slice(contents);
    out
}

/// A `SEQUENCE` of whole elements.
pub fn sequence(elements: &[&[u8]]) -> Vec<u8> {
    tlv(0x30, &elements.concat())
}

/// A positive `INTEGER` of these octets, which have no zero in front.
pub fn positive(magnitude: &[u8]) -> Vec<u8> {
    let mut contents = Vec::with_capacity(magnitude.len() + 1);
    if magnitude.first().is_none_or(|&lead| lead & 0x80 != 0) {
        contents.push(0);
    }
    contents.extend_from_slice(magnitude);
    tlv(0x02, &contents)
}

/// `der` with every element whose whole encoding is `old` written as `new`,
/// and every length round one written again. How many there were is returned
/// with it, so that a test cannot spoil nothing.
pub fn replaced(der: &[u8], old: &[u8], new: &[u8]) -> (Vec<u8>, usize) {
    if der == old {
        return (new.to_vec(), 1);
    }
    let (tag, _, contents) = element(der);
    if tag & 0x20 == 0 {
        return (der.to_vec(), 0);
    }
    let mut out = Vec::new();
    let mut count = 0;
    for child in children(contents) {
        let (written, found) = replaced(child, old, new);
        out.extend_from_slice(&written);
        count += found;
    }
    (tlv(tag, &out), count)
}

/// The certificate of `cms` whose subject has `name` in it, as its whole
/// encoding.
pub fn certificate_named(cms: &[u8], name: &str) -> Vec<u8> {
    let content = tinker_pdf_pki::ContentInfo::parse(cms).expect("the CMS parses");
    let found = content
        .signed_data()
        .x509_certificates()
        .find(|der| {
            tinker_pdf_pki::Certificate::parse(der)
                .expect("the certificate parses")
                .subject()
                .to_rfc4514()
                .contains(name)
        })
        .expect("a certificate of that subject");
    found.to_vec()
}

/// A certificate's `SubjectPublicKeyInfo`, as its whole encoding.
pub fn key_info(certificate: &[u8]) -> Vec<u8> {
    tinker_pdf_pki::Certificate::parse(certificate)
        .expect("the certificate parses")
        .subject_public_key_info()
        .der()
        .to_vec()
}
