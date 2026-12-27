//! Signing on an incremental save (12.8.1).
//!
//! A signature is a chicken-and-egg problem written into a file format: the
//! `/Contents` string holds a signature over bytes that include the string's
//! own surroundings, so it cannot be written until the file is finished and
//! the file cannot be finished until it is written. 12.8.1's answer is to
//! reserve the space, finish the file, then patch the reservation without
//! changing its length — which is why [`crate::write::SignaturePlaceholder`]
//! records four offsets rather than a value.
//!
//! # What this module refuses to hold
//!
//! **Key material never enters the engine.** A [`Signer`] is handed a digest
//! and returns finished CMS bytes; it is the same inversion as `FontProvider`
//! and `EntropySource`, and it is what keeps PKCS#8 and PKCS#12 parsing,
//! private-key arithmetic and passphrase handling outside a crate whose job is
//! file syntax.
//!
//! **The clock.** `/M` is a parameter, not a reading. Ruling 4 bans a clock
//! from this engine's output, and a signing time is the one field where that
//! is not merely a determinism rule: a time the engine invented is a claim it
//! is not entitled to make.
//!
//! # One digest, computed once
//!
//! [`digest_spans`] is the only implementation of "what a `/ByteRange`
//! covers" in the workspace. The reader calls it to recompute what a signature
//! covered and the writer calls it to produce what the signer signs, so the
//! two cannot drift — which is the failure mode a second implementation would
//! have, invisibly, in exactly one direction.

use std::collections::HashMap;
use std::ops::Range;

use tinker_pdf_crypto::{sha1, Hasher};

#[cfg(feature = "signing")]
use crate::edit::pdf_date;
#[cfg(feature = "signing")]
use crate::object::{ObjRef, Object};
#[cfg(feature = "signing")]
use crate::text_string::{encode_text_string, Date};
#[cfg(feature = "signing")]
use crate::write::{ObjectCipher, Speller};

/// Which digest reduces a signature's covered bytes.
///
/// Every one that a signature read here can name: SHA-1 and the SHA-2 family,
/// and ISO/TS 32001's SHA-3 and SHAKE256.
///
/// What a signer has to be sent, by the digest that it asks for:
///
/// ```
/// use tinker_pdf_cos::{digest_spans, DigestAlgorithm};
///
/// let file = b"%PDF-1.7 and all that is in it";
/// let whole = [0..file.len() as u64];
/// for algorithm in [DigestAlgorithm::Sha256, DigestAlgorithm::Sha512] {
///     let digest = digest_spans(file, &whole, algorithm).ok_or("past the end of the file")?;
///     assert_eq!(digest.len(), algorithm.length());
/// }
/// assert_eq!(DigestAlgorithm::Sha512.length(), 64);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DigestAlgorithm {
    /// SHA-1 (FIPS 180-4). Read because real documents use it, and reported as
    /// weak wherever a verdict is formed.
    Sha1,
    /// SHA-256.
    Sha256,
    /// SHA-384.
    Sha384,
    /// SHA-512.
    Sha512,
    /// SHA-224.
    Sha224,
    /// SHA-512/224.
    Sha512_224,
    /// SHA-512/256.
    Sha512_256,
    /// SHA3-256 (FIPS 202).
    Sha3_256,
    /// SHA3-384.
    Sha3_384,
    /// SHA3-512.
    Sha3_512,
    /// SHAKE256 with 64 bytes of output, which is what a signature takes of it
    /// (RFC 8702 §3.1).
    Shake256,
}

impl DigestAlgorithm {
    /// How many bytes the digest occupies.
    #[must_use]
    pub fn length(self) -> usize {
        tinker_pdf_crypto::DigestAlgorithm::from(self).output_len()
    }
}

/// The object model's selector and the arithmetic's name the same functions.
/// They are two types because this one is what a host is handed and hands back
/// ([`Signer::digest_algorithm`]), and the other is a leaf crate's own.
impl From<DigestAlgorithm> for tinker_pdf_crypto::DigestAlgorithm {
    fn from(digest: DigestAlgorithm) -> Self {
        match digest {
            DigestAlgorithm::Sha1 => Self::Sha1,
            DigestAlgorithm::Sha224 => Self::Sha224,
            DigestAlgorithm::Sha256 => Self::Sha256,
            DigestAlgorithm::Sha384 => Self::Sha384,
            DigestAlgorithm::Sha512 => Self::Sha512,
            DigestAlgorithm::Sha512_224 => Self::Sha512_224,
            DigestAlgorithm::Sha512_256 => Self::Sha512_256,
            DigestAlgorithm::Sha3_256 => Self::Sha3_256,
            DigestAlgorithm::Sha3_384 => Self::Sha3_384,
            DigestAlgorithm::Sha3_512 => Self::Sha3_512,
            DigestAlgorithm::Shake256 => Self::Shake256,
        }
    }
}

impl From<tinker_pdf_crypto::DigestAlgorithm> for DigestAlgorithm {
    fn from(digest: tinker_pdf_crypto::DigestAlgorithm) -> Self {
        use tinker_pdf_crypto::DigestAlgorithm as Computed;
        match digest {
            Computed::Sha1 => Self::Sha1,
            Computed::Sha224 => Self::Sha224,
            Computed::Sha256 => Self::Sha256,
            Computed::Sha384 => Self::Sha384,
            Computed::Sha512 => Self::Sha512,
            Computed::Sha512_224 => Self::Sha512_224,
            Computed::Sha512_256 => Self::Sha512_256,
            Computed::Sha3_256 => Self::Sha3_256,
            Computed::Sha3_384 => Self::Sha3_384,
            Computed::Sha3_512 => Self::Sha3_512,
            Computed::Shake256 => Self::Shake256,
        }
    }
}

/// The digest of `spans` of `bytes`, or `None` if any span falls outside them.
///
/// Returning `None` rather than digesting what fits is the whole point: a
/// digest over less than a signature covers is a number that looks like an
/// answer and is not one.
#[must_use]
pub fn digest_spans(
    bytes: &[u8],
    spans: &[Range<u64>],
    algorithm: DigestAlgorithm,
) -> Option<Vec<u8>> {
    SpanDigests::new(bytes).digest(spans, algorithm)
}

/// [`digest_spans`] of one file for the ranges of many signatures, each digested
/// once for an algorithm.
///
/// Every `/ByteRange` begins where the file does, and those of a document that
/// was signed again and again each go on to about where the next one was added
/// (7.5.6). So the state of a digest at the end of a range's first span is kept,
/// and the next range goes on from there: asked for in the order in which those
/// spans end, all of them together go through the file once.
#[derive(Clone, Debug)]
pub struct SpanDigests<'b> {
    bytes: &'b [u8],
    /// The digests so far, each by its algorithm and the spans it is of.
    known: HashMap<(DigestAlgorithm, Vec<Range<u64>>), Vec<u8>>,
    /// For each algorithm, how much of the file's start is in the state beside it.
    begun: Vec<(DigestAlgorithm, usize, Hasher)>,
    digested: u64,
}

impl<'b> SpanDigests<'b> {
    /// Nothing of `bytes` digested yet.
    #[must_use]
    pub fn new(bytes: &'b [u8]) -> SpanDigests<'b> {
        SpanDigests {
            bytes,
            known: HashMap::new(),
            begun: Vec::new(),
            digested: 0,
        }
    }

    /// The digest of `spans`, or `None` if any falls outside the file.
    #[must_use]
    pub fn digest(&mut self, spans: &[Range<u64>], algorithm: DigestAlgorithm) -> Option<Vec<u8>> {
        let (first, rest) = spans.split_first()?;
        // Collect before hashing, so a span that does not fit is discovered before
        // any of the document has been fed to the hasher.
        let head = self.piece(first)?;
        let mut pieces = Vec::with_capacity(rest.len());
        for span in rest {
            pieces.push(self.piece(span)?);
        }
        let of = (algorithm, spans.to_vec());
        if let Some(known) = self.known.get(&of) {
            return Some(known.clone());
        }

        let mut hasher = if first.start == 0 {
            self.start(head, algorithm)
        } else {
            let mut hasher = tinker_pdf_crypto::DigestAlgorithm::from(algorithm).hasher();
            self.feed(&mut hasher, head);
            hasher
        };
        for piece in pieces {
            self.feed(&mut hasher, piece);
        }
        let digest = hasher.finish().as_bytes().to_vec();
        self.known.insert(of, digest.clone());
        Some(digest)
    }

    /// How many bytes have been digested in all.
    #[must_use]
    pub fn digested(&self) -> u64 {
        self.digested
    }

    fn piece(&self, span: &Range<u64>) -> Option<&'b [u8]> {
        let start = usize::try_from(span.start).ok()?;
        let end = usize::try_from(span.end).ok()?;
        self.bytes.get(start..end)
    }

