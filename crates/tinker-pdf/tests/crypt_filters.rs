//! Crypt filters (7.6.5) on whole documents: what a filter says beside its
//! cipher (SE-04.1), and the one that embedded files have to themselves
//! (`/EFF`).
//!
//! The documents are laid out here, so that a filter can say what no writer
//! this repository has says. They are sealed under an envelope OpenSSL made
//! (`pubsec_support/`), whose seed the test unseals for itself; the file key,
//! the objects' keys and the ciphertext are this test's own reading of 7.6.4.3
//! and 7.6.2, so for the derivation it is one author on both sides, as
//! `pubsec.rs` says of its fixture. What it does show is that the reader looks
//! where the tables put each entry: a reader that looks elsewhere mixes
//! something else into the key, or decrypts by another cipher, and reads noise.

mod written_support;

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use tinker_pdf::{
    AuthLevel, Document, EmbeddedFile, EncryptedItem, EncryptedKind, EncryptionCipher,
    EncryptionDictionary, EntropySource, HandlerNote, HostKey, ObjRef, OpenOptions, PubSecError,
    Recipient, SaveRefusal, SecurityHandler, StreamData, Unlocked, WarningKind, WriteMode,
    WriteOptions,
};
use tinker_pdf_crypto::{aes, handler, md5, rc4, sha1, sha2};
use tinker_pdf_pki::EnvelopedData;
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
    let parsed = EnvelopedData::parse(&envelope).expect("OpenSSL's parses");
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
        .stream_decoded(ObjRef::new(5, 0))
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

// ---- Embedded files under a crypt filter of their own ------------------------

const ATTACHED: &[u8] = b"What the attached file says.";
const UNTYPED: &[u8] = b"What the file says whose stream does not say it is one.";
const ADDED: &[u8] = b"What the file says that an update attached.";

