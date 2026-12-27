//! The public-key security handler (7.6.5), `/Filter /Adobe.PubSec`.
//!
//! Where the standard handler asks "does this password produce the file key",
//! this one asks "can you unseal one of these envelopes". The document carries
//! a `/Recipients` array of CMS `EnvelopedData` blobs, one per group of
//! recipients; a recipient unseals the one addressed to them, gets a 20-byte
//! seed and four bytes of permissions, and the file key is a digest over that
//! seed and **every** envelope in the array.
//!
//! # The private key stays outside
//!
//! Unsealing needs an RSA private-key operation, and this engine holds no key
//! material — the same rule signing follows, for the same reasons. So the
//! caller implements [`Recipient`]: it is handed the sealed key and the
//! identifier saying whose it is, and returns the content-encryption key or
//! nothing. `docs/design/pubsec.md` records why that boundary is where it is.
//!
//! # What has no evidence behind it, stated first rather than last
//!
//! **Not one of the 5 605 files in the fetched corpora uses this handler**
//! — re-measured 15 September 2026 over every PDF under `corpus/files`,
//! `/Adobe.PubSec` and `/Recipients` both zero. Ruling 3 schedules capabilities by corpus hit-rate and this one
//! measures zero; it is built because it was asked for, not because the
//! evidence said so, and the consequence is that its verification is circular
//! in a way the rest of this crate's is not.
//!
//! The layers are worth separating, because they are not equally weak:
//!
//! - **The envelope** is parsed by `tinker-pdf-pki` and is checked against
//!   `EnvelopedData` structures **OpenSSL produced** — real evidence that the
//!   parser reads what another implementation writes.
//! - **The content ciphers** — AES-CBC, RC4 and, since this commit,
//!   `des-ede3-cbc` — are each held to published vectors: FIPS 197, RFC 6229,
//!   and 500 NIST CAVP known answers for Triple DES. That evidence is as
//!   strong as anything in this crate and owes nothing to the corpus.
//! - **The key derivation below** is checked against a second implementation
//!   written from the same clause by the same author. That catches a
//!   transcription slip and cannot catch a misreading, and there is no third
//!   party available to catch one: no tool on the machine this was written on
//!   produces a public-key-encrypted PDF, and the corpus has none.
//!
//! So a document this code opens is a document this code agrees with itself
//! about. `docs/features/encryption.md` says so where a caller will see it.

use std::sync::Arc;

use tinker_pdf_crypto::handler::{CryptMethod, FileKey, HandlerNote};
use tinker_pdf_crypto::{sha1, sha2, AuthOutcome};

use crate::decrypt::{Decryptor, EncryptParams};
use crate::security::{AuthLevel, Authenticated, OpenedBy, StandardDecryptor};

/// The caller's private key, held by the caller.
///
/// One call, because there is only one thing the engine cannot do for itself.
///
/// A key that is in a card and does not leave it:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     AuthLevel, CosDocument, DocumentBuilder, DocumentEditor, EntropySource,
/// #     PublicKeyEncryption, Recipient, WriteOptions,
/// # };
/// # /// A certificate in DER, of a key too short for any other use.
/// # const CERTIFICATE: &str = "\
/// #     3081ce3081b8020107300d06092a864886f70d01010b050030133111300f06035504030c0841\
/// #     2e20436c65726b301e170d3235303130313030303030305a170d333530313031303030303030\
/// #     5a30133111300f06035504030c08412e20436c65726b305a300d06092a864886f70d01010105\
/// #     000349003046024100ba5dd41a98d218d10538b469383d245084e55af16e1fdbcaf03dc168cf\
/// #     6239351cd82da7c6b68dc0c7c8219494f1fedd4bdacc5be5f22399041973c24d5d0afb020103\
/// #     300d06092a864886f70d01010b050003020000";
/// # fn bytes(hex: &str) -> Vec<u8> {
/// #     let pairs = (0..hex.len()).step_by(2).map(|at| &hex[at..at + 2]);
/// #     pairs.map(|pair| u8::from_str_radix(pair, 16).unwrap()).collect()
/// # }
/// # struct Random;
/// # impl EntropySource for Random {
/// #     fn fill(&mut self, out: &mut [u8]) -> bool {
/// #         out.fill(7);
/// #         true
/// #     }
/// # }
/// # impl Card {
/// #     /// What comes out of the card here: the key that `Random` gave.
/// #     fn decrypt(&self, _: &[u8]) -> Option<Vec<u8>> {
/// #         Some(vec![7; 32])
/// #     }
/// # }
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # let sealed = PublicKeyEncryption::seal(&[bytes(CERTIFICATE)], -4, &mut Random)?;
/// # let file = editor.save_sealed(&WriteOptions::default(), &sealed)?;
/// # let certificate = bytes("301830133111300f06035504030c08412e20436c65726b020107");
/// struct Card {
///     /// The issuer and the serial number of the certificate the key is of.
///     certificate: Vec<u8>,
/// }
///
/// impl Recipient for Card {
///     fn unseal(
///         &self,
///         encrypted_key: &[u8],
///         issuer_and_serial: Option<&[u8]>,
///         _subject_key_identifier: Option<&[u8]>,
///     ) -> Option<Vec<u8>> {
///         let is_mine = issuer_and_serial == Some(&self.certificate[..]);
///         is_mine.then(|| self.decrypt(encrypted_key)).flatten()
///     }
/// }
///
/// let document = CosDocument::open(file)?;
/// let card = Card { certificate };
/// assert_eq!(document.authenticate_with_recipient(&card), Ok(AuthLevel::User));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub trait Recipient {
    /// Unseals `encrypted_key`, or returns `None` if this recipient is not the
    /// one the envelope was addressed to.
    ///
    /// `issuer_and_serial` and `subject_key_identifier` are whichever
    /// identifier the envelope used (RFC 5652 §6.2.1), so an implementation
    /// holding several keys can pick without trial decryption. Exactly one is
    /// `Some`.
    ///
    /// Returning `None` must mean "not mine", not "mine and it failed" — the
    /// two are indistinguishable to the caller of this trait, and a wrong
    /// answer here reads as a document addressed to somebody else.
    fn unseal(
        &self,
        encrypted_key: &[u8],
        issuer_and_serial: Option<&[u8]>,
        subject_key_identifier: Option<&[u8]>,
    ) -> Option<Vec<u8>>;
}