    /// The state after `head`, with which the file begins.
    fn start(&mut self, head: &[u8], algorithm: DigestAlgorithm) -> Hasher {
        let is_its = |(of, _, _): &(DigestAlgorithm, usize, Hasher)| *of == algorithm;
        let begun = self.begun.iter().position(is_its);
        let begun = begun.map(|at| self.begun.swap_remove(at));
        let begun = begun.filter(|(_, len, _)| *len <= head.len());
        let (from, mut hasher) = begun.map_or_else(
            || {
                (
                    0,
                    tinker_pdf_crypto::DigestAlgorithm::from(algorithm).hasher(),
                )
            },
            |(_, len, hasher)| (len, hasher),
        );
        self.feed(&mut hasher, head.get(from..).unwrap_or_default());
        self.begun.push((algorithm, head.len(), hasher.clone()));
        hasher
    }

    fn feed(&mut self, hasher: &mut Hasher, piece: &[u8]) {
        hasher.update(piece);
        self.digested = self.digested.saturating_add(piece.len() as u64);
    }
}

/// Why a [`Signer`] declined to sign.
///
/// A refusal is not an engine error — the host said no, for a reason only the
/// host knows (a locked token, a cancelled prompt, an expired certificate) —
/// so it carries the host's own words rather than a variant this crate
/// invented for it.
///
/// Remedy: ask the host's signer why: the key, its card or its service did not
/// sign.
/// What a person reads who took their card out too soon:
///
/// ```
/// use tinker_pdf_cos::{SignError, SignRefused};
///
/// let refused = SignRefused::new("the card was taken out");
/// let told = match SignError::SignerRefused(refused) {
///     SignError::SignerRefused(refused) => format!("Nothing is signed: {}.", refused.reason),
///     other => other.to_string(),
/// };
/// assert_eq!(told, "Nothing is signed: the card was taken out.");
/// ```
#[cfg(feature = "signing")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignRefused {
    /// What the host wants the caller told.
    pub reason: String,
}

#[cfg(feature = "signing")]
impl core::fmt::Display for SignRefused {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.reason)
    }
}

#[cfg(feature = "signing")]
impl std::error::Error for SignRefused {}

#[cfg(feature = "signing")]
impl SignRefused {
    /// A refusal with `reason` as its explanation.
    pub fn new(reason: impl Into<String>) -> SignRefused {
        SignRefused {
            reason: reason.into(),
        }
    }
}

/// The host's signing key, held by the host.
///
/// The engine hands over a digest and receives finished CMS bytes: for
/// `adbe.pkcs7.detached` that is a DER `SignedData` with no encapsulated
/// content whose `messageDigest` signed attribute is the digest given here.
/// The engine never sees a private key, never parses one, and never needs a
/// random number to do its half.
///
/// A card that signs once it is unlocked, asked before it is and after:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor, WriteMode, WriteOptions};
/// use tinker_pdf_cos::{DigestAlgorithm, SignError, SignRefused, Signer};
/// use tinker_pdf_cos::{SigningRequest, SigningTarget};
///
/// struct Card {
///     is_unlocked: bool,
/// }
///
/// impl Signer for Card {
///     fn digest_algorithm(&self) -> DigestAlgorithm {
///         DigestAlgorithm::Sha256
///     }
///
///     fn sign(&self, digest: &[u8]) -> Result<Vec<u8>, SignRefused> {
///         if !self.is_unlocked {
///             return Err(SignRefused::new("the card is locked"));
///         }
///         Ok(signed_data(digest)) // CMS, which the card's own library makes.
///     }
/// }
/// # fn signed_data(_: &[u8]) -> Vec<u8> {
/// #     vec![0x30, 0x03, 0x02, 0x01, 0x01]
/// # }
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # let options = WriteOptions { mode: WriteMode::Incremental, ..WriteOptions::default() };
/// let mut sign = |is_unlocked: bool| {
///     let target = SigningTarget::NewInvisibleField { name: "Approval".to_string() };
///     editor.save_signed(&options, &SigningRequest::new(target, &Card { is_unlocked }))
/// };
/// assert_eq!(sign(false), Err(SignError::SignerRefused(SignRefused::new("the card is locked"))));
/// assert!(sign(true)?.starts_with(b"%PDF-1.7"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[cfg(feature = "signing")]
pub trait Signer {
    /// Which digest the host wants the covered bytes reduced with.
    ///
    /// Asked before the file is laid out, because it decides nothing about the
    /// layout — it is asked early so a host that cannot sign at all can say so
    /// before a document is serialised.
    fn digest_algorithm(&self) -> DigestAlgorithm;

    /// The CMS blob over `digest`, or the host's refusal.
    ///
    /// # Errors
    /// Whatever the host decides, carried verbatim.
    fn sign(&self, digest: &[u8]) -> Result<Vec<u8>, SignRefused>;
}

/// The host's timestamping authority, held by the host: the [`Signer`] of a
/// document timestamp (ISO 32000-2 12.8.5).
///
/// The engine performs no I/O, so it cannot ask an authority anything. It
/// hands over the digest of the covered bytes and receives an RFC 3161
/// `TimeStampToken` — a CMS `ContentInfo` whose `TSTInfo` stamps that digest —
/// which goes into `/Contents` exactly as returned. How the host reached the
/// authority (a `TimeStampReq` posted over HTTP, a local service, a fixture)
/// is the host's, and so is whether the authority deserves trust; the reader
/// asks that against the anchors its caller supplies, as it does for a
/// signature.
///
/// An authority that a host asks over its own connection, and what it says goes into the file as
/// it came:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor, WriteMode, WriteOptions};
/// use tinker_pdf_cos::{
///     DigestAlgorithm, SignRefused, SigningTarget, TimestampRequest, Timestamper,
/// };
///
/// struct Authority {
///     address: String,
/// }
/// # impl Authority {
/// #     fn post(&self, _digest: &[u8]) -> Option<Vec<u8>> {
/// #         self.address.starts_with("https://").then(|| b"\x30\x03 a token".to_vec())
/// #     }
/// # }
///
/// impl Timestamper for Authority {
///     fn digest_algorithm(&self) -> DigestAlgorithm {
///         DigestAlgorithm::Sha256
///     }
///
///     fn timestamp(&self, digest: &[u8]) -> Result<Vec<u8>, SignRefused> {
///         self.post(digest).ok_or_else(|| SignRefused::new("the authority did not answer"))
///     }
/// }
///
/// # let mut builder = DocumentBuilder::with_version(2, 0);
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # let options = WriteOptions { mode: WriteMode::Incremental, ..WriteOptions::default() };
/// let authority = Authority { address: "https://time.example.org/".to_string() };
/// let target = SigningTarget::NewInvisibleField { name: "Stamp".to_string() };
/// let file = editor.save_timestamped(&options, &TimestampRequest::new(target, &authority))?;
///
/// let stamped = DocumentEditor::new(Arc::new(CosDocument::open(file)?));
/// let token = stamped.object_at("/Root/AcroForm/Fields/0/V/Contents")?;
/// assert!(token.as_string().is_some_and(|token| token.bytes.starts_with(b"\x30\x03 a token")));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[cfg(feature = "signing")]
pub trait Timestamper {
    /// Which digest the authority is to stamp the covered bytes under: the
    /// `TimeStampReq`'s `messageImprint.hashAlgorithm`.
    fn digest_algorithm(&self) -> DigestAlgorithm;

    /// The token over `digest`, or the host's refusal.
    ///
    /// # Errors
    /// Whatever the host decides — an authority that did not answer, a
    /// `PKIStatus` that was not `granted` — carried verbatim.
    fn timestamp(&self, digest: &[u8]) -> Result<Vec<u8>, SignRefused>;
}

/// What a caller supplies to add a document timestamp on save
/// ([`crate::DocumentEditor::save_timestamped`]).
///
/// `#[non_exhaustive]` so that a field can join it without a break; build one
/// with [`TimestampRequest::new`] and set what differs.
///
/// A time says nothing of who signed, so that it is not drawn on a page:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     CosDocument, DigestAlgorithm, DocumentBuilder, DocumentEditor, Rect, SignRefused,
/// #     SignatureAppearance, Timestamper, WriteMode, WriteOptions,
/// # };
/// use tinker_pdf_cos::{SignError, SigningTarget, TimestampRequest};
///
/// # struct Authority;
/// # impl Timestamper for Authority {
/// #     fn digest_algorithm(&self) -> DigestAlgorithm {
/// #         DigestAlgorithm::Sha256
/// #     }
/// #     fn timestamp(&self, _: &[u8]) -> Result<Vec<u8>, SignRefused> {
/// #         Ok(vec![0x30, 0x03, 0x02, 0x01, 0x01])
/// #     }
/// # }
/// # let authority = Authority;
/// # let mut builder = DocumentBuilder::with_version(2, 0);
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # let options = WriteOptions { mode: WriteMode::Incremental, ..WriteOptions::default() };
/// # let rect = Rect { x0: 20.0, y0: 20.0, x1: 120.0, y1: 60.0 };
/// # let (name, appearance) = ("Stamp".to_string(), SignatureAppearance::new());
/// let seen = SigningTarget::NewVisibleField { name: name.clone(), page: 0, rect, appearance };
/// let mut request = TimestampRequest::new(seen, &authority);
/// request.reserve = 32 * 1024;
/// let refused = editor.save_timestamped(&options, &request);
/// assert_eq!(refused, Err(SignError::VisibleTimestamp));
///
/// request.target = SigningTarget::NewInvisibleField { name };
/// assert!(editor.save_timestamped(&options, &request).is_ok());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[cfg(feature = "signing")]
#[non_exhaustive]
pub struct TimestampRequest<'a> {
    /// Where the timestamp goes: an existing empty signature field, or a new
    /// invisible one. A document timestamp is not drawn, so
    /// [`SigningTarget::NewVisibleField`] is refused.
    pub target: SigningTarget,
    /// The host's authority.
    pub timestamper: &'a dyn Timestamper,
    /// How many bytes to reserve for the token — the same rule as
    /// [`SigningRequest::reserve`]: a token that does not fit is
    /// [`SignError::ReserveTooSmall`], never a truncation.
    pub reserve: usize,
}