/// Two crypt filters, `Rest` and `Files`, with the ciphers and the keys behind
/// them.
struct Filters {
    name: &'static str,
    /// The `/Encrypt` dictionary's entries, but for `/StmF`, `/StrF` and `/EFF`.
    entries: String,
    /// The `/CFM` of each and its key.
    behind: [(&'static str, Vec<u8>); 2],
    /// What opens a document under them: a password, or the content key of each
    /// envelope by the encrypted key that is in it.
    key: Opens,
}

enum Opens {
    Password(&'static str),
    ContentKeys(ContentKeys),
}

struct ContentKeys(Vec<(Vec<u8>, Vec<u8>)>);

impl Recipient for ContentKeys {
    fn unseal(&self, sealed: &[u8], _: Option<&[u8]>, _: Option<&[u8]>) -> Option<Vec<u8>> {
        let mut keys = self.0.iter();
        keys.find(|(key, _)| key == sealed)
            .map(|(_, content_key)| content_key.clone())
    }
}

/// The encrypted key in an envelope of one recipient.
fn encrypted_key(envelope: &[u8]) -> Vec<u8> {
    let parsed = EnvelopedData::parse(envelope).expect("it parses");
    let recipient = parsed.recipients().iter().next().expect("one recipient");
    recipient.encrypted_key().to_vec()
}

impl Filters {
    /// Under a password at revision 6: two filters of one cipher, whose names
    /// are all there is between them.
    fn by_password() -> Filters {
        let built = handler::build_r6(b"open", b"own", -44, true, &[0x4d; 48]).expect("built");
        let entries = format!(
            "/Filter /Standard /V 5 /R 6 /Length 256 /P -44 /O <{}> /U <{}> /OE <{}> /UE <{}> \
             /Perms <{}> /CF << /Rest << /CFM /AESV3 /Length 32 >> \
             /Files << /CFM /AESV3 /AuthEvent /EFOpen /Length 32 >> >>",
            hex(&built.o),
            hex(&built.u),
            hex(&built.oe),
            hex(&built.ue),
            hex(&built.perms),
        );
        let key = built.file_key.to_vec();
        Filters {
            name: "a password",
            entries,
            behind: [("AESV3", key.clone()), ("AESV3", key)],
            key: Opens::Password("open"),
        }
    }

    /// Under one envelope at `/V 4`: AES for the rest and RC4 for the files.
    fn by_recipients() -> Filters {
        let (envelope, seed) = sealed();
        let key = sha1::sha1(&[&seed[..], &envelope].concat())[..16].to_vec();
        let keys = ContentKeys(vec![(encrypted_key(&envelope), CONTENT_KEY.to_vec())]);
        Filters {
            name: "recipients",
            entries: public_key(["AESV2", "V2"], [&envelope, &envelope]),
            behind: [("AESV2", key.clone()), ("V2", key)],
            key: Opens::ContentKeys(keys),
        }
    }

    /// The same with an envelope to each filter, and so a key to each
    /// (7.6.4.3).
    fn by_recipients_of_each() -> Filters {
        let (envelope, seed) = sealed();
        let mut entropy = Drawn(Vec::new());
        let other_seed = [0x71; 20];
        let content = [&other_seed[..], &[0xff; 4]].concat();
        let other = tinker_pdf_pki::seal::seal(&content, &[CERTIFICATE], &mut entropy);
        let other = other.expect("sealed");
        let keys = ContentKeys(vec![
            (encrypted_key(&envelope), CONTENT_KEY.to_vec()),
            (encrypted_key(&other), entropy.content_key(&other, &content)),
        ]);
        let key =
            |seed: &[u8], envelope: &[u8]| sha1::sha1(&[seed, envelope].concat())[..16].to_vec();
        Filters {
            name: "recipients of each filter",
            entries: public_key(["AESV2", "AESV2"], [&envelope, &other]),
            behind: [
                ("AESV2", key(&seed, &envelope)),
                ("AESV2", key(&other_seed, &other)),
            ],
            key: Opens::ContentKeys(keys),
        }
    }

    fn all() -> [Filters; 3] {
        [
            Filters::by_password(),
            Filters::by_recipients(),
            Filters::by_recipients_of_each(),
        ]
    }

    fn locked(&self, bytes: Vec<u8>) -> Locked<'_> {
        Locked {
            bytes,
            key: match &self.key {
                Opens::Password(password) => Key::Password(password),
                Opens::ContentKeys(keys) => Key::Recipient(keys),
            },
        }
    }

    fn unlock(&self, document: &Document) {
        let level = match &self.key {
            Opens::Password(password) => document.authenticate(password).ok(),
            Opens::ContentKeys(keys) => document.authenticate_with_recipient(keys).ok(),
        };
        assert_eq!(level, Some(AuthLevel::User), "{}", self.name);
    }

    /// The cipher of `filter` and its key for the object numbered `object`
    /// (7.6.2, Algorithm 1), or `None` for a filter that is none of the two.
    fn cipher(&self, filter: &str, object: u32) -> Option<(&'static str, Vec<u8>)> {
        let at = ["Rest", "Files"].iter().position(|name| *name == filter)?;
        let (method, key) = &self.behind[at];
        if *method == "AESV3" {
            return Some((method, key.clone()));
        }
        let mut salted = key.clone();
        salted.extend(&object.to_le_bytes()[..3]);
        salted.extend([0, 0]);
        if *method == "AESV2" {
            salted.extend(b"sAlT");
        }
        Some((method, md5::md5(&salted).to_vec()))
    }

    fn seal(&self, filter: &str, object: u32, plain: &[u8]) -> Vec<u8> {
        match self.cipher(filter, object) {
            None => plain.to_vec(),
            Some(("V2", key)) => rc4::rc4(&key, plain),
            Some((_, key)) => aes::cbc_encrypt_with_iv_prefix(&key, &[object as u8; 16], plain)
                .expect("a key AES takes"),
        }
    }

    fn unseal(&self, filter: &str, object: u32, sealed: &[u8]) -> Vec<u8> {
        match self.cipher(filter, object) {
            None => sealed.to_vec(),
            Some(("V2", key)) => rc4::rc4(&key, sealed),
            Some((_, key)) => aes::cbc_decrypt_with_iv_prefix(&key, sealed).0,
        }
    }

    /// A document of a page, a title and two attached files, whose streams are
    /// under `streams`, its strings under `strings` and its files under `files`;
    /// `named` is what `/EFF` says, where there is one.
    fn document(&self, under: Under) -> Vec<u8> {
        let string = |object: u32, text: &str| {
            format!(
                "<{}>",
                hex(&self.seal(under.strings, object, text.as_bytes()))
            )
        };
        let specification = |object: u32, name: &str, stream: u32| {
            format!(
                "<< /Type /Filespec /F {0} /UF {0} /EF << /F {stream} 0 R /UF {stream} 0 R >> >>",
                string(object, name)
            )
            .into_bytes()
        };
        let page = self.seal(
            under.streams,
            4,
            b"BT /F1 12 Tf 20 40 Td (Sealed page) Tj ET",
        );
        let named = under.named.map(|name| format!("/EFF /{name} "));
        laid_out(
            &[
                format!(
                    "<< /Type /Catalog /Pages 2 0 R /Names << /EmbeddedFiles \
                     << /Names [{} 8 0 R {} 9 0 R] >> >> >>",
                    string(1, "a.txt"),
                    string(1, "b.txt"),
                )
                .into_bytes(),
                b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
                PAGE.to_vec(),
                stream("", &page),
                stream("/Type /EmbeddedFile", &self.seal(under.files, 5, ATTACHED)),
                FONT.to_vec(),
                format!("<< /Title {} >>", string(7, "A sealed title")).into_bytes(),
                specification(8, "a.txt", 5),
                specification(9, "b.txt", 10),
                stream(
                    &format!("/Params << /Size {} >>", UNTYPED.len()),
                    &self.seal(under.files, 10, UNTYPED),
                ),
                format!(
                    "<< {} /StmF /{} /StrF /{} {}>>",
                    self.entries,
                    under.streams,
                    under.strings,
                    named.unwrap_or_default(),
                )
                .into_bytes(),
            ],
            "/Info 7 0 R /Encrypt 11 0 R",
        )
    }
}

/// A public-key `/Encrypt` at `/V 4` with the two filters, each with its cipher
/// and its one envelope.
fn public_key(methods: [&str; 2], envelopes: [&[u8]; 2]) -> String {
    let filter = |at: usize| {
        format!(
            "<< /Type /CryptFilter /CFM /{} /Length 128 /Recipients [<{}>] >>",
            methods[at],
            hex(envelopes[at])
        )
    };
    format!(
        "/Filter /Adobe.PubSec /SubFilter /adbe.pkcs7.s5 /V 4 /Length 128 \
         /CF << /Rest {} /Files {} >>",
        filter(0),
        filter(1)
    )
}

const CERTIFICATE: &[u8] = include_bytes!("signature_support/visible-signer.der");

/// An entropy source that counts, and keeps what it gave.
struct Drawn(Vec<u8>);

impl EntropySource for Drawn {
    fn fill(&mut self, out: &mut [u8]) -> bool {
        for byte in out {
            *byte = (self.0.len() as u8).wrapping_mul(7) | 1;
            self.0.push(*byte);
        }
        true
    }
}

impl Drawn {
    /// The key among what it gave that `envelope` has `content` sealed under.
    fn content_key(&self, envelope: &[u8], content: &[u8]) -> Vec<u8> {
        let parsed = EnvelopedData::parse(envelope).expect("it parses");
        let parameters = parsed.content_algorithm().parameters();
        let iv = parameters.and_then(|node| node.as_octet_string().ok());
        let sealed = [
            iv.expect("RFC 3565's parameter is the IV"),
            parsed.encrypted_content().expect("carried"),
        ]
        .concat();
        let mut keys = self.0.windows(32);
        let key = keys.find(|key| aes::cbc_decrypt_with_iv_prefix(key, &sealed).0 == content);
        key.expect("the content key was drawn").to_vec()
    }
}

/// Which filter each kind of thing is under: `Rest`, `Files` or `Identity`; and
/// the one `/EFF` names.
#[derive(Clone, Copy, Debug)]
struct Under {
    streams: &'static str,
    strings: &'static str,
    files: &'static str,
    named: Option<&'static str>,
}

impl Under {
    /// Every way for embedded files to be under a filter: their own beside
    /// others and alone, the one every stream is under for want of a name that
    /// `/CF` has, and none.
    const ALL: [Under; 6] = {
        const fn under(
            rest: &'static str,
            files: &'static str,
            named: Option<&'static str>,
        ) -> Under {
            Under {
                streams: rest,
                strings: rest,
                files,
                named,
            }
        }
        [
            under("Identity", "Files", Some("Files")),
            under("Rest", "Files", Some("Files")),
            under("Rest", "Identity", Some("Identity")),
            under("Rest", "Rest", Some("Rest")),
            under("Rest", "Rest", Some("Nowhere")),
            under("Rest", "Rest", None),
        ]
    };
}

/// The files attached to `document`, each with its name.
fn attached(document: &Document) -> Vec<(String, Vec<u8>)> {
    let files = document.attachments().into_iter();
    files
        .map(|file| {
            let stream = file.stream.expect("in the file");
            let read = document.embedded_file_data(stream).expect("readable");
            (file.name, read.data)
        })
        .collect()
}

fn files(of: &[(&str, &[u8])]) -> Vec<(String, Vec<u8>)> {
    of.iter()
        .map(|(name, data)| ((*name).to_owned(), data.to_vec()))
        .collect()
}

/// Whether `document` says that its embedded files stay shut.
fn files_stay_shut(document: &Document) -> bool {
    let shut = WarningKind::SecurityHandler(HandlerNote::FilesNotOpened);
    document
        .warnings()
        .iter()
        .any(|warning| warning.kind == shut)
}

fn page_text(document: &Document) -> String {
    let text = document.page(0).expect("a page").text().plain_text();
    text.trim().to_owned()
}

/// Table 20: `/EFF` names the crypt filter embedded files are under, and where
/// it is absent they are under `/StmF`'s. A document that encrypts nothing but
/// them is read without a key but for them, and one that encrypts everything
/// but them the other way round; and a stream without a `/Type` is a file's by
/// its `/Params`.
#[test]
fn embedded_files_are_read_by_the_filter_of_their_own() {
    for filters in Filters::all() {
        for under in Under::ALL {
            let what = format!("{}, {under:?}", filters.name);
            let pdf = filters.document(under);
            let opened = written_support::authored(&what, filters.locked(pdf.clone()));
            let all = files(&[("a.txt", ATTACHED), ("b.txt", UNTYPED)]);
            assert_eq!(attached(&opened), all, "{what}");
            assert_eq!(page_text(&opened), "Sealed page", "{what}");
            let title = opened.metadata().title;
            assert_eq!(title.as_deref(), Some("A sealed title"), "{what}");

            // A copy without the encryption has them in the clear, by whichever
            // way a stream is read.
            let plain = opened.editor().save(&WriteOptions::default());
            let plain = Document::open(plain).expect("opens");
            assert!(!plain.is_encrypted());
            assert_eq!(attached(&plain), all, "{what}, decrypted");

            let locked = Document::open(pdf.clone()).expect("opens");
            let read = page_text(&locked) == "Sealed page";
            assert_eq!(read, under.streams == "Identity", "{what}, locked");
            for text in [ATTACHED, UNTYPED] {
                let is_clear = find(&pdf, text);
                assert_eq!(is_clear, under.files == "Identity", "{what}, in the file");
            }
        }
    }
}

/// "Conforming writers shall respect this value when encrypting embedded files"
/// (Table 20): an update attaches one under the filter its document has for
/// them, beside a stream under the one every other has, as this test decrypts
/// them; and says beforehand what it would leave in the clear.
#[test]
fn an_update_seals_an_attached_file_by_the_filter_it_is_read_by() {
    let update = WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    };
    for filters in Filters::all() {
        for under in Under::ALL {
            let what = format!("{}, {under:?}", filters.name);
            let document = Document::open(filters.document(under)).expect("opens");
            filters.unlock(&document);
            let mut editor = document.editor();
            let content = b"BT /F1 12 Tf 20 40 Td (Another page) Tj ET".to_vec();
            editor.put_stream(
                ObjRef::new(4, 0),
                StreamData {
                    data: content.clone(),
                    ..StreamData::default()
                },
            );
            let added = editor
                .attach_file(&EmbeddedFile {
                    name: "c.txt".into(),
                    filename: "c.txt".into(),
                    data: ADDED.to_vec(),
                    ..EmbeddedFile::default()
                })
                .expect("attached");

            assert_eq!(editor.check_save(&update), Ok(()), "{what}: its own");
            let saved = editor.save(&update);
            let updated = written_support::authored(&what, filters.locked(saved.clone()));
            let all = files(&[("a.txt", ATTACHED), ("b.txt", UNTYPED), ("c.txt", ADDED)]);
            assert_eq!(attached(&updated), all, "{what}, updated");
            assert_eq!(page_text(&updated), "Another page", "{what}, updated");
            let stored = |r: ObjRef| updated.cos().stream_raw_encrypted(r).expect("a stream");
            assert_eq!(filters.unseal(under.files, added.num, stored(added)), ADDED);
            let page = stored(ObjRef::new(4, 0));
            assert_eq!(filters.unseal(under.streams, 4, page), content, "{what}");
            assert_eq!(find(&saved, ADDED), under.files == "Identity", "{what}");

            // What comes from an encrypted document is another matter, where any
            // of it would be in the clear here.
            editor.note_encrypted_source();
            let in_clear = [under.streams, under.strings, under.files].contains(&"Identity");
            let answer = match in_clear {
                true => Err(SaveRefusal::WouldDecrypt),
                false => Ok(()),
            };
            assert_eq!(editor.check_save(&update), answer, "{what}: another's");
        }
    }
}

/// 7.6.4.3 makes a filter's key of its own recipients. Somebody who is one of
/// the document's and none of the files' reads the document, is told that the
/// files stay shut, gets them as they are stored, and has nothing to seal another
/// with; somebody who is one of the files' alone does not open the document.
#[test]
fn files_sealed_to_others_stay_shut_and_are_said_to() {
    let filters = Filters::by_recipients_of_each();
    let Opens::ContentKeys(ContentKeys(keys)) = &filters.key else {
        panic!("it has recipients");
    };
    let one_key = |at: usize| ContentKeys(vec![keys[at].clone()]);
    let pdf = filters.document(Under::ALL[1]);

    let document = Document::open(pdf.clone()).expect("opens");
    let level = document.authenticate_with_recipient(&one_key(0));
    assert_eq!(level, Ok(AuthLevel::User));
    assert_eq!(page_text(&document), "Sealed page");
    assert!(files_stay_shut(&document));
    let raw = filters.seal("Files", 5, ATTACHED);
    assert_eq!(attached(&document)[0], ("a.txt".to_owned(), raw));

    let update = WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    };
    let mut editor = document.editor();
    assert!(editor.rotate_page(0, 90));
    assert_eq!(editor.check_save(&update), Ok(()));
    let file = EmbeddedFile {
        name: "c.txt".into(),
        filename: "c.txt".into(),
        data: ADDED.to_vec(),
        ..EmbeddedFile::default()
    };
    editor.attach_file(&file).expect("attached");
    let answer = editor.check_save(&update);
    assert_eq!(answer, Err(SaveRefusal::WouldDecrypt));

