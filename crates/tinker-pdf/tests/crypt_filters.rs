//! Crypt filters (7.6.5) on whole documents: what a filter says beside its
//! cipher (SE-04.1).
//!
//! The documents are laid out here, so that a filter can say what no writer
//! this repository has says. They are sealed under an envelope OpenSSL made
//! (`pubsec_support/`), whose seed the test unseals for itself; the file key,
//! the objects' keys and the ciphertext are this test's own reading of 7.6.4.3
//! and 7.6.2, so for the derivation it is one author on both sides, as
//! `pubsec.rs` says of its fixture. What it does show is that the reader looks
//! where Table 27 puts the entry: a reader that looks elsewhere mixes
//! something else into the key, and reads noise.

mod written_support;

use tinker_pdf::{AuthLevel, Document, Recipient};
use tinker_pdf_crypto::{aes, md5, sha1, sha2};
use written_support::{Key, Locked};

const FIXTURE: &[u8] = include_bytes!("pubsec_support/pubsec-rc4-128.pdf");
const CONTENT_KEY: &[u8] = include_bytes!("pubsec_support/content-key.bin");

/// The holder of the key OpenSSL sealed the seed under.
struct Holder;

impl Recipient for Holder {
    fn unseal(&self, _: &[u8], _: Option<&[u8]>, _: Option<&[u8]>) -> Option<Vec<u8>> {
        Some(CONTENT_KEY.to_vec())
    }
}

/// The envelope of the fixture, and the seed in it.
fn sealed() -> (Vec<u8>, Vec<u8>) {
    let document = Document::open(FIXTURE.to_vec()).expect("opens");
    let params = document.cos().encrypt_params().expect("encrypted");
    let envelope = params.recipients.first().expect("one envelope").clone();
    let parsed = tinker_pdf_pki::EnvelopedData::parse(&envelope).expect("OpenSSL's parses");
    let iv = parsed
        .content_algorithm()
        .parameters()
        .and_then(|node| node.as_octet_string().ok())
        .expect("RFC 3565's parameter is the IV");
    let content = [iv, parsed.encrypted_content().expect("carried")].concat();
    let (plain, _) = aes::cbc_decrypt_with_iv_prefix(CONTENT_KEY, &content);
    assert_eq!(
        plain.len(),
        24,
        "7.6.4.3: a seed and four bytes of permissions"
    );
    let seed = plain[..20].to_vec();
    (envelope, seed)
}

/// What a document says of its metadata, and where: in the filter `/StmF`
/// names, and on `/Encrypt`.
#[derive(Clone, Copy, Debug)]
struct Says {
    filter: Option<bool>,
    encrypt: Option<bool>,
}

const PACKET: &str = "<x:xmpmeta xmlns:x='adobe:ns:meta/'><rdf:RDF \
    xmlns:rdf='http://www.w3.org/1999/02/22-rdf-syntax-ns#'><rdf:Description \
    xmlns:dc='http://purl.org/dc/elements/1.1/' dc:format='application/pdf' \
    rdf:about=''/></rdf:RDF></x:xmpmeta>";