#[cfg(feature = "signing")]
impl<'a> TimestampRequest<'a> {
    /// A request with a 16 KiB reservation, which fits a token carrying its
    /// authority's certificate and a short chain.
    pub fn new(target: SigningTarget, timestamper: &'a dyn Timestamper) -> TimestampRequest<'a> {
        TimestampRequest {
            target,
            timestamper,
            reserve: 16 * 1024,
        }
    }
}

/// A [`Timestamper`] seen as the [`Signer`] the reservation and the seal are
/// written for: one digest in, one blob out.
#[cfg(feature = "signing")]
pub(crate) struct Stamp<'a>(pub(crate) &'a dyn Timestamper);

#[cfg(feature = "signing")]
impl Signer for Stamp<'_> {
    fn digest_algorithm(&self) -> DigestAlgorithm {
        self.0.digest_algorithm()
    }

    fn sign(&self, digest: &[u8]) -> Result<Vec<u8>, SignRefused> {
        self.0.timestamp(digest)
    }
}

/// Long-term validation material for a document's security store (ISO
/// 32000-2 12.8.4.3, the `/DSS`): the certificates, CRLs and OCSP responses a
/// host gathered, as DER, and the signatures they validate.
///
/// **Gathered by the host.** The engine performs no I/O, so it fetches no CRL
/// and asks no responder; it writes what it is handed, and nothing here is
/// parsed or judged — whether a response is fresh is a question with a clock
/// in it. [`crate::DocumentEditor::add_validation_data`] writes it.
///
/// What a reader needs to check a signature long after its certificate has run out, put beside
/// the signature it is for:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor};
/// use tinker_pdf_cos::{parse_date, ValidationData};
///
/// # let mut builder = DocumentBuilder::with_version(2, 0);
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # let (certificate, response) = (b"\x30\x01\x01".to_vec(), b"\x30\x01\x02".to_vec());
/// # let contents = b"\x30\x01\x03".to_vec();
/// let mut gathered = ValidationData::new();
/// gathered.certificates.push(certificate);
/// gathered.ocsp_responses.push(response);
/// gathered.signatures.push(contents);
/// gathered.gathered_at = parse_date("D:20260301090000Z");
/// assert!(editor.add_validation_data(&gathered));
/// let responses = editor.object_at("/Root/DSS/OCSPs")?;
/// assert_eq!(responses.as_array().map(|all| all.len()), Some(1));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[cfg(feature = "signing")]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct ValidationData {
    /// Certificates, each a DER `Certificate`: `/Certs`.
    pub certificates: Vec<Vec<u8>>,
    /// Certificate revocation lists, each a DER `CertificateList`: `/CRLs`.
    pub crls: Vec<Vec<u8>>,
    /// OCSP responses, each a DER `OCSPResponse`: `/OCSPs`.
    pub ocsp_responses: Vec<Vec<u8>>,
    /// The signatures this material validates, each by its `/Contents`
    /// bytes as read. Each gets a `/VRI` entry, keyed by
    /// [`validation_key`], naming exactly this material.
    pub signatures: Vec<Vec<u8>>,
    /// `/TU` on those entries: when the host gathered the material.
    /// Supplied, never read from a clock. One with a field out of the range a
    /// date has digits for (7.9.4) is refused.
    pub gathered_at: Option<Date>,
}

#[cfg(feature = "signing")]
impl ValidationData {
    /// Nothing yet.
    #[must_use]
    pub fn new() -> ValidationData {
        ValidationData::default()
    }
}

/// The `/VRI` key a signature's validation material is filed under: the
/// SHA-1 of its `/Contents` bytes as uppercase hexadecimal (ETSI EN 319 142-1
/// §5.4.2.2).
///
/// Over the string exactly as stored, the reservation's zero fill included,
/// which is what iText and PDFBox hash for a signature; iText re-encodes a
/// document timestamp's token first and so files one under a different key.
/// One function, used by the writer and by the reader's
/// `Signature::validation_key`, so the two cannot disagree.
#[must_use]
pub fn validation_key(contents: &[u8]) -> String {
    sha1::sha1(contents)
        .iter()
        .map(|byte| format!("{byte:02X}"))
        .collect()
}

/// What a certifying signature permits afterwards (12.8.2.2, `/DocMDP` `/P`).
///
/// A named enum rather than the integer the file carries, because `/P 0` and
/// `/P 4` are writable and mean nothing, and because "level 2" says less at a
/// call site than what level 2 allows.
///
/// Only one signature in a document may certify it, and it must be the first.
///
/// A form that its author signs, and that others may fill in and sign and change in no other way:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     CosDocument, DigestAlgorithm, DocumentBuilder, DocumentEditor, SignRefused, Signer,
/// #     SigningTarget, WriteMode, WriteOptions,
/// # };
/// use tinker_pdf_cos::{Certification, SigningRequest};
///
/// # struct Card;
/// # impl Signer for Card {
/// #     fn digest_algorithm(&self) -> DigestAlgorithm {
/// #         DigestAlgorithm::Sha256
/// #     }
/// #     fn sign(&self, _: &[u8]) -> Result<Vec<u8>, SignRefused> {
/// #         Ok(vec![0x30, 0x03, 0x02, 0x01, 0x01])
/// #     }
/// # }
/// # let card = Card;
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # let options = WriteOptions { mode: WriteMode::Incremental, ..WriteOptions::default() };
/// # let target = SigningTarget::NewInvisibleField { name: "Author".to_string() };
/// let mut request = SigningRequest::new(target, &card);
/// request.certification = Some(Certification::FormFillAndSigning);
/// let signed = CosDocument::open(editor.save_signed(&options, &request)?)?;
///
/// let signed = DocumentEditor::new(Arc::new(signed));
/// let permitted = signed.object_at("/Root/Perms/DocMDP/Reference/0/TransformParams/P")?;
/// let permitted = permitted.as_int().and_then(Certification::from_level);
/// assert_eq!(permitted, Some(Certification::FormFillAndSigning));
/// assert_eq!(Certification::FormFillAndSigning.level(), 2);
/// assert_eq!(Certification::from_level(4), None);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Certification {
    /// `/P 1`: no change at all is permitted after signing.
    NoChanges,
    /// `/P 2`: filling in form fields and adding signatures.
    FormFillAndSigning,
    /// `/P 3`: and creating, deleting or modifying annotations.
    FormFillSigningAndAnnotations,
}

impl Certification {
    /// The `/P` value.
    #[must_use]
    pub fn level(self) -> u8 {
        match self {
            Certification::NoChanges => 1,
            Certification::FormFillAndSigning => 2,
            Certification::FormFillSigningAndAnnotations => 3,
        }
    }

    /// The certification `/P` names, or `None` for a value 12.8.2.2 does not
    /// define — which is a document saying something meaningless rather than
    /// something strict, and is reported as such rather than rounded to 1.
    #[must_use]
    pub fn from_level(level: i64) -> Option<Certification> {
        match level {
            1 => Some(Certification::NoChanges),
            2 => Some(Certification::FormFillAndSigning),
            3 => Some(Certification::FormFillSigningAndAnnotations),
            _ => None,
        }
    }
}

/// Which form fields a signature locks (12.8.2.4, `/FieldMDP`).
///
/// Which fields a signature leaves open for whoever signs next:
///
/// ```
/// use tinker_pdf_cos::FieldLock;
///
/// let theirs = ["witness.name".to_string(), "witness.date".to_string()];
/// let lock = FieldLock::Exclude(theirs.to_vec());
/// let fields = ["tenant.name", "witness.name", "rent"];
/// let open: Vec<&str> = fields.into_iter().filter(|field| !lock.locks(field)).collect();
/// assert_eq!(open, ["witness.name"]);
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FieldLock {
    /// `/Action /All` — every field in the document.
    All,
    /// `/Action /Include` — only the named fields.
    Include(Vec<String>),
    /// `/Action /Exclude` — every field except the named ones.
    Exclude(Vec<String>),
}

impl FieldLock {
    /// Whether `field`, named as 12.7.3.2 qualifies it, is locked.
    #[must_use]
    pub fn locks(&self, field: &str) -> bool {
        match self {
            FieldLock::All => true,
            FieldLock::Include(names) => names.iter().any(|name| name == field),
            FieldLock::Exclude(names) => !names.iter().any(|name| name == field),
        }
    }
}