    let whole = Document::open(pdf.clone()).expect("opens");
    filters.unlock(&whole);
    assert!(!files_stay_shut(&whole));

    let document = Document::open(pdf).expect("opens");
    assert_eq!(
        document.authenticate_with_recipient(&one_key(1)),
        Err(PubSecError::NoMatchingRecipient)
    );
}

/// SE-06.1: the report has the cipher of the embedded files beside those of the
/// streams and the strings, and the document's file key opens them where they
/// are under it. Where they have recipients of their own they have a key of
/// their own, and the document says that they stay shut.
#[test]
fn a_file_key_opens_the_files_that_are_under_it() {
    for filters in Filters::all() {
        for under in Under::ALL {
            let what = format!("{}, {under:?}", filters.name);
            let pdf = filters.document(under);
            let document = Document::open(pdf.clone()).expect("opens");
            filters.unlock(&document);
            let report = document.encryption().expect("encrypted");
            let cipher = |filter: &str| match filters.cipher(filter, 1) {
                None => EncryptionCipher::None,
                Some(("V2", _)) => EncryptionCipher::Rc4,
                Some(("AESV2", _)) => EncryptionCipher::Aes128,
                Some(_) => EncryptionCipher::Aes256,
            };
            assert_eq!(
                [report.streams, report.strings, report.files],
                [under.streams, under.strings, under.files].map(cipher),
                "{what}"
            );

            let key = document.file_key().expect("it is open");
            let by_key = Document::open(pdf).expect("opens");
            let level = by_key.authenticate_with_file_key(&key);
            assert_eq!(level, Ok(AuthLevel::User), "{what}");
            assert_eq!(page_text(&by_key), "Sealed page", "{what}");
            let [rest, files] = &filters.behind;
            let is_another = [under.streams, under.files] == ["Rest", "Files"] && rest.1 != files.1;
            assert_eq!(files_stay_shut(&by_key), is_another, "{what}");
            let is_read = attached(&by_key) == attached(&document);
            assert_eq!(is_read, !is_another, "{what}");
        }
    }
}