/// Why the public-key handler could not open the document.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     CosDocument, DocumentBuilder, DocumentEditor, EntropySource, PubSecError,
/// #     PublicKeyEncryption, Recipient, WriteOptions,
/// # };
/// # /// A certificate in DER, of a key too short for any other use.
/// # const CERTIFICATE: &str = "\
/// #     3081ce3081b8020107300d06092a864886f70d01010b050030133111300f06035504030c0841\
/// #     2e20436c65726b301e170d3235303130313030303030305a170d333530313031303030303030\
/// #     5a30133111300f06035504030c08412e20436c65726b305a300d06092a864886f70d01010105\
/// #     000349003046024100ba5dd41a98d218d10538b469383d245084e55af16e1fdbcaf03dc168cf\
/// #     6239351cd82da7c6b68dc0c7c8219494f1fedd4bdacc5be5f22399041973c24d5d0afb020103\
/// #     300d06092a864886f70d01010b050003020000";
/// # fn bytes(hex: &str) -> Vec<u8> {
/// #     let pairs = (0..hex.len()).step_by(2).map(|at| &hex[at..at + 2]);
/// #     pairs.map(|pair| u8::from_str_radix(pair, 16).unwrap()).collect()
/// # }
/// # struct Random;
/// # impl EntropySource for Random {
/// #     fn fill(&mut self, out: &mut [u8]) -> bool {
/// #         out.fill(7);
/// #         true
/// #     }
/// # }
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # let sealed = PublicKeyEncryption::seal(&[bytes(CERTIFICATE)], -4, &mut Random)?;
/// # let file = editor.save_sealed(&WriteOptions::default(), &sealed)?;
/// /// Somebody the document was not sealed to.
/// struct Stranger;
///
/// impl Recipient for Stranger {
///     fn unseal(&self, _: &[u8], _: Option<&[u8]>, _: Option<&[u8]>) -> Option<Vec<u8>> {
///         None
///     }
/// }
///
/// let document = CosDocument::open(file)?;
/// let refused = document.authenticate_with_recipient(&Stranger);
/// assert_eq!(refused, Err(PubSecError::NoMatchingRecipient));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PubSecError {
    /// `/Encrypt` names `/Adobe.PubSec` and carries no `/Recipients`, on the
    /// dictionary or on any crypt filter.
    ///
    /// Remedy: get another copy of the file: nobody can open this one, since it
    /// says for whom it is encrypted nowhere.
    NoRecipients,
    /// Every envelope parsed and none was addressed to a key the caller
    /// offered. The document is somebody else's.
    ///
    /// Remedy: give the certificate and the key of a person whom the document
    /// was encrypted for.
    NoMatchingRecipient,
    /// An envelope would not parse, with the reason.
    ///
    /// Remedy: get another copy of the file, or have it encrypted again.
    UnreadableEnvelope(String),
    /// The envelope's content-encryption algorithm is not one this build
    /// implements. Named rather than skipped, because the difference between
    /// "not yours" and "yours, in a cipher I do not have" is the whole of what
    /// a caller can act on.
    ///
    /// Remedy: have the document encrypted again with AES or triple DES.
    UnsupportedContentCipher {
        /// The algorithm's dotted OID.
        oid: String,
    },
    /// The unsealed content is not the twenty-byte seed plus four bytes of
    /// permissions that 7.6.5 describes.
    ///
    /// Remedy: have the document encrypted again: what was sealed for this
    /// person is no key.
    SeedWrongLength {
        /// How many bytes came back.
        length: usize,
    },
    /// `/V` or `/Length` describe a key this build cannot derive.
    ///
    /// Remedy: have the document encrypted again with a key of 128 or 256 bits.
    UnsupportedKeyLength {
        /// The length in bits that was asked for.
        bits: usize,
    },
}