/// A one-page document at `/V` `version` sealed to the envelope's holder, its
/// metadata encrypted or not as `encrypts_metadata` has it.
fn document(version: u8, says: Says, encrypts_metadata: bool) -> Vec<u8> {
    let (envelope, seed) = sealed();
    // 7.6.4.3: the seed, every envelope, and four bytes of 0xFF where the
    // metadata is left in clear.
    let mut digested = [&seed[..], &envelope].concat();
    if !encrypts_metadata {
        digested.extend([0xff; 4]);
    }
    let key = if version == 5 {
        sha2::sha256(&digested).to_vec()
    } else {
        sha1::sha1(&digested)[..16].to_vec()
    };
    let seal = |object: u32, plain: &[u8]| {
        let iv = [object as u8; 16];
        let key = if version == 5 {
            key.clone()
        } else {
            // 7.6.2 Algorithm 1, with the salt AES has.
            let mut salted = key.clone();
            salted.extend(&object.to_le_bytes()[..3]);
            salted.extend([0, 0]);
            salted.extend(b"sAlT");
            md5::md5(&salted).to_vec()
        };
        aes::cbc_encrypt_with_iv_prefix(&key, &iv, plain).expect("a key AES takes")
    };
    let entry = |says: Option<bool>| {
        says.map(|says| format!(" /EncryptMetadata {says}"))
            .unwrap_or_default()
    };
    let (method, bits) = if version == 5 {
        ("AESV3", 256)
    } else {
        ("AESV2", 128)
    };

    let content = seal(4, b"BT /F1 12 Tf 20 40 Td (Sealed page) Tj ET");
    let packet = if encrypts_metadata {
        seal(5, PACKET.as_bytes())
    } else {
        PACKET.as_bytes().to_vec()
    };
    let title = hex(&seal(7, b"A sealed title"));
    let encrypt = format!(
        "<< /Filter /Adobe.PubSec /SubFilter /adbe.pkcs7.s5 /V {version} /Length {bits}{} \
         /CF << /DefaultCryptFilter << /Type /CryptFilter /CFM /{method} /AuthEvent /DocOpen \
         /Length {}{} /Recipients [<{}>] >> >> /StmF /DefaultCryptFilter \
         /StrF /DefaultCryptFilter >>",
        entry(says.encrypt),
        bits / 8,
        entry(says.filter),
        hex(&envelope),
    );
    laid_out(
        &[
            b"<< /Type /Catalog /Pages 2 0 R /Metadata 5 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            PAGE.to_vec(),
            stream("", &content),
            stream("/Type /Metadata /Subtype /XML", &packet),
            FONT.to_vec(),
            format!("<< /Title <{title}> >>").into_bytes(),
            encrypt.into_bytes(),
        ],
        "/Info 7 0 R /Encrypt 8 0 R",
    )
}

const PAGE: &[u8] = b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R \
                      /Resources << /Font << /F1 6 0 R >> >> >>";
const FONT: &[u8] = b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>";

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// A stream of `data` whose dictionary has `entries`.
fn stream(entries: &str, data: &[u8]) -> Vec<u8> {
    let mut out = format!("<< {entries} /Length {} >>\nstream\n", data.len()).into_bytes();
    out.extend_from_slice(data);
    out.extend_from_slice(b"\nendstream");
    out
}

/// A file of `objects`, numbered from 1, the first its catalog, whose trailer
/// has `trailer` besides.
fn laid_out(objects: &[Vec<u8>], trailer: &str) -> Vec<u8> {
    let mut pdf = b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n".to_vec();
    let mut table = format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
    for (at, body) in objects.iter().enumerate() {
        table.push_str(&format!("{:010} 00000 n \n", pdf.len()));
        pdf.extend_from_slice(format!("{} 0 obj\n", at + 1).as_bytes());
        pdf.extend_from_slice(body);
        pdf.extend_from_slice(b"\nendobj\n");
    }
    let at = pdf.len();
    table.push_str(&format!(
        "trailer\n<< /Size {} /Root 1 0 R {trailer} \
         /ID [<00112233445566778899aabbccddeeff> <00112233445566778899aabbccddeeff>] >>\n\
         startxref\n{at}\n%%EOF\n",
        objects.len() + 1
    ));
    pdf.extend_from_slice(table.as_bytes());
    pdf
}

/// Opens `pdf` for the holder and holds everything in it to what was sealed.
fn reads(what: &str, pdf: Vec<u8>) {
    let document = Document::open(pdf).expect("opens");
    assert_eq!(
        document.authenticate_with_recipient(&Holder),
        Ok(AuthLevel::User),
        "{what}"
    );
    let text = document.page(0).expect("a page").text().plain_text();
    assert_eq!(text.trim(), "Sealed page", "{what}: a stream");
    assert_eq!(
        document.metadata().title.as_deref(),
        Some("A sealed title"),
        "{what}: a string"
    );
    let packet = document
        .cos()
        .stream_decoded(tinker_pdf::ObjRef::new(5, 0))
        .expect("the metadata stream");
    assert_eq!(packet, PACKET.as_bytes(), "{what}: the metadata");
}