/// Where the signature goes.
///
/// `#[non_exhaustive]` since [`SigningTarget::NewVisibleField`] arrived, and
/// `Eq` gone with it: that variant carries a rectangle, which is four `f64`s.
/// Both are breaks and were taken together, once, rather than the second
/// waiting for the next variant.
///
/// A form that has a place for a signature, which it is signed in once and no more:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     CosDocument, DigestAlgorithm, DocumentBuilder, DocumentEditor, NewField, NewFieldKind,
/// #     Rect, SignRefused, Signer, WriteMode, WriteOptions,
/// # };
/// use tinker_pdf_cos::{SignError, SigningRequest, SigningTarget};
///
/// # struct Card;
/// # impl Signer for Card {
/// #     fn digest_algorithm(&self) -> DigestAlgorithm {
/// #         DigestAlgorithm::Sha256
/// #     }
/// #     fn sign(&self, _: &[u8]) -> Result<Vec<u8>, SignRefused> {
/// #         Ok(vec![0x30, 0x03, 0x02, 0x01, 0x01])
/// #     }
/// # }
/// # let card = Card;
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # let rect = Rect { x0: 20.0, y0: 20.0, x1: 120.0, y1: 60.0 };
/// # editor.add_field(&NewField::new("Tenant", NewFieldKind::Signature { page: 0, rect }))?;
/// # let options = WriteOptions { mode: WriteMode::Incremental, ..WriteOptions::default() };
/// let place = |name: &str| SigningTarget::Field(name.to_string());
/// let file = editor.save_signed(&options, &SigningRequest::new(place("Tenant"), &card))?;
///
/// let mut signed = DocumentEditor::new(Arc::new(CosDocument::open(file)?));
/// let mut refused =
///     |name: &str| signed.save_signed(&options, &SigningRequest::new(place(name), &card)).err();
/// assert_eq!(refused("Tenant"), Some(SignError::FieldAlreadySigned("Tenant".to_string())));
/// assert_eq!(refused("Landlord"), Some(SignError::NoSuchField("Landlord".to_string())));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[cfg(feature = "signing")]
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum SigningTarget {
    /// An existing, empty `/FT /Sig` field, by its fully qualified name.
    ///
    /// Refused if the field is already signed, because overwriting a signature
    /// destroys evidence and the caller almost certainly meant to add one.
    /// The field keeps whatever appearance it already has.
    Field(String),
    /// A new invisible signature field, added to the first page.
    ///
    /// Invisible because its `/Rect` is zero, for a caller that wants the
    /// signature and not a seal on the page. Its `/F 132` is Print and
    /// Locked (12.5.3 Table 165, bits 3 and 8) — the convention invisible
    /// signatures carry — and neither the hidden nor the no-view bit: the
    /// empty rectangle alone is what hides it.
    NewInvisibleField {
        /// The field's `/T`.
        name: String,
    },
    /// A new signature field that **draws**: a widget in `rect` on `page`
    /// whose normal appearance shows who signed, when, why and where — the
    /// request's own [`SigningRequest::name`], [`SigningRequest::signed_at`],
    /// [`SigningRequest::reason`] and [`SigningRequest::location`] — and
    /// images beside them, as [`SignatureAppearance`] lays them out (12.7.4.5,
    /// 12.5.5).
    ///
    /// The text is taken from the request rather than supplied separately so
    /// that the seal cannot say something the signature dictionary does not.
    /// The appearance is an object of the same incremental update as the
    /// signature, so the `/ByteRange` covers it: changing what the seal shows
    /// afterwards is a modification the signature detects.
    NewVisibleField {
        /// The field's `/T`.
        name: String,
        /// The zero-based page the widget goes on.
        page: u32,
        /// Where on that page, in default user space.
        rect: crate::pages::Rect,
        /// What the appearance draws, and where in the rectangle.
        appearance: SignatureAppearance,
    },
}

/// What a visible signature's appearance draws, and where in its rectangle
/// ([`SigningTarget::NewVisibleField`]).
///
/// The rectangle is shared out from its sides. The logo takes a quarter of it,
/// across or down as its place is; then the image, or the name that stands for
/// one, two fifths of the width that is left or half of the height; and what
/// is written has the rest, at the largest size up to twelve points that holds
/// all of it. What nothing is written beside has the room to itself.
///
/// A seal on the first page: a drawn signature above the name and the day, with nothing before
/// either that says what it is.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     parse_date, CosDocument, DigestAlgorithm, DocumentBuilder, DocumentEditor, Rect,
/// #     SignRefused, Signer, SigningRequest, WriteMode, WriteOptions,
/// # };
/// use tinker_pdf_cos::SigningTarget;
/// use tinker_pdf_cos::{SignatureAppearance, SignatureImage, SignatureLine, SignaturePlace};
///
/// # struct Card;
/// # impl Signer for Card {
/// #     fn digest_algorithm(&self) -> DigestAlgorithm {
/// #         DigestAlgorithm::Sha256
/// #     }
/// #     fn sign(&self, _: &[u8]) -> Result<Vec<u8>, SignRefused> {
/// #         Ok(vec![0x30, 0x03, 0x02, 0x01, 0x01])
/// #     }
/// # }
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// let ink = SignatureImage::Gray8 { width: 2, height: 1, data: vec![0, 255] };
/// let mut appearance = SignatureAppearance::with_image(ink);
/// appearance.image_place = SignaturePlace::Above;
/// appearance.lines = vec![SignatureLine::Name, SignatureLine::Date];
/// appearance.labels = false;
///
/// let rect = Rect { x0: 20.0, y0: 20.0, x1: 140.0, y1: 70.0 };
/// let name = "Approval".to_string();
/// let target = SigningTarget::NewVisibleField { name, page: 0, rect, appearance };
/// # let mut request = SigningRequest::new(target, &Card);
/// # request.name = Some("Ada Weaver".to_string());
/// # request.signed_at = parse_date("D:20260301090000Z");
/// # let options = WriteOptions { mode: WriteMode::Incremental, ..WriteOptions::default() };
/// let file = editor.save_signed(&options, &request)?;
/// let signed = DocumentEditor::new(Arc::new(CosDocument::open(file)?));
/// assert!(signed.object_at("/Root/AcroForm/Fields/0/AP/N")?.as_stream().is_some());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[cfg(feature = "signing")]
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct SignatureAppearance {
    /// An image — a handwritten signature, a portrait, a seal — drawn as large
    /// as its part holds it, its aspect ratio kept.
    pub image: Option<SignatureImage>,
    /// Where the image stands to what is written: [`SignaturePlace::Left`],
    /// unless the caller says otherwise.
    pub image_place: SignaturePlace,
    /// Where there is no image, whether [`SigningRequest::name`] is drawn in
    /// its place, as large as it fits there. A name does not stand behind the
    /// text: there it stands to the left of it.
    pub large_name: bool,
    /// A second image, drawn as the first is: the emblem of a company, say.
    pub logo: Option<SignatureImage>,
    /// Where the logo stands to all the rest: [`SignaturePlace::Behind`],
    /// unless the caller says otherwise.
    pub logo_place: SignaturePlace,
    /// What is written, in this order and a line for each: the name, the
    /// date, the reason and the place, unless the caller says otherwise. What
    /// the request does not state has no line.
    pub lines: Vec<SignatureLine>,
    /// Whether each line says what it is, as in `Reason: I agree`, and the
    /// first what the whole is: `Digitally signed by Ada`. Without it a line is
    /// what the request states and no more.
    pub labels: bool,
    /// Whether the appearance is made of the layers that viewers before
    /// Acrobat 6 look for: a form called `FRM` with a blank `n0` in it, for
    /// the ground, and an `n2` that is all that is drawn. It looks as it does
    /// without them, and no viewer needs them that draws what a page says.
    pub layered: bool,
}

#[cfg(feature = "signing")]
impl SignatureAppearance {
    /// Text only.
    ///
    /// The name comes first, and no picture is beside it:
    ///
    /// ```
    /// # use tinker_pdf_cos::{SignatureAppearance, SignatureLine};
    /// let plain = SignatureAppearance::new();
    /// assert!(plain.image.is_none() && plain.logo.is_none());
    /// assert_eq!(plain.lines.first(), Some(&SignatureLine::Name));
    /// ```
    #[must_use]
    pub fn new() -> SignatureAppearance {
        SignatureAppearance {
            image: None,
            image_place: SignaturePlace::Left,
            large_name: false,
            logo: None,
            logo_place: SignaturePlace::Behind,
            lines: vec![
                SignatureLine::Name,
                SignatureLine::Date,
                SignatureLine::Reason,
                SignatureLine::Location,
            ],
            labels: true,
            layered: false,
        }
    }

    /// Text with `image` beside it.
    #[must_use]
    pub fn with_image(image: SignatureImage) -> SignatureAppearance {
        SignatureAppearance {
            image: Some(image),
            ..SignatureAppearance::new()
        }
    }
}

#[cfg(feature = "signing")]
impl Default for SignatureAppearance {
    fn default() -> SignatureAppearance {
        SignatureAppearance::new()
    }
}