impl core::fmt::Display for PubSecError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            PubSecError::NoRecipients => f.write_str("no /Recipients"),
            PubSecError::NoMatchingRecipient => {
                f.write_str("no envelope was addressed to the key offered")
            }
            PubSecError::UnreadableEnvelope(why) => write!(f, "unreadable envelope: {why}"),
            PubSecError::UnsupportedContentCipher { oid } => {
                write!(f, "content cipher {oid} is not implemented")
            }
            PubSecError::SeedWrongLength { length } => {
                write!(f, "the unsealed content is {length} bytes, not 24")
            }
            PubSecError::UnsupportedKeyLength { bits } => write!(f, "a {bits}-bit file key"),
        }
    }
}

impl std::error::Error for PubSecError {}

/// AES-128-CBC, `2.16.840.1.101.3.4.1.2`.
const AES_128_CBC: &[u8] = &[0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x01, 0x02];
/// AES-256-CBC, `2.16.840.1.101.3.4.1.42`.
const AES_256_CBC: &[u8] = &[0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x01, 0x2A];
/// RC4, `1.2.840.113549.3.4`.
const RC4: &[u8] = &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x03, 0x04];
/// Triple DES in CBC mode, `1.2.840.113549.3.7`. OpenSSL's `cms -encrypt`
/// still chooses this by default for older recipients.
const DES_EDE3_CBC: &[u8] = &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x03, 0x07];

/// The envelopes this document carries, wherever it put them.
///
/// Before `/V 4` they are on `/Encrypt`; from `/V 4` a crypt filter carries
/// its own. A file with both is malformed and this prefers the filter's,
/// because the filter is what the stream in front of you is encrypted under.
///
/// Of several filters that have some, the one `/StmF` names comes first, then
/// the one `/StrF` does, then `/EFF`'s: each filter's key is made of its own
/// envelopes, and a filter named by none of them is some single stream's
/// (7.4.10).
pub(crate) fn envelopes(params: &EncryptParams) -> &[Vec<u8>] {
    let with_some = || {
        params
            .crypt_filters
            .iter()
            .filter(|filter| !filter.recipients.is_empty())
    };
    [&params.stm_f, &params.str_f, &params.eff]
        .into_iter()
        .flatten()
        .find_map(|name| with_some().find(|filter| filter.name == *name))
        .or_else(|| with_some().next())
        .map_or(&params.recipients, |filter| &filter.recipients)
}

/// Unseals whichever envelope the caller has a key for, and returns its
/// content: 7.6.5's twenty-byte seed followed by four bytes of `/P`.
fn unseal(envelopes: &[Vec<u8>], recipient: &dyn Recipient) -> Result<Vec<u8>, PubSecError> {
    use tinker_pdf_pki::{EnvelopedData, RecipientIdentifier};

    let mut unreadable = None;
    for envelope in envelopes {
        let parsed = match EnvelopedData::parse(envelope) {
            Ok(parsed) => parsed,
            Err(error) => {
                unreadable.get_or_insert_with(|| error.to_string());
                continue;
            }
        };
        for candidate in parsed.recipients() {
            let (issuer_and_serial, ski) = match candidate.rid() {
                RecipientIdentifier::IssuerAndSerialNumber { der, .. } => (Some(*der), None),
                RecipientIdentifier::SubjectKeyIdentifier(id) => (None, Some(*id)),
            };
            let Some(content_key) =
                recipient.unseal(candidate.encrypted_key(), issuer_and_serial, ski)
            else {
                continue;
            };
            let Some(sealed) = parsed.encrypted_content() else {
                // §6.1 allows the content to be carried elsewhere; a PDF's
                // `/Recipients` never does that, and inventing where it went
                // is not a reading.
                return Err(PubSecError::SeedWrongLength { length: 0 });
            };
            return decrypt_content(&parsed, &content_key, sealed);
        }
    }
    match unreadable {
        Some(why) => Err(PubSecError::UnreadableEnvelope(why)),
        None => Err(PubSecError::NoMatchingRecipient),
    }
}

fn decrypt_content(
    parsed: &tinker_pdf_pki::EnvelopedData<'_>,
    key: &[u8],
    sealed: &[u8],
) -> Result<Vec<u8>, PubSecError> {
    let algorithm = parsed.content_algorithm();
    let oid = algorithm.oid();
    let plain = if oid.as_bytes() == AES_128_CBC || oid.as_bytes() == AES_256_CBC {
        // RFC 3565: the parameter is the sixteen-byte initialisation vector.
        let iv = algorithm
            .parameters()
            .and_then(|node| node.as_octet_string().ok())
            .and_then(|bytes| <[u8; 16]>::try_from(bytes).ok())
            .ok_or_else(|| PubSecError::UnsupportedContentCipher {
                oid: oid.to_dotted(),
            })?;
        let (plain, _notes) = {
            let mut buffer = Vec::with_capacity(16 + sealed.len());
            buffer.extend_from_slice(&iv);
            buffer.extend_from_slice(sealed);
            tinker_pdf_crypto::aes::cbc_decrypt_with_iv_prefix(key, &buffer)
        };
        plain
    } else if oid.as_bytes() == RC4 {
        tinker_pdf_crypto::rc4::rc4(key, sealed)
    } else if oid.as_bytes() == DES_EDE3_CBC {
        // RFC 3217 §2: the parameter is the eight-byte initialisation vector,
        // the block being half AES's. Same shape as the branch above and a
        // different width, which is the whole of the difference here.
        let iv = algorithm
            .parameters()
            .and_then(|node| node.as_octet_string().ok())
            .and_then(|bytes| <[u8; 8]>::try_from(bytes).ok())
            .ok_or_else(|| PubSecError::UnsupportedContentCipher {
                oid: oid.to_dotted(),
            })?;
        let (plain, _notes) = tinker_pdf_crypto::des::cbc_decrypt(key, &iv, sealed);
        plain
    } else {
        // Whatever is left. Named rather than skipped, because a caller
        // meeting it can re-seal with something else, where a silent failure
        // tells them nothing.
        return Err(PubSecError::UnsupportedContentCipher {
            oid: oid.to_dotted(),
        });
    };

    // 7.6.5: twenty bytes of seed and four of permissions. Anything else means
    // the unsealing produced something that is not what the handler expects,
    // which is far likelier to be a wrong key than a novel layout.
    if plain.len() < 24 {
        return Err(PubSecError::SeedWrongLength {
            length: plain.len(),
        });
    }
    Ok(plain)
}