/// A host that answers for a vendor's document by the ciphers and the key of
/// `filters`, with the key or an object at a time.
struct Host {
    filters: Filters,
    under: Under,
    by_key: bool,
    files: Mutex<BTreeSet<u32>>,
}

impl Host {
    fn cipher(&self, filter: &str) -> EncryptionCipher {
        match self.filters.cipher(filter, 1) {
            None => EncryptionCipher::None,
            Some(_) => EncryptionCipher::Aes256,
        }
    }
}

impl SecurityHandler for Host {
    fn unlock(&self, _: &EncryptionDictionary) -> Unlocked {
        if !self.by_key {
            return Unlocked::PerObject { owner: false };
        }
        let key = self.filters.behind[0].1.clone();
        let mut key = HostKey::new(key, self.cipher(self.under.streams));
        key.strings = self.cipher(self.under.strings);
        key.files = self.cipher(self.under.files);
        Unlocked::Key(key)
    }

    fn decrypt(&self, item: EncryptedItem, data: &[u8]) -> Option<Vec<u8>> {
        let filter = match item.kind {
            EncryptedKind::String => self.under.strings,
            EncryptedKind::File => {
                self.files.lock().expect("no panic").insert(item.object.num);
                self.under.files
            }
            _ => self.under.streams,
        };
        Some(self.filters.unseal(filter, item.object.num, data))
    }
}