/// SE-04.1: ISO 32000-1 Table 27 puts a public-key document's
/// `/EncryptMetadata` in the crypt filter that `/StmF` names. A filter that
/// says `false` leaves the metadata stream in clear, and says so in the key as
/// well, so a reader that does not look there reads nothing of the document.
#[test]
fn a_crypt_filter_that_leaves_the_metadata_in_clear_is_read() {
    for version in [4, 5] {
        for (says, encrypts_metadata) in [
            (
                Says {
                    filter: Some(false),
                    encrypt: None,
                },
                false,
            ),
            // The filter is where the entry belongs, and it is believed.
            (
                Says {
                    filter: Some(false),
                    encrypt: Some(true),
                },
                false,
            ),
            (
                Says {
                    filter: Some(true),
                    encrypt: Some(false),
                },
                true,
            ),
            // Where only /Encrypt says it, as writers do that put it there.
            (
                Says {
                    filter: None,
                    encrypt: Some(false),
                },
                false,
            ),
            (
                Says {
                    filter: None,
                    encrypt: None,
                },
                true,
            ),
            (
                Says {
                    filter: Some(true),
                    encrypt: None,
                },
                true,
            ),
        ] {
            let what = format!("/V {version}, {says:?}");
            let pdf = document(version, says, encrypts_metadata);
            let locked = Locked {
                bytes: pdf.clone(),
                key: Key::Recipient(&Holder),
            };
            written_support::authored(&what, locked);
            let clear = find(&pdf, PACKET.as_bytes());
            assert_eq!(clear, !encrypts_metadata, "{what}: the packet in the file");
            assert!(!find(&pdf, b"Sealed page"), "{what}: the page is not");
            reads(&what, pdf);
        }
    }
}

/// Only that filter is asked. What a standard document says in a crypt filter
/// is nothing Table 25 gives one to say, and mixing it into the key would lose
/// a document that opens; and a filter `/StmF` does not name, or a file from
/// before there were any, has no say over the metadata either.
#[test]
fn no_other_filter_has_a_say_over_the_metadata() {
    let word = |encrypt: &str| {
        let pdf = format!(
            "%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
             2 0 obj\n<< /Type /Pages /Kids [] /Count 0 >>\nendobj\n\
             3 0 obj\n<< {encrypt} >>\nendobj\n\
             trailer\n<< /Root 1 0 R /Encrypt 3 0 R /Size 4 >>\n%%EOF\n"
        );
        let document = Document::open(pdf.into_bytes()).expect("opens");
        let params = document.cos().encrypt_params().expect("encrypted");
        params.encrypt_metadata
    };
    let named = "/CF << /A << /Recipients [<00>] /EncryptMetadata false >> \
                 /B << /Recipients [<00>] >> >>";
    assert!(!word(&format!(
        "/Filter /Adobe.PubSec /V 4 {named} /StmF /A"
    )));
    for (encrypt, what) in [
        (
            "/Filter /Standard /V 4 /R 4 /CF << /StdCF << /CFM /AESV2 \
             /EncryptMetadata false >> >> /StmF /StdCF"
                .to_string(),
            "the standard handler's filter",
        ),
        (
            format!("/Filter /Adobe.PubSec /V 4 {named} /StmF /B /StrF /A"),
            "the strings' filter",
        ),
        (
            format!("/Filter /Adobe.PubSec /V 2 {named} /StmF /A"),
            "a filter before /V 4",
        ),
    ] {
        assert!(word(&encrypt), "{what}");
    }
}

fn find(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}