/// 7.6.5's file key: a digest over the seed and every envelope.
///
/// # What this is, precisely
///
/// SHA-1 (or SHA-256 from `/V 5`) is fed, in this order:
///
/// 1. the twenty-byte seed from the unsealed content;
/// 2. **every** `/Recipients` string, in the order the file lists them, in
///    full — the whole DER of each envelope, not a field of it;
/// 3. four bytes of `0xFF`, when `/EncryptMetadata` is false.
///
/// The file key is the first `/Length / 8` bytes of the digest, or all 32 for
/// `/V 5`.
///
/// Step 2 is why [`EncryptParams::recipients`] keeps the stored bytes and
/// their order: a reader that re-serialised an envelope, or sorted the array,
/// would digest different bytes and derive a key that decrypts nothing —
/// with no error anywhere to say why.
fn derive(
    seed: &[u8],
    envelopes: &[Vec<u8>],
    encrypt_metadata: bool,
    version: i64,
    length_bits: usize,
) -> Result<Vec<u8>, PubSecError> {
    let mut tail: Vec<u8> = Vec::new();
    for envelope in envelopes {
        tail.extend_from_slice(envelope);
    }
    if !encrypt_metadata {
        tail.extend_from_slice(&[0xFF; 4]);
    }

    if version >= 5 {
        let mut hasher = sha2::Sha256::new();
        hasher.update(seed);
        hasher.update(&tail);
        return Ok(hasher.finish().to_vec());
    }

    let bytes = length_bits / 8;
    if bytes == 0 || bytes > 20 {
        return Err(PubSecError::UnsupportedKeyLength { bits: length_bits });
    }
    let mut hasher = sha1::Sha1::new();
    hasher.update(seed);
    hasher.update(&tail);
    Ok(hasher.finish()[..bytes].to_vec())
}

/// A document's file key, sealed to its recipients (ISO 32000-2 7.6.5): what a
/// public-key encrypted save writes, made before the save so that the save
/// itself cannot fail.
///
/// [`PublicKeyEncryption::seal`] draws a twenty-byte seed, seals it with the
/// permissions to every certificate in one CMS `EnvelopedData`
/// (`tinker_pdf_pki::seal`, the shape OpenSSL writes), and derives the file
/// key exactly as [`authenticate`] does on the way back in — SHA-256 over the
/// seed and the envelope, the whole of it, for `/V 5` and AES-256.
/// [`crate::DocumentEditor::save_sealed`] writes it.
///
/// **Every recipient gets the same document and the same permissions**: one
/// envelope, one `/Recipients` entry. 7.6.5 allows one envelope per group of
/// recipients with different permissions; that is a later shape, not this
/// one.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     CosDocument, DocumentBuilder, DocumentEditor, EntropySource, OpenedBy,
/// #     PublicKeyEncryption, Recipient, WriteOptions,
/// # };
/// # /// A certificate in DER, of a key too short for any other use.
/// # const CERTIFICATE: &str = "\
/// #     3081ce3081b8020107300d06092a864886f70d01010b050030133111300f06035504030c0841\
/// #     2e20436c65726b301e170d3235303130313030303030305a170d333530313031303030303030\
/// #     5a30133111300f06035504030c08412e20436c65726b305a300d06092a864886f70d01010105\
/// #     000349003046024100ba5dd41a98d218d10538b469383d245084e55af16e1fdbcaf03dc168cf\
/// #     6239351cd82da7c6b68dc0c7c8219494f1fedd4bdacc5be5f22399041973c24d5d0afb020103\
/// #     300d06092a864886f70d01010b050003020000";
/// # fn bytes(hex: &str) -> Vec<u8> {
/// #     let pairs = (0..hex.len()).step_by(2).map(|at| &hex[at..at + 2]);
/// #     pairs.map(|pair| u8::from_str_radix(pair, 16).unwrap()).collect()
/// # }
/// # /// Somebody's card, and what comes out of it here: the key that `Random` gave.
/// # struct Card;
/// # impl Recipient for Card {
/// #     fn unseal(&self, _: &[u8], _: Option<&[u8]>, _: Option<&[u8]>) -> Option<Vec<u8>> {
/// #         Some(vec![7; 32])
/// #     }
/// # }
/// # struct Random;
/// # impl EntropySource for Random {
/// #     fn fill(&mut self, out: &mut [u8]) -> bool {
/// #         out.fill(7);
/// #         true
/// #     }
/// # }
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # let certificate = bytes(CERTIFICATE);
/// // `Random` gives the randomness of the system, and `certificate` is one in DER.
/// let printing_off = !(1 << 2 | 1 << 11);
/// let sealed = PublicKeyEncryption::seal(&[certificate], printing_off, &mut Random)?;
/// assert_eq!((sealed.recipients().len(), sealed.permissions()), (1, printing_off));
///
/// let file = editor.save_sealed(&WriteOptions::default(), &sealed)?;
/// let document = CosDocument::open(file)?;
/// document.authenticate_with_recipient(&Card)?;
/// let report = document.encryption().ok_or("not encrypted")?;
/// assert_eq!(report.opened_by, Some(OpenedBy::Recipient));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone)]
pub struct PublicKeyEncryption {
    recipients: Vec<Vec<u8>>,
    file_key: [u8; 32],
    permissions: i32,
    identifier_entropy: [u8; 48],
}