/// Where in a visible signature an image stands ([`SignatureAppearance`]).
///
/// A signature over a pale emblem, and a portrait at its right:
///
/// ```
/// use tinker_pdf_cos::{SignatureAppearance, SignatureImage, SignaturePlace};
///
/// # let (portrait, emblem) = (vec![90; 4], vec![230; 4]);
/// let gray = |data| SignatureImage::Gray8 { width: 2, height: 2, data };
/// let mut seal = SignatureAppearance::with_image(gray(portrait));
/// seal.image_place = SignaturePlace::Right;
/// seal.logo = Some(gray(emblem));
/// assert_eq!(seal.logo_place, SignaturePlace::Behind); // Unless it is said otherwise.
/// ```
#[cfg(feature = "signing")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignaturePlace {
    /// To the left of the rest.
    Left,
    /// To its right.
    Right,
    /// Above it.
    Above,
    /// Below it.
    Below,
    /// Under it, over all of the room that the two have: the rest is drawn over
    /// it.
    Behind,
}

/// A line that a visible signature writes ([`SignatureAppearance::lines`]),
/// each of which is an entry of the signature's own dictionary.
///
/// What a seal writes, for one that is too small for all of it:
///
/// ```
/// use tinker_pdf_cos::{SignatureAppearance, SignatureLine};
///
/// let mut small = SignatureAppearance::new();
/// small.lines.retain(|line| matches!(line, SignatureLine::Name | SignatureLine::Date));
/// assert_eq!(small.lines, [SignatureLine::Name, SignatureLine::Date]);
/// ```
#[cfg(feature = "signing")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SignatureLine {
    /// [`SigningRequest::name`]. With labels it is there without a name too,
    /// and says that this is a signature.
    Name,
    /// [`SigningRequest::signed_at`], in the zone it states.
    Date,
    /// [`SigningRequest::reason`].
    Reason,
    /// [`SigningRequest::location`].
    Location,
    /// [`SigningRequest::contact`].
    Contact,
}

/// An image for a visible signature, as the caller has it.
///
/// The minimal editor-side counterpart of
/// [`crate::build::DocumentBuilder::add_image`]'s input: JPEG placed as it
/// is, never re-encoded, and eight-bit samples written as they are. Owned
/// rather than borrowed because it rides in a [`SigningTarget`], which has no
/// lifetime.
///
/// A picture as a camera made it, which stays the file that it is, or its samples:
///
/// ```
/// use tinker_pdf_cos::{jpeg_shape, SignatureImage};
///
/// let image = |file: &[u8], width: u32, samples: Vec<u8>| match jpeg_shape(file) {
///     Some(_) => SignatureImage::Jpeg(file.to_vec()),
///     None => {
///         let height = samples.len() as u32 / 3 / width;
///         SignatureImage::Rgb8 { width, height, data: samples }
///     }
/// };
/// let drawn = image(b"\x89PNG", 2, vec![0; 18]);
/// assert_eq!(drawn, SignatureImage::Rgb8 { width: 2, height: 3, data: vec![0; 18] });
/// ```
#[cfg(feature = "signing")]
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SignatureImage {
    /// JPEG bytes, placed as `/DCTDecode`; the size and component count are
    /// read from the frame header rather than taken on trust.
    Jpeg(Vec<u8>),
    /// Eight-bit greyscale, one byte a pixel, rows from the top.
    Gray8 {
        /// Width in pixels.
        width: u32,
        /// Height in pixels.
        height: u32,
        /// The samples: at least `width * height` of them.
        data: Vec<u8>,
    },
    /// Eight-bit RGB, three bytes a pixel, rows from the top.
    Rgb8 {
        /// Width in pixels.
        width: u32,
        /// Height in pixels.
        height: u32,
        /// The samples: at least `width * height * 3` of them.
        data: Vec<u8>,
    },
}

/// What a caller supplies to sign on save.
///
/// An approval that says who gave it, where, and why, and has room for a long chain of
/// certificates:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{CosDocument, DigestAlgorithm, DocumentBuilder, DocumentEditor};
/// # use tinker_pdf_cos::{Object, PdfString, SignRefused, Signer, WriteMode, WriteOptions};
/// use tinker_pdf_cos::{parse_date, SigningRequest, SigningTarget};
///
/// # struct Card;
/// # impl Signer for Card {
/// #     fn digest_algorithm(&self) -> DigestAlgorithm {
/// #         DigestAlgorithm::Sha256
/// #     }
/// #     fn sign(&self, _: &[u8]) -> Result<Vec<u8>, SignRefused> {
/// #         Ok(vec![0x30, 0x03, 0x02, 0x01, 0x01])
/// #     }
/// # }
/// # let card = Card;
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// let target = SigningTarget::NewInvisibleField { name: "Approval".to_string() };
/// let mut request = SigningRequest::new(target, &card);
/// request.name = Some("Ada Weaver".to_string());
/// request.reason = Some("I have read it".to_string());
/// request.location = Some("Leeds".to_string());
/// request.signed_at = parse_date("D:20260301090000Z");
/// request.reserve = 48 * 1024;
///
/// let options = WriteOptions { mode: WriteMode::Incremental, ..WriteOptions::default() };
/// let file = editor.save_signed(&options, &request)?;
/// let signed = DocumentEditor::new(Arc::new(CosDocument::open(file)?));
/// let reason = signed.object_at("/Root/AcroForm/Fields/0/V/Reason")?;
/// assert_eq!(reason, Object::String(PdfString::literal(b"I have read it".to_vec())));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[cfg(feature = "signing")]
pub struct SigningRequest<'a> {
    /// Where the signature goes.
    pub target: SigningTarget,
    /// The host's key.
    pub signer: &'a dyn Signer,
    /// How many bytes to reserve for the CMS blob.
    ///
    /// The reservation cannot grow after the file is laid out — every offset
    /// in the cross-reference table would move — so a blob that does not fit
    /// is [`SignError::ReserveTooSmall`] and never a truncation. The corpus's
    /// blobs run from 1 919 to 33 680 bytes, so a caller with no better
    /// information should reserve generously; the unused remainder costs two
    /// hexadecimal digits a byte and nothing else.
    pub reserve: usize,
    /// `/SubFilter` (12.8.3). `adbe.pkcs7.detached` unless the host says
    /// otherwise; whatever is written here must match what the signer returns.
    pub sub_filter: String,
    /// `/Reason`.
    pub reason: Option<String>,
    /// `/Location`.
    pub location: Option<String>,
    /// `/Name` — who the signer claims to be.
    pub name: Option<String>,
    /// `/ContactInfo`.
    pub contact: Option<String>,
    /// `/M`, the signing time. Supplied, never read from a clock.
    pub signed_at: Option<Date>,
    /// Certify the document (12.8.2.2) rather than merely sign it.
    ///
    /// A certifying signature says what later revisions are allowed to change.
    /// Only the first signature in a document may certify it, and setting this
    /// also writes the catalog's `/Perms /DocMDP`, which is what makes the
    /// claim discoverable without walking every field.
    pub certification: Option<Certification>,
    /// Lock form fields against later change (12.8.2.4).
    pub field_lock: Option<FieldLock>,
}