/// SE-08.1: a host names the cipher of the embedded files beside the others, or
/// is told of each thing it decrypts whether it is one.
#[test]
fn a_host_knows_the_embedded_files_from_the_rest() {
    for under in Under::ALL {
        for by_key in [true, false] {
            let mut filters = Filters::by_password();
            let vendors = filters.entries.replacen("/Standard", "/Vendor.Secure", 1);
            filters.entries = vendors;
            let pdf = filters.document(under);
            let host = Arc::new(Host {
                filters,
                under,
                by_key,
                files: Mutex::default(),
            });
            let what = format!("{under:?}, by key: {by_key}");
            let options = OpenOptions::default().with_security_handler(host.clone());
            let document = Document::open_with(pdf, &options).expect("opens");
            assert_eq!(page_text(&document), "Sealed page", "{what}");
            let title = document.metadata().title;
            assert_eq!(title.as_deref(), Some("A sealed title"), "{what}");
            let all = files(&[("a.txt", ATTACHED), ("b.txt", UNTYPED)]);
            assert_eq!(attached(&document), all, "{what}");

            let report = document.encryption().expect("encrypted");
            let ciphers = [report.streams, report.strings, report.files];
            let expected = match by_key {
                true => [under.streams, under.strings, under.files].map(|name| host.cipher(name)),
                false => [EncryptionCipher::Private; 3],
            };
            assert_eq!(ciphers, expected, "{what}");
            let asked: Vec<u32> = host
                .files
                .lock()
                .expect("no panic")
                .iter()
                .copied()
                .collect();
            assert_eq!(asked, if by_key { vec![] } else { vec![5, 10] }, "{what}");
        }
    }
}