impl core::fmt::Debug for PublicKeyEncryption {
    /// The file key is not printed: a `Debug` line in a log is a place keys
    /// are found in.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("PublicKeyEncryption")
            .field("recipients", &self.recipients.len())
            .field("permissions", &self.permissions)
            .finish_non_exhaustive()
    }
}

/// Why a file key could not be sealed, or a sealed save not made.
///
/// ```
/// # use tinker_pdf_cos::{EntropySource, PublicKeyEncryption, SealError};
/// # /// A certificate in DER, of a key too short for any other use.
/// # const CERTIFICATE: &str = "\
/// #     3081ce3081b8020107300d06092a864886f70d01010b050030133111300f06035504030c0841\
/// #     2e20436c65726b301e170d3235303130313030303030305a170d333530313031303030303030\
/// #     5a30133111300f06035504030c08412e20436c65726b305a300d06092a864886f70d01010105\
/// #     000349003046024100ba5dd41a98d218d10538b469383d245084e55af16e1fdbcaf03dc168cf\
/// #     6239351cd82da7c6b68dc0c7c8219494f1fedd4bdacc5be5f22399041973c24d5d0afb020103\
/// #     300d06092a864886f70d01010b050003020000";
/// # fn bytes(hex: &str) -> Vec<u8> {
/// #     let pairs = (0..hex.len()).step_by(2).map(|at| &hex[at..at + 2]);
/// #     pairs.map(|pair| u8::from_str_radix(pair, 16).unwrap()).collect()
/// # }
/// /// A system that has no randomness to give yet.
/// struct Dry;
///
/// impl EntropySource for Dry {
///     fn fill(&mut self, _: &mut [u8]) -> bool {
///         false
///     }
/// }
///
/// let to_nobody = PublicKeyEncryption::seal(&[], -4, &mut Dry);
/// assert_eq!(to_nobody.err(), Some(SealError::NoRecipients));
/// let certificates = [bytes(CERTIFICATE)];
/// let unsealed = PublicKeyEncryption::seal(&certificates, -4, &mut Dry);
/// assert_eq!(unsealed.err(), Some(SealError::NoEntropy));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SealError {
    /// No certificates: a document nobody could open.
    ///
    /// Remedy: give the certificate of one person at least.
    NoRecipients,
    /// A recipient's certificate would not parse.
    ///
    /// Remedy: give the certificate whole, in DER.
    Certificate {
        /// Which recipient, counting from zero.
        index: usize,
        /// The parser's reason.
        reason: String,
    },
    /// A recipient's key is not RSA, the only key transport 7.6.5's handlers
    /// use.
    ///
    /// Remedy: give a certificate of an RSA key.
    NotRsa {
        /// Which recipient.
        index: usize,
    },
    /// A recipient's RSA key cannot carry the content key.
    ///
    /// Remedy: give a certificate of a longer key, of 2048 bits or more.
    KeyUnusable {
        /// Which recipient.
        index: usize,
    },
    /// A recipient's RSA key is published under `id-RSASSA-PSS`, which
    /// restricts it to signing (RFC 4055 §1.2), so nothing is sealed to it.
    ///
    /// Remedy: give a certificate of a key that may encrypt.
    KeyRestricted {
        /// Which recipient.
        index: usize,
    },
    /// The entropy source could not supply the seed, the content key, the IV
    /// or a recipient's padding.
    ///
    /// Remedy: give a source of random bytes that does not run dry.
    NoEntropy,
    /// [`crate::DocumentEditor::save_sealed`] was asked for an incremental
    /// save. An update appends into a file whose `/Encrypt` still stands, and
    /// cannot change who it is sealed to.
    ///
    /// Remedy: ask for a rewrite (`WriteMode::Rewrite`).
    NotRewrite,
    /// [`crate::WriteOptions::encryption`] asked for a password as well. A
    /// document has one security handler.
    ///
    /// Remedy: leave the password out of the options, or save with it and
    /// without recipients.
    PasswordAlsoRequested,
}