#[cfg(feature = "signing")]
impl<'a> SigningRequest<'a> {
    /// A request with `adbe.pkcs7.detached`, no metadata and a 16 KiB
    /// reservation, which fits every CMS blob in the fetched corpora bar one.
    pub fn new(target: SigningTarget, signer: &'a dyn Signer) -> SigningRequest<'a> {
        SigningRequest {
            target,
            signer,
            reserve: 16 * 1024,
            sub_filter: "adbe.pkcs7.detached".to_string(),
            reason: None,
            location: None,
            name: None,
            contact: None,
            signed_at: None,
            certification: None,
            field_lock: None,
        }
    }
}

/// Why a signing save produced no file.
///
/// `#[non_exhaustive]` from the visible-signature commit on, which added
/// three variants and took the break once.
///
/// A signature that turned out longer than the room kept for it, and is asked for again with
/// enough:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     CosDocument, DigestAlgorithm, DocumentBuilder, DocumentEditor, SignRefused, Signer,
/// #     WriteMode, WriteOptions,
/// # };
/// use tinker_pdf_cos::{SignError, SigningRequest, SigningTarget};
///
/// # struct Card;
/// # impl Signer for Card {
/// #     fn digest_algorithm(&self) -> DigestAlgorithm {
/// #         DigestAlgorithm::Sha256
/// #     }
/// #     fn sign(&self, _: &[u8]) -> Result<Vec<u8>, SignRefused> {
/// #         Ok(vec![0x30; 20_000])
/// #     }
/// # }
/// # let card = Card;
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # let options = WriteOptions { mode: WriteMode::Incremental, ..WriteOptions::default() };
/// let target = SigningTarget::NewInvisibleField { name: "Approval".to_string() };
/// let mut request = SigningRequest::new(target, &card);
/// let mut signed = editor.save_signed(&options, &request);
/// if let Err(SignError::ReserveTooSmall { needed, reserved }) = signed {
///     assert_eq!((needed, reserved), (20_000, 16 * 1024));
///     request.reserve = needed;
///     signed = editor.save_signed(&options, &request);
/// }
/// assert!(signed.is_ok());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[cfg(feature = "signing")]
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SignError {
    /// Signing needs [`crate::WriteMode::Incremental`]: a rewrite renumbers
    /// and relocates objects, so it cannot preserve a signature already in the
    /// file, and a signature over a rewrite of a signed document would assert
    /// something about bytes that no longer exist.
    ///
    /// Remedy: ask for an update (`WriteMode::Incremental`).
    NotIncremental,
    /// [`SigningTarget::Field`] named a field the document does not have.
    ///
    /// Remedy: name a field that the document has, or have a new one made with
    /// `SigningTarget::NewInvisibleField`.
    NoSuchField(String),
    /// The named field is not a signature field.
    ///
    /// Remedy: name a signature field, or have a new one made with
    /// `SigningTarget::NewInvisibleField`.
    NotASignatureField(String),
    /// The named field already carries a signature.
    ///
    /// Remedy: sign another field: a second signature goes in one of its own.
    FieldAlreadySigned(String),
    /// [`SigningTarget::NewInvisibleField`] on a document with no page to put
    /// the widget on.
    ///
    /// Remedy: add a page first (`DocumentEditor::insert_page`).
    NoPages,
    /// [`SigningTarget::NewVisibleField`] named a page the document does not
    /// have.
    ///
    /// Remedy: name a page that the document has. Pages count from 0.
    NoSuchPage(u32),
    /// [`SigningTarget::NewVisibleField`]'s rectangle has no area, or a
    /// coordinate that is not a number: there is nowhere to draw the seal.
    ///
    /// Remedy: give a rectangle whose sides are finite numbers and not alike.
    RectUnusable,
    /// The [`SignatureImage`] does not describe an image: a JPEG whose frame
    /// header cannot be read, a zero dimension, or fewer samples than the
    /// dimensions promise. Refused rather than drawn as a placeholder, because
    /// what a seal shows is part of what is signed.
    ///
    /// Remedy: give a whole JPEG, or as many samples as the picture's width and
    /// height ask for.
    ImageUnusable,
    /// [`SigningRequest::signed_at`] has a field out of the range a date has
    /// digits for (7.9.4), such as a thirteenth month. Refused rather than
    /// signed without it, because what a signature says of its time is part of
    /// what is signed.
    ///
    /// Remedy: give a date that the calendar has, or none.
    DateUnusable,
    /// The CMS blob the signer returned does not fit the reservation. The
    /// alternative is a truncated signature, which is a file that looks signed
    /// and is not.
    ///
    /// Remedy: reserve more bytes, at least as many as the error says were
    /// given.
    ReserveTooSmall {
        /// How many bytes the blob needs.
        needed: usize,
        /// How many were reserved.
        reserved: usize,
    },
    /// The host declined.
    SignerRefused(SignRefused),
    /// A document timestamp was asked to draw: [`SigningTarget::NewVisibleField`]
    /// on a [`TimestampRequest`]. A timestamp says when the covered bytes
    /// existed and nothing about who signed them, so there is no seal to
    /// draw that would not claim more than it is.
    ///
    /// Remedy: put the timestamp in an invisible field.
    VisibleTimestamp,
    /// The digest could not be taken, which means the layout produced a
    /// `/ByteRange` that does not fit its own file. A bug here rather than in
    /// the document, and refusing beats signing something unknown.
    ///
    /// Remedy: report it with the document: the fault is the engine's.
    RangeDoesNotFit,
}

#[cfg(feature = "signing")]
impl std::fmt::Display for SignError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SignError::NotIncremental => f.write_str("signing requires an incremental save"),
            SignError::NoSuchField(name) => write!(f, "no field named {name:?}"),
            SignError::NotASignatureField(name) => write!(f, "{name:?} is not a signature field"),
            SignError::FieldAlreadySigned(name) => write!(f, "{name:?} is already signed"),
            SignError::NoPages => f.write_str("the document has no page to place a field on"),
            SignError::NoSuchPage(page) => write!(f, "no page {page} to place the field on"),
            SignError::RectUnusable => f.write_str("the signature's rectangle has no area"),
            SignError::ImageUnusable => f.write_str("the signature image is not an image"),
            SignError::DateUnusable => f.write_str("the signing time is no date"),
            SignError::ReserveTooSmall { needed, reserved } => write!(
                f,
                "the signature needs {needed} bytes and {reserved} were reserved"
            ),
            SignError::SignerRefused(refusal) => {
                write!(f, "the signer refused: {}", refusal.reason)
            }
            SignError::VisibleTimestamp => {
                f.write_str("a document timestamp is not drawn; its field must be invisible")
            }
            SignError::RangeDoesNotFit => {
                f.write_str("the computed byte range does not fit the file")
            }
        }
    }
}

#[cfg(feature = "signing")]
impl std::error::Error for SignError {}

/// `date` as a signature states it (7.9.4), `D:YYYYMMDDHHmmSSOHH'mm`: 2.0's
/// spelling, without a closing apostrophe, whatever the document's version.
/// `None` where a field is out of the range the string has digits for.
#[cfg(feature = "signing")]
pub(crate) fn stated_date(date: Date) -> Option<String> {
    pdf_date(&date, (2, 0))
}

/// The same instant as a person reads it on a seal: `2026-09-26 14:05:09
/// +01:00`, `Z` for UTC, and no zone at all where the date gives none —
/// the same three cases [`stated_date`] writes, so the seal and `/M` cannot
/// disagree about which zone was meant.
#[cfg(feature = "signing")]
#[must_use]
pub(crate) fn display_date(date: Date) -> String {
    let mut out = format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        date.year, date.month, date.day, date.hour, date.minute, date.second
    );
    match date.utc_offset_minutes {
        Some(0) => out.push('Z'),
        Some(offset) => {
            let sign = if offset < 0 { '-' } else { '+' };
            let magnitude = offset.unsigned_abs();
            out.push_str(&format!(
                " {sign}{:02}:{:02}",
                magnitude / 60,
                magnitude % 60
            ));
        }
        None => {}
    }
    out
}

/// A signature dictionary serialised with its `/Contents` and `/ByteRange`
/// reserved, and the offsets of both within it.
///
/// Serialised here rather than through [`crate::write::write_dict`] for one
/// reason that decides it: the writer cannot report where inside its output a
/// particular value landed, and patching by searching the finished file for a
/// run of zeros would find the first plausible match rather than the right
/// one. A signature dictionary is names, text strings, an integer array and a
/// hexadecimal string — a shape small enough to own.
///
/// It is also the object only part of which is encrypted. 7.6.2 exempts a
/// signature dictionary's `/Contents` and nothing else of it, so its text goes
/// through the cipher here ([`Writing`]) and the reservation past it.
pub(crate) struct Reserved {
    pub(crate) bytes: Vec<u8>,
    pub(crate) contents_at: usize,
    pub(crate) contents_len: usize,
    pub(crate) byte_range_at: usize,
    pub(crate) byte_range_len: usize,
}

/// The widest `/ByteRange` this writer emits: four ten-digit numbers.
///
/// Ten digits reach 9 999 999 999 bytes, which is about 9.3 GiB — past
/// anything this engine will hold in memory, since a document is an
/// `Arc<[u8]>`. Fixed width is not decoration: the array is patched in place
/// after the file is laid out, so a narrower number would shift every offset
/// the cross-reference table just recorded.
#[cfg(feature = "signing")]
const BYTE_RANGE_TEMPLATE: &str = "[0000000000 0000000000 0000000000 0000000000]";

/// How the update that carries a signature writes the text of its dictionary.
#[cfg(feature = "signing")]
#[derive(Clone, Copy)]
pub(crate) struct Writing<'a> {
    /// The object the dictionary is.
    pub(crate) num: u32,
    /// The version its text is encoded for (7.9.2.2).
    pub(crate) version: (u8, u8),
    /// What the strings of the update are sealed with (7.6.2), and how they
    /// are spelled.
    pub(crate) crypt: Option<&'a dyn ObjectCipher>,
    pub(crate) speller: Speller<'a>,
}

/// A signature's dictionary as it is put together: what of it is syntax, and
/// each string at the place among that where it goes.
#[cfg(feature = "signing")]
#[derive(Default)]
struct Draft {
    bytes: Vec<u8>,
    strings: Vec<(usize, Object)>,
}

#[cfg(feature = "signing")]
impl Draft {
    /// Adds a text string (7.9.2.2), encoded for `version`.
    fn text(&mut self, text: &str, version: (u8, u8)) {
        let text = Object::String(encode_text_string(text, version));
        self.strings.push((self.bytes.len(), text));
    }

    /// The dictionary as `writing` has it: its strings sealed as those of one
    /// object are, all of them together so that no two are under one
    /// initialisation vector, and spelled in their places.
    fn written(self, writing: &Writing<'_>) -> Vec<u8> {
        let (places, strings): (Vec<usize>, Vec<Object>) = self.strings.into_iter().unzip();
        let strings = Object::Array(strings);
        let strings = match writing.crypt {
            Some(cipher) => cipher.encrypt_strings(&strings, ObjRef::new(writing.num, 0)),
            None => strings,
        };
        let mut out = Vec::with_capacity(self.bytes.len());
        let mut from = 0;
        for (place, string) in places.into_iter().zip(strings.as_array().unwrap_or(&[])) {
            out.extend_from_slice(self.bytes.get(from..place).unwrap_or_default());
            writing.speller.object(&mut out, string);
            from = place;
        }
        out.extend_from_slice(self.bytes.get(from..).unwrap_or_default());
        out
    }
}