impl core::fmt::Display for SealError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            SealError::NoRecipients => f.write_str("no recipients to seal the document to"),
            SealError::Certificate { index, reason } => {
                write!(f, "recipient {index}'s certificate: {reason}")
            }
            SealError::NotRsa { index } => write!(f, "recipient {index}'s key is not RSA"),
            SealError::KeyUnusable { index } => {
                write!(
                    f,
                    "recipient {index}'s RSA key cannot carry the content key"
                )
            }
            SealError::KeyRestricted { index } => {
                write!(
                    f,
                    "recipient {index}'s RSA key is restricted to RSASSA-PSS signatures"
                )
            }
            SealError::NoEntropy => f.write_str("the entropy source declined"),
            SealError::NotRewrite => {
                f.write_str("a public-key encrypted save rewrites; it cannot be incremental")
            }
            SealError::PasswordAlsoRequested => {
                f.write_str("a password and recipients were both asked for")
            }
        }
    }
}

impl std::error::Error for SealError {}

impl PublicKeyEncryption {
    /// Seals a fresh file key to `certificates` (each a DER X.509
    /// certificate), every one of whose holders can open the document, under
    /// the permission bits `permissions` (`/P`, Table 22).
    ///
    /// # Errors
    ///
    /// [`SealError`] — a certificate that does not parse, whose key is not
    /// usable RSA, or whose RSA key is restricted to signing, checked before
    /// any entropy is spent; or a source that cannot fill.
    pub fn seal(
        certificates: &[Vec<u8>],
        permissions: i32,
        entropy: &mut dyn tinker_pdf_crypto::EntropySource,
    ) -> Result<PublicKeyEncryption, SealError> {
        use tinker_pdf_pki::seal::SealError as Envelope;

        let mut seed = [0u8; 20];
        let mut identifier_entropy = [0u8; 48];
        let recipients: Vec<&[u8]> = certificates.iter().map(Vec::as_slice).collect();
        // The envelope first, so that a bad certificate is refused before the
        // seed is drawn; then the seed is sealed in a second pass.
        if let Err(error) = tinker_pdf_pki::seal::seal(&[0; 24], &recipients, &mut Refuse) {
            match error {
                Envelope::NoEntropy => {}
                Envelope::NoRecipients => return Err(SealError::NoRecipients),
                Envelope::Certificate { index, reason } => {
                    return Err(SealError::Certificate { index, reason })
                }
                Envelope::NotRsa { index } => return Err(SealError::NotRsa { index }),
                Envelope::KeyUnusable { index } => return Err(SealError::KeyUnusable { index }),
                Envelope::KeyRestricted { index } => {
                    return Err(SealError::KeyRestricted { index })
                }
                _ => return Err(SealError::NoEntropy),
            }
        }
        if !entropy.fill(&mut seed) || !entropy.fill(&mut identifier_entropy) {
            return Err(SealError::NoEntropy);
        }
        // 7.6.5: the seed, then the four permission bytes, most significant
        // first — the order the open implementations write. This reader does
        // not apply them (`docs/design/pubsec.md`), and they are sealed so
        // that a reader that does finds the document's own.
        let mut content = Vec::with_capacity(24);
        content.extend_from_slice(&seed);
        content.extend_from_slice(&permissions.to_be_bytes());
        let envelope = tinker_pdf_pki::seal::seal(&content, &recipients, entropy)
            .map_err(|_| SealError::NoEntropy)?;
        let recipients = vec![envelope];
        let derived = derive(&seed, &recipients, true, 5, 256).map_err(|_| SealError::NoEntropy)?;
        let mut file_key = [0u8; 32];
        file_key.copy_from_slice(derived.get(..32).ok_or(SealError::NoEntropy)?);
        Ok(PublicKeyEncryption {
            recipients,
            file_key,
            permissions,
            identifier_entropy,
        })
    }

    /// The `/Recipients` strings, in the order they are written and digested.
    #[must_use]
    pub fn recipients(&self) -> &[Vec<u8>] {
        &self.recipients
    }

    /// The permission bits sealed and written as `/P`.
    #[must_use]
    pub fn permissions(&self) -> i32 {
        self.permissions
    }

    pub(crate) fn file_key(&self) -> [u8; 32] {
        self.file_key
    }

    pub(crate) fn identifier_entropy(&self) -> &[u8; 48] {
        &self.identifier_entropy
    }
}

/// An entropy source that never fills, for the dry run that checks the
/// certificates before any real randomness is drawn.
struct Refuse;

impl tinker_pdf_crypto::EntropySource for Refuse {
    fn fill(&mut self, _: &mut [u8]) -> bool {
        false
    }
}

/// Which cipher the crypt filters say to use, translated for the key.
fn methods(params: &EncryptParams) -> (CryptMethod, CryptMethod) {
    if params.v.unwrap_or(0) >= 4 {
        (
            crate::security::method_for(params, params.stm_f.as_deref()),
            crate::security::method_for(params, params.str_f.as_deref()),
        )
    } else {
        (CryptMethod::Rc4, CryptMethod::Rc4)
    }
}

/// How many bits the file key has before `/V 5`: `/Length`, whose default is 40,
/// as everywhere else in 7.6.
pub(crate) fn length_bits(params: &EncryptParams) -> usize {
    usize::try_from(params.length.unwrap_or(40)).unwrap_or(40)
}