/// A name as `/Foo`, with anything outside 7.3.5's regular characters written
/// as `#xx`.
#[cfg(feature = "signing")]
fn name(out: &mut Vec<u8>, text: &str) {
    out.push(b'/');
    for byte in text.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_' | b'+') {
            out.push(*byte);
        } else {
            out.extend_from_slice(format!("#{byte:02X}").as_bytes());
        }
    }
}

/// 12.8.2.2 Table 254: the signature reference dictionaries that turn a
/// signature into a claim about what may change after it.
///
/// `/Data` names the object the transform applies to, which for both `DocMDP`
/// and `FieldMDP` is the document catalog. A document with no catalog gets no
/// `/Reference` at all: a transform that names nothing constrains nothing, and
/// writing one anyway would be a claim with no subject.
///
/// `/V /1.2` is the transform-parameters version both methods take. It is not
/// a document version — it says which revision of the *transform* the
/// parameters are written for.
#[cfg(feature = "signing")]
fn references(
    draft: &mut Draft,
    request: &SigningRequest<'_>,
    catalog: Option<ObjRef>,
    version: (u8, u8),
) {
    let Some(catalog) = catalog else {
        return;
    };
    if request.certification.is_none() && request.field_lock.is_none() {
        return;
    }

    draft.bytes.extend_from_slice(b" /Reference [");
    if let Some(certification) = request.certification {
        draft.bytes.extend_from_slice(
            format!(
                " << /Type /SigRef /TransformMethod /DocMDP /TransformParams \
                 << /Type /TransformParams /P {} /V /1.2 >> /Data {} {} R >>",
                certification.level(),
                catalog.num,
                catalog.gen
            )
            .as_bytes(),
        );
    }
    if let Some(lock) = &request.field_lock {
        draft.bytes.extend_from_slice(
            b" << /Type /SigRef /TransformMethod /FieldMDP /TransformParams \
              << /Type /TransformParams /V /1.2 /Action ",
        );
        let (action, fields): (&[u8], &[String]) = match lock {
            FieldLock::All => (b"/All", &[]),
            FieldLock::Include(fields) => (b"/Include", fields),
            FieldLock::Exclude(fields) => (b"/Exclude", fields),
        };
        draft.bytes.extend_from_slice(action);
        if *lock != FieldLock::All {
            draft.bytes.extend_from_slice(b" /Fields [");
            for field in fields {
                draft.bytes.push(b' ');
                draft.text(field, version);
            }
            draft.bytes.extend_from_slice(b" ]");
        }
        let data = format!(" >> /Data {} {} R >>", catalog.num, catalog.gen);
        draft.bytes.extend_from_slice(data.as_bytes());
    }
    draft.bytes.extend_from_slice(b" ]");
}

#[cfg(feature = "signing")]
impl Reserved {
    /// The dictionary for `request`, its text as `writing` has it and both
    /// fields reserved.
    ///
    /// `catalog` is the document catalog's reference, which 12.8.2.2 Table 254
    /// requires as a signature reference dictionary's `/Data` — the object the
    /// transform applies to. A document with no catalog gets no `/Reference`,
    /// because a transform that names nothing constrains nothing and writing
    /// one would be a claim with no subject.
    pub(crate) fn build(
        request: &SigningRequest<'_>,
        catalog: Option<ObjRef>,
        writing: &Writing<'_>,
    ) -> Reserved {
        let mut draft = Draft::default();
        draft
            .bytes
            .extend_from_slice(b"<< /Type /Sig /Filter /Adobe.PPKLite /SubFilter ");
        name(&mut draft.bytes, &request.sub_filter);

        for (key, value) in [
            ("Reason", &request.reason),
            ("Location", &request.location),
            ("Name", &request.name),
            ("ContactInfo", &request.contact),
        ] {
            if let Some(value) = value {
                draft
                    .bytes
                    .extend_from_slice(format!(" /{key} ").as_bytes());
                draft.text(value, writing.version);
            }
        }
        if let Some(date) = request.signed_at.and_then(stated_date) {
            draft.bytes.extend_from_slice(b" /M ");
            draft.text(&date, writing.version);
        }
        references(&mut draft, request, catalog, writing.version);
        Reserved::finish(draft.written(writing), request.reserve)
    }

    /// A document timestamp dictionary (ISO 32000-2 12.8.5): `/Type
    /// /DocTimeStamp` and `/SubFilter /ETSI.RFC3161`, and nothing a signer
    /// claims — no `/M`, `/Name` or `/Reason`, because the token is the
    /// whole of the statement and its time is the authority's.
    pub(crate) fn document_timestamp(reserve: usize) -> Reserved {
        let dict = b"<< /Type /DocTimeStamp /Filter /Adobe.PPKLite /SubFilter /ETSI.RFC3161";
        Reserved::finish(dict.to_vec(), reserve)
    }

    /// The `/ByteRange` and `/Contents` reservations both dictionaries end
    /// with, and the offsets of each.
    fn finish(mut bytes: Vec<u8>, reserve: usize) -> Reserved {
        bytes.reserve(reserve * 2 + 256);
        bytes.extend_from_slice(b" /ByteRange ");
        let byte_range_at = bytes.len();
        bytes.extend_from_slice(BYTE_RANGE_TEMPLATE.as_bytes());
        let byte_range_len = BYTE_RANGE_TEMPLATE.len();

        bytes.extend_from_slice(b" /Contents ");
        let contents_at = bytes.len();
        bytes.push(b'<');
        bytes.resize(bytes.len() + reserve * 2, b'0');
        bytes.push(b'>');
        let contents_len = bytes.len() - contents_at;

        bytes.extend_from_slice(b" >>");
        Reserved {
            bytes,
            contents_at,
            contents_len,
            byte_range_at,
            byte_range_len,
        }
    }
}