/// Opens a `/Adobe.PubSec` document with the caller's key.
///
/// # Errors
/// [`PubSecError`], which distinguishes "not addressed to you" from every
/// other way this can fail.
pub fn authenticate(
    params: &EncryptParams,
    recipient: &dyn Recipient,
) -> Result<Authenticated, PubSecError> {
    let envelopes = envelopes(params);
    if envelopes.is_empty() {
        return Err(PubSecError::NoRecipients);
    }

    let content = unseal(envelopes, recipient)?;
    let seed = &content[..20];
    let version = params.v.unwrap_or(0);
    let length_bits = length_bits(params);
    let key = derive(
        seed,
        envelopes,
        params.encrypt_metadata,
        version,
        length_bits,
    )?;

    let (stream_method, string_method) = methods(params);
    let mut key = FileKey::from_derived(
        key,
        params.r.unwrap_or(if version >= 5 { 6 } else { 4 }),
        stream_method,
        string_method,
        // The public-key handler has no owner password and no second tier: a
        // recipient who can unseal is a recipient, and saying `Owner` would
        // claim an authority the document never granted.
        AuthOutcome::User,
    );
    let mut notes = Vec::new();
    if let Some((method, own)) = crate::security::files_filter(params) {
        key = if own.is_empty() || own == envelopes {
            key.with_files(method, None)
        } else {
            // 7.6.4.3: a key is made of the recipients of its own filter, and
            // step (c)'s four bytes are for the document's alone.
            let files = unseal(own, recipient)
                .and_then(|content| derive(&content[..20], own, true, version, length_bits));
            match files {
                Ok(files) => key.with_files(method, Some(files)),
                Err(_) => {
                    notes.push(HandlerNote::FilesNotOpened);
                    key.with_files(CryptMethod::Identity, None)
                }
            }
        };
    }
    let decryptor = StandardDecryptor::from_key(key.clone());
    Ok(Authenticated {
        decryptor: Arc::new(decryptor) as Arc<dyn Decryptor>,
        key,
        level: AuthLevel::User,
        opened_by: OpenedBy::Recipient,
        notes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The derivation's shape, independent of any document.
    #[test]
    fn the_key_is_the_digest_of_the_seed_and_every_envelope_in_order() {
        let seed = [0x11u8; 20];
        let a = vec![0xAAu8; 8];
        let b = vec![0xBBu8; 8];

        let mut expected = sha1::Sha1::new();
        expected.update(&seed);
        expected.update(&a);
        expected.update(&b);
        let expected = expected.finish();

        let key = derive(&seed, &[a.clone(), b.clone()], true, 2, 128).expect("derives");
        assert_eq!(key, expected[..16], "128 bits is the first sixteen bytes");

        // Order is load-bearing, and swapping it must change the key.
        let swapped = derive(&seed, &[b, a], true, 2, 128).expect("derives");
        assert_ne!(key, swapped, "the array's order is part of the input");
    }

    #[test]
    fn encrypt_metadata_false_adds_four_bytes_of_ff() {
        let seed = [0x22u8; 20];
        let envelope = vec![0xCCu8; 4];
        let with = derive(&seed, std::slice::from_ref(&envelope), false, 2, 128).unwrap();
        let without = derive(&seed, std::slice::from_ref(&envelope), true, 2, 128).unwrap();
        assert_ne!(with, without);

        let mut expected = sha1::Sha1::new();
        expected.update(&seed);
        expected.update(&envelope);
        expected.update(&[0xFF; 4]);
        assert_eq!(with, expected.finish()[..16]);
    }

    #[test]
    fn version_five_uses_sha_256_and_the_whole_digest() {
        let seed = [0x33u8; 20];
        let envelope = vec![0xDDu8; 4];
        let key = derive(&seed, std::slice::from_ref(&envelope), true, 5, 256).unwrap();
        assert_eq!(key.len(), 32);

        let mut expected = sha2::Sha256::new();
        expected.update(&seed);
        expected.update(&envelope);
        assert_eq!(key, expected.finish());
    }

    #[test]
    fn a_key_length_this_build_cannot_cut_from_sha_1_is_refused_by_name() {
        let seed = [0x44u8; 20];
        assert_eq!(
            derive(&seed, &[vec![0]], true, 2, 512),
            Err(PubSecError::UnsupportedKeyLength { bits: 512 }),
            "SHA-1 is twenty bytes and cannot yield sixty-four"
        );
        assert_eq!(
            derive(&seed, &[vec![0]], true, 2, 0),
            Err(PubSecError::UnsupportedKeyLength { bits: 0 })
        );
    }

    /// Which filter's envelopes the key is made of, where several have some.
    #[test]
    fn the_envelopes_are_the_ones_the_streams_are_encrypted_under() {
        use crate::decrypt::CryptFilterParams;
        let filter = |name: &str, envelope: u8| CryptFilterParams {
            name: name.as_bytes().to_vec(),
            recipients: vec![vec![envelope]],
            ..CryptFilterParams::default()
        };
        let params = |stm_f: Option<&str>, str_f: Option<&str>| EncryptParams {
            v: Some(4),
            stm_f: stm_f.map(|name| name.as_bytes().to_vec()),
            str_f: str_f.map(|name| name.as_bytes().to_vec()),
            crypt_filters: vec![
                filter("Files", 1),
                filter("Streams", 2),
                filter("Strings", 3),
            ],
            recipients: vec![vec![4]],
            ..EncryptParams::default()
        };
        for (stm_f, str_f, expected) in [
            (Some("Streams"), Some("Strings"), 2),
            (Some("Identity"), Some("Strings"), 3),
            (None, None, 1),
        ] {
            assert_eq!(envelopes(&params(stm_f, str_f)), [vec![expected]]);
        }
        // Where neither is encrypted, the embedded files may be.
        let mut files = params(Some("Identity"), None);
        files.eff = Some(b"Strings".to_vec());
        assert_eq!(envelopes(&files), [vec![3]]);
        let mut none = params(Some("Streams"), None);
        none.crypt_filters.clear();
        assert_eq!(envelopes(&none), [vec![4]], "before /V 4");
    }

    /// A recipient that never claims anything must produce the "somebody
    /// else's document" answer, not a panic and not a key.
    #[test]
    fn a_recipient_that_owns_no_key_is_told_the_document_is_not_theirs() {
        struct Nobody;
        impl Recipient for Nobody {
            fn unseal(&self, _: &[u8], _: Option<&[u8]>, _: Option<&[u8]>) -> Option<Vec<u8>> {
                None
            }
        }
        let envelope = include_bytes!("../../tinker-pdf-pki/tests/data/enveloped/aes-256-cbc.der");
        let outcome = unseal(&[envelope.to_vec()], &Nobody);
        assert_eq!(outcome, Err(PubSecError::NoMatchingRecipient));
    }

    /// The `des-ede3-cbc` branch is reached on an envelope **OpenSSL wrote**,
    /// and is no longer the refusal it was.
    ///
    /// What this proves and what it does not, precisely. The fixture is
    /// `tinker-pdf-pki`'s: OpenSSL 3.5.5 sealed a known seed to a throwaway
    /// certificate on 28 August 2026 and the private key was not kept. So
    /// **nothing can unseal it**, and this test cannot check a plaintext. What
    /// it does check is everything between the OID and the cipher:
    ///
    /// - the OID constant this module matches on is the one OpenSSL emits,
    ///   byte for byte, rather than one transcribed from a table;
    /// - the algorithm parameters are an eight-byte octet string, so the IV
    ///   this module reads out of a real envelope is the width DES takes —
    ///   the AES branch beside it reads sixteen and a copied line would have
    ///   kept that;
    /// - handed a content key, the path runs the cipher and returns bytes
    ///   instead of `UnsupportedContentCipher`.
    ///
    /// The key offered here is wrong — it is not the sealed one — so the bytes
    /// that come back are garbage, and the test says so rather than pretending
    /// otherwise. That garbage is the "a wrong key reads as a decrypted
    /// document" risk `docs/design/pubsec.md` records, visible here in
    /// miniature. Whether the cipher is *correct* is settled by the 500 NIST
    /// CAVP vectors in `tinker_pdf_crypto::des`, and by nothing in this file.
    #[test]
    fn the_openssl_triple_des_envelope_reaches_the_cipher() {
        use tinker_pdf_pki::EnvelopedData;

        const DER: &[u8] =
            include_bytes!("../../tinker-pdf-pki/tests/data/enveloped/des-ede3-cbc.der");
        let parsed = EnvelopedData::parse(DER).expect("the OpenSSL fixture parses");
        let algorithm = parsed.content_algorithm();
        assert_eq!(
            algorithm.oid().as_bytes(),
            DES_EDE3_CBC,
            "the constant matched on is what OpenSSL wrote"
        );
        assert_eq!(algorithm.oid().to_dotted(), "1.2.840.113549.3.7");

        let iv = algorithm
            .parameters()
            .and_then(|node| node.as_octet_string().ok())
            .expect("RFC 3217 §2: the parameter is the IV");
        assert_eq!(iv.len(), 8, "a DES block is half an AES block");

        // Any 24-byte key at all: what is under test is that the branch runs.
        struct Whoever;
        impl Recipient for Whoever {
            fn unseal(&self, _: &[u8], _: Option<&[u8]>, _: Option<&[u8]>) -> Option<Vec<u8>> {
                Some(vec![0x5Au8; 24])
            }
        }
        let outcome = unseal(&[DER.to_vec()], &Whoever);
        assert!(
            !matches!(outcome, Err(PubSecError::UnsupportedContentCipher { .. })),
            "the cipher is implemented now: {outcome:?}"
        );
        let plain = outcome.expect("the cipher ran");
        assert_eq!(
            plain.len() % 8,
            0,
            "a wrong key leaves whole blocks of garbage, not a short read"
        );
        assert_ne!(
            &plain[..20],
            b"SEEDSEEDSEEDSEEDSEED",
            "and the garbage is not the seed, because this is not the key"
        );
    }

    #[test]
    fn an_envelope_that_will_not_parse_is_named_rather_than_treated_as_unaddressed() {
        struct Nobody;
        impl Recipient for Nobody {
            fn unseal(&self, _: &[u8], _: Option<&[u8]>, _: Option<&[u8]>) -> Option<Vec<u8>> {
                None
            }
        }
        let outcome = unseal(&[vec![0x30, 0x03, 0x02, 0x01, 0x00]], &Nobody);
        assert!(
            matches!(outcome, Err(PubSecError::UnreadableEnvelope(_))),
            "got {outcome:?}"
        );
    }
}