/// Patches `/ByteRange` and `/Contents` into a finished file.
///
/// The order matters and is not interchangeable: `/ByteRange` is written
/// first because it is *inside* the range it describes, so a signature taken
/// before it was patched would be a signature over a placeholder.
#[cfg(feature = "signing")]
pub(crate) fn seal(
    out: &mut [u8],
    at: &crate::write::SignaturePlaceholder,
    signer: &dyn Signer,
) -> Result<(), SignError> {
    let file_len = out.len() as u64;
    let first_end = at.contents_at as u64;
    let second_at = (at.contents_at + at.contents_len) as u64;
    let second_len = file_len.saturating_sub(second_at);

    let numbers = format!(
        "[{:010} {:010} {:010} {:010}]",
        0, first_end, second_at, second_len
    );
    if numbers.len() != at.byte_range_len {
        // Only reachable if the file outgrew ten digits, which needs a
        // document larger than this engine can hold.
        return Err(SignError::RangeDoesNotFit);
    }
    out[at.byte_range_at..at.byte_range_at + at.byte_range_len].copy_from_slice(numbers.as_bytes());

    let spans = [0..first_end, second_at..second_at + second_len];
    let algorithm = signer.digest_algorithm();
    let digest = digest_spans(out, &spans, algorithm).ok_or(SignError::RangeDoesNotFit)?;
    let cms = signer.sign(&digest).map_err(SignError::SignerRefused)?;

    // The reservation holds `<` + two hexadecimal digits a byte + `>`.
    let room = at.contents_len.saturating_sub(2) / 2;
    if cms.len() > room {
        return Err(SignError::ReserveTooSmall {
            needed: cms.len(),
            reserved: room,
        });
    }

    let mut written = at.contents_at + 1;
    for byte in &cms {
        let pair = format!("{byte:02X}");
        out[written..written + 2].copy_from_slice(pair.as_bytes());
        written += 2;
    }
    // The remainder stays as the `0` fill it was built with, which decodes to
    // trailing zero bytes after the DER the blob declares — invisible to a
    // parser that reads the SEQUENCE's own length, and to the digest, which
    // does not cover the gap at all.
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A signer that has nothing to say.
    #[cfg(feature = "signing")]
    struct Nothing;
    #[cfg(feature = "signing")]
    impl Signer for Nothing {
        fn digest_algorithm(&self) -> DigestAlgorithm {
            DigestAlgorithm::Sha256
        }
        fn sign(&self, _digest: &[u8]) -> Result<Vec<u8>, SignRefused> {
            Ok(Vec::new())
        }
    }

    #[test]
    fn a_digest_over_two_spans_ignores_the_gap_between_them() {
        let bytes = b"abcdefghij".to_vec();
        let split = digest_spans(&bytes, &[0..3, 7..10], DigestAlgorithm::Sha256).unwrap();
        let joined = 0u64..6;
        let whole = digest_spans(
            b"abchij",
            std::slice::from_ref(&joined),
            DigestAlgorithm::Sha256,
        )
        .unwrap();
        assert_eq!(split, whole);
    }

    #[test]
    fn a_span_past_the_end_digests_to_nothing() {
        assert_eq!(
            digest_spans(b"short", &[0..3, 4..99], DigestAlgorithm::Sha256),
            None
        );
    }

    /// What one range digests is what it digests by itself, whatever was digested
    /// before it; and of ranges in the order in which their first spans end, no
    /// byte before the last of those is digested twice.
    #[test]
    fn the_ranges_of_one_file_share_what_they_begin_with() {
        let file: Vec<u8> = (0..1000u32).map(|at| (at * at % 251) as u8).collect();
        let ranges = [
            [0..100, 120..300],
            [0..400, 420..700],
            [0..400, 420..700],
            [0..400, 430..700],
            [0..800, 820..1000],
        ];
        let both = [DigestAlgorithm::Sha256, DigestAlgorithm::Sha3_384];
        let digest = |digests: &mut SpanDigests<'_>, range: &[Range<u64>; 2]| {
            for algorithm in both {
                let alone = digest_spans(&file, range, algorithm);
                assert!(alone.is_some());
                assert_eq!(digests.digest(range, algorithm), alone, "{range:?}");
            }
        };
        let mut digests = SpanDigests::new(&file);
        for range in &ranges {
            digest(&mut digests, range);
        }
        // The first spans go through the file once, and the third range is the second.
        let seconds = 180 + 280 + 270 + 180;
        assert_eq!(digests.digested(), 2 * (800 + seconds));

        let mut backwards = SpanDigests::new(&file);
        for range in ranges.iter().rev() {
            digest(&mut backwards, range);
        }
        assert_eq!(backwards.digested(), 2 * (800 + 400 + 100 + seconds));

        assert_eq!(digests.digest(&[0..3, 4..1001], both[0]), None);
        assert_eq!(digests.digest(&[], both[0]), None);
        let (front, middle) = ([0..4, 4..4], [5..9, 9..9]);
        let elsewhere = digests.digest(&middle, both[0]);
        assert_eq!(elsewhere, digest_spans(&file[5..9], &front, both[0]));
    }

    #[test]
    fn every_algorithm_produces_its_declared_length() {
        for (algorithm, length) in [
            (DigestAlgorithm::Sha1, 20),
            (DigestAlgorithm::Sha224, 28),
            (DigestAlgorithm::Sha256, 32),
            (DigestAlgorithm::Sha384, 48),
            (DigestAlgorithm::Sha512, 64),
            (DigestAlgorithm::Sha512_224, 28),
            (DigestAlgorithm::Sha512_256, 32),
            (DigestAlgorithm::Sha3_256, 32),
            (DigestAlgorithm::Sha3_384, 48),
            (DigestAlgorithm::Sha3_512, 64),
            (DigestAlgorithm::Shake256, 64),
        ] {
            let whole = 0u64..8;
            let digest =
                digest_spans(b"whatever", std::slice::from_ref(&whole), algorithm).unwrap();
            assert_eq!(algorithm.length(), length, "{algorithm:?}");
            assert_eq!(digest.len(), length, "{algorithm:?}");
            let split = digest_spans(b"whatever", &[0..3, 3..8], algorithm).unwrap();
            assert_eq!(split, digest, "{algorithm:?} over two spans");
            // The two selectors are one list: there and back is where it was.
            let computed = tinker_pdf_crypto::DigestAlgorithm::from(algorithm);
            assert_eq!(DigestAlgorithm::from(computed), algorithm);
            assert_eq!(computed.digest(b"whatever").as_bytes(), digest);
        }
    }

    #[cfg(feature = "signing")]
    #[test]
    fn a_date_writes_the_shape_7_9_4_describes() {
        let date = Date {
            year: 2026,
            month: 8,
            day: 28,
            hour: 14,
            minute: 5,
            second: 9,
            utc_offset_minutes: Some(-330),
        };
        let stated = |date| stated_date(date).expect("a date");
        assert_eq!(stated(date), "D:20260828140509-05'30");

        let zulu = Date {
            utc_offset_minutes: Some(0),
            ..date
        };
        assert_eq!(stated(zulu), "D:20260828140509Z");

        let unzoned = Date {
            utc_offset_minutes: None,
            ..date
        };
        assert_eq!(stated(unzoned), "D:20260828140509");
        assert_eq!(stated_date(Date { month: 13, ..date }), None);
    }

    /// The reservation's two fields must be findable by offset, because the
    /// finished file is patched by offset and nothing searches it.
    #[cfg(feature = "signing")]
    #[test]
    fn the_reservation_reports_where_its_two_fields_are() {
        let signer = Nothing;
        let mut request = SigningRequest::new(
            SigningTarget::Field("Signature1".into()),
            &signer as &dyn Signer,
        );
        request.reserve = 8;
        request.reason = Some("a (parenthesised) reason".into());

        let names = crate::name::NameTable::new();
        let writing = Writing {
            num: 1,
            version: (1, 7),
            crypt: None,
            speller: Speller::plain(&names),
        };
        let reserved = Reserved::build(&request, None, &writing);
        assert_eq!(
            &reserved.bytes
                [reserved.byte_range_at..reserved.byte_range_at + reserved.byte_range_len],
            BYTE_RANGE_TEMPLATE.as_bytes()
        );
        assert_eq!(reserved.bytes[reserved.contents_at], b'<');
        assert_eq!(
            reserved.bytes[reserved.contents_at + reserved.contents_len - 1],
            b'>'
        );
        assert_eq!(
            reserved.contents_len,
            2 + 8 * 2,
            "angle brackets plus two digits a byte"
        );
        let text = String::from_utf8_lossy(&reserved.bytes);
        assert!(
            text.contains(r"(a \(parenthesised\) reason)"),
            "7.3.4.2 escaping: {text}"
        );
    }

    /// Every claim a request can make at its place in the dictionary, each
    /// string of them spelled as the writer spells any other and numbered for
    /// its seal with the rest of the object's.
    #[cfg(feature = "signing")]
    #[test]
    fn every_claim_is_written_at_its_place() {
        /// Writes each string as its number and its length.
        struct Counted;
        impl ObjectCipher for Counted {
            fn encrypt_stream(&self, data: &[u8], _: ObjRef) -> Vec<u8> {
                data.to_vec()
            }
            fn encrypt_strings(&self, object: &Object, at: ObjRef) -> Object {
                let num = at.num;
                let strings = object.as_array().unwrap_or(&[]).iter().enumerate();
                let counted = strings.map(|(at, string)| {
                    let len = string.as_string().map_or(0, |text| text.bytes.len());
                    let text = format!("{num}.{at}.{len}");
                    Object::String(crate::object::PdfString::literal(text.into_bytes()))
                });
                Object::Array(counted.collect())
            }
        }

        let signer = Nothing;
        let target = SigningTarget::Field("Signature1".into());
        let mut request = SigningRequest::new(target, &signer as &dyn Signer);
        request.reserve = 2;
        request.reason = Some("Approved".into());
        request.location = Some("Athens (GR)".into());
        request.name = Some("A. Signer".into());
        request.contact = Some("a@example.org".into());
        request.signed_at = Some(Date {
            year: 2026,
            month: 3,
            day: 4,
            hour: 5,
            minute: 6,
            second: 7,
            utc_offset_minutes: Some(0),
        });
        request.certification = Some(Certification::FormFillAndSigning);
        request.field_lock = Some(FieldLock::Include(vec!["One".into(), "Two".into()]));

        let names = crate::name::NameTable::new();
        let written = |crypt: Option<&dyn ObjectCipher>| {
            let writing = Writing {
                num: 7,
                version: (1, 7),
                crypt,
                speller: Speller::plain(&names),
            };
            let reserved = Reserved::build(&request, Some(ObjRef::new(1, 0)), &writing);
            String::from_utf8(reserved.bytes).expect("text")
        };
        let laid_out = |[reason, location, name, contact, date, one, two]: [&str; 7]| {
            format!(
                "<< /Type /Sig /Filter /Adobe.PPKLite /SubFilter /adbe.pkcs7.detached \
                 /Reason ({reason}) /Location ({location}) /Name ({name}) \
                 /ContactInfo ({contact}) /M ({date}) /Reference [ \
                 << /Type /SigRef /TransformMethod /DocMDP /TransformParams \
                 << /Type /TransformParams /P 2 /V /1.2 >> /Data 1 0 R >> \
                 << /Type /SigRef /TransformMethod /FieldMDP /TransformParams \
                 << /Type /TransformParams /V /1.2 /Action /Include \
                 /Fields [ ({one}) ({two}) ] >> /Data 1 0 R >> ] \
                 /ByteRange {BYTE_RANGE_TEMPLATE} /Contents <0000> >>"
            )
        };
        assert_eq!(
            written(None),
            laid_out([
                "Approved",
                r"Athens \(GR\)",
                "A. Signer",
                "a@example.org",
                "D:20260304050607Z",
                "One",
                "Two",
            ]),
        );
        assert_eq!(
            written(Some(&Counted)),
            laid_out(["7.0.8", "7.1.11", "7.2.9", "7.3.13", "7.4.17", "7.5.3", "7.6.3"]),
        );
    }

    #[cfg(feature = "signing")]
    #[test]
    fn a_name_with_delimiters_in_it_is_written_as_hex_escapes() {
        let mut out = Vec::new();
        name(&mut out, "adbe.pkcs7.detached");
        assert_eq!(out, b"/adbe.pkcs7.detached");

        let mut out = Vec::new();
        name(&mut out, "a b");
        assert_eq!(out, b"/a#20b", "7.3.5 writes an irregular byte as #xx");
    }
}
