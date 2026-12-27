//! What a signature turns out to prove (12.8), assembled from the parts.
//!
//! Reading a signature is four independent questions, and a verdict that
//! collapses them into one answer throws away the only information a caller
//! can act on:
//!
//! 1. **Which bytes does it cover?** [`crate::Coverage`], from the
//!    `/ByteRange` checked against the file. Answered without any
//!    cryptography, and the answer a whole class of attacks lives in.
//! 2. **Do those bytes still hash to what the signature says?** The CMS's
//!    `messageDigest` signed attribute against a digest recomputed here.
//! 3. **Was the signature made by the key in the certificate?** RSASSA-PKCS1,
//!    RSASSA-PSS or ECDSA over the re-encoded signed attributes (RFC 5652
//!    §5.4).
//! 4. **Whose key is it?** How far the certificate chain reaches toward an
//!    anchor the *caller* supplied.
//!
//! Question 3 can hold while question 2 fails — that is a signature correctly
//! made over a document that has since changed. Question 2 can hold while
//! question 4 says nothing — that is an intact document signed by a stranger.
//! Neither is "invalid" and neither is "valid", and there is no `bool` here.
//!
//! # What the engine will not decide
//!
//! **Trust.** The chain is walked, each link's signature verified, and the
//! result says how far it got. Which anchors to trust is the caller's, and the
//! anchors arrive as DER bytes from the caller — the same inversion as
//! `FontProvider`. There is no bundled root store and there will not be one.
//!
//! **Time.** Ruling 4 bans a clock from this engine, and here that is not only
//! about determinism: "expired" is a claim about now, and a library that
//! invents a now gives a different answer on a different day for the same
//! bytes. A caller that wants validity judged passes the instant to judge it
//! at; one that does not gets the window reported and decides for itself. An
//! RFC 3161 token's authority is judged at the token's own `genTime`, which
//! is the token's claim about when it stamped rather than a reading of any
//! clock.
//!
//! **Revocation.** No CRL is fetched and no OCSP responder is asked, because
//! the engine performs no I/O. Embedded revocation data is surfaced — a CMS
//! blob's own by `tinker-pdf-pki`, a document security store's by
//! `Document::security_store` — and evaluating its freshness is the host's.
//! Nothing here consults either.
//!
//! # The limit ruling 13 imposes, stated once
//!
//! Nothing outside this repository has ever agreed that a signature this code
//! accepts is acceptable, or that one it rejects is not. The primitives are
//! gated on NIST's published vectors and RFC 5652 §5.4 is adjudicated by
//! fifteen real signatures from six producers — but the assembly below is this
//! engine agreeing with itself.
//!
//! The ECDSA and RSASSA-PSS arms are where that sentence needs a second
//! clause, because no corpus signature uses either and none of the four
//! questions could be asked of a real one. Its evidence is split three ways and
//! `crates/tinker-pdf/tests/ecdsa_verdict.rs` states the split in full: the
//! curve arithmetic is NIST CAVP's, the CMS and the certificates are OpenSSL's,
//! and the `/ByteRange` spans are this repository's own on both sides.
//! `crates/tinker-pdf/tests/signature_shapes.rs` makes the same split for PSS,
//! whose arithmetic is CAVP's and RSA Laboratories'.
//!
//! # A signature that proves nothing
//!
//! Somebody cut the signature of the board out of another document and put it
//! into this one. It is the board's, by a certificate that this caller trusts,
//! and it is of something else:
//!
//! ```
//! # let cms = concat!(
//! #     "3082027706092a864886f70d010702a082026830820264020101310d300b06096086480165030402",
//! #     "01300b06092a864886f70d010701a0820134308201303081d702143ea3dfbeec7176a95ae859dfb3",
//! #     "1c91bcadc374ab300a06082a8648ce3d040302301a3118301606035504030c0f5468652057617465",
//! #     "7220426f6172643020170d3236313232373134323832305a180f3231323631323033313432383230",
//! #     "5a301a3118301606035504030c0f54686520576174657220426f6172643059301306072a8648ce3d",
//! #     "020106082a8648ce3d030107034200040ffc081a5203b5f4120ce93968ba6abbd538c257b53b2fc6",
//! #     "351e2dba810564b23d62d8716b7657c33bc272ff0f4acea4be701c645a5a70768b5db39ededc9a9e",
//! #     "300a06082a8648ce3d0403020348003045022100c6db055927517dd9fea0114b52c8a41c3ebbcad8",
//! #     "4a677b75098c1a010d99b8720220489c7adc04f18698323e2e37185158dc1ef2f0c6fdb0256d3bed",
//! #     "72acc684285931820109308201050201013032301a3118301606035504030c0f5468652057617465",
//! #     "7220426f61726402143ea3dfbeec7176a95ae859dfb31c91bcadc374ab300b060960864801650304",
//! #     "0201a069301806092a864886f70d010903310b06092a864886f70d010701301c06092a864886f70d",
//! #     "010905310f170d3236313232373134323832305a302f06092a864886f70d010904312204204b44c8",
//! #     "0811fdcc87bef40e4b9d003e29a1885a136f4a49256dbbc2ddfaa5a456300a06082a8648ce3d0403",
//! #     "02044830460221008cb33dc8ebc7b24e75021c8eda413a5afa2ede313ab5faf9cb74d2133de87004",
//! #     "022100f6de899b095179e4a7227c2fa10f16a9a91b11ed0570622587814a8e0abd1e26",
//! # );
//! # let cms = cms.as_bytes().chunks(2).map(|pair| std::str::from_utf8(pair).expect("ASCII"));
//! # let cms = cms
//! #     .map(|pair| u8::from_str_radix(pair, 16).expect("two digits"))
//! #     .collect::<Vec<u8>>();
//! # let certificate = cms[58..366].to_vec();
//! # struct Card(Vec<u8>);
//! # impl tinker_pdf::Signer for Card {
//! #     fn digest_algorithm(&self) -> tinker_pdf::DigestAlgorithm {
//! #         tinker_pdf::DigestAlgorithm::Sha256
//! #     }
//! #     fn sign(&self, _: &[u8]) -> Result<Vec<u8>, tinker_pdf::SignRefused> {
//! #         Ok(self.0.clone())
//! #     }
//! # }
//! # let mut builder = tinker_pdf::DocumentBuilder::new();
//! # builder.add_page(300.0, 200.0, |_| {});
//! # let mut editor = tinker_pdf::Document::open(builder.finish())?.editor();
//! # let rect = tinker_pdf::Rect { x0: 20.0, y0: 100.0, x1: 200.0, y1: 120.0 };
//! # let kind = tinker_pdf::NewFieldKind::Text { page: 0, rect, value: None, max_len: None };
//! # editor.add_field(&tinker_pdf::NewField::new("Name", kind))?;
//! # let form = editor.save(&tinker_pdf::WriteOptions::default());
//! # let after = tinker_pdf::WriteOptions {
//! #     mode: tinker_pdf::WriteMode::Incremental,
//! #     ..Default::default()
//! # };
//! # let card = Card(cms);
//! # let target = tinker_pdf::SigningTarget::NewInvisibleField { name: "Approval".to_owned() };
//! # let request = tinker_pdf::SigningRequest::new(target, &card);
//! # let signed = tinker_pdf::Document::open(form)?.editor().save_signed(&after, &request)?;
//! # let document = tinker_pdf::Document::open(signed.clone())?;
//! use tinker_pdf::verdict::{Chain, CmsState, DocumentDigest, SignatureCheck};
//! use tinker_pdf::verdict::{SignerDescription, TrustAnchors, Verdict};
//!
//! let mut anchors = TrustAnchors::new();
//! anchors.add(certificate)?;
//! assert_eq!((anchors.len(), anchors.is_empty()), (1, false));
//! // `document` is the one that it was put into.
//! let verdicts: Vec<Verdict> = document.verify_signatures(&anchors, None);
//! let verdict = &verdicts[0];
//! assert_eq!(verdict.cms, CmsState::Read { signers: 1 });
//! assert_eq!(verdict.signature, SignatureCheck::Verified);
//! assert!(matches!(verdict.chain, Chain::AnchoredTo { .. }));
//! let signer: &SignerDescription = verdict.signer.as_ref().ok_or("a signer")?;
//! assert!(signer.subject.contains("The Water Board"));
//! // All that says it is of something else is this answer, and so no answer stands alone.
//! assert_eq!(verdict.document_digest, DocumentDigest::Differs);
//! assert!(!verdict.is_trusted());
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! What was accepted and has to be said besides, such as a certificate that was
//! not valid at the time that is asked about:
//!
//! ```
//! # let cms = concat!(
//! #     "3082027706092a864886f70d010702a082026830820264020101310d300b06096086480165030402",
//! #     "01300b06092a864886f70d010701a0820134308201303081d702143ea3dfbeec7176a95ae859dfb3",
//! #     "1c91bcadc374ab300a06082a8648ce3d040302301a3118301606035504030c0f5468652057617465",
//! #     "7220426f6172643020170d3236313232373134323832305a180f3231323631323033313432383230",
//! #     "5a301a3118301606035504030c0f54686520576174657220426f6172643059301306072a8648ce3d",
//! #     "020106082a8648ce3d030107034200040ffc081a5203b5f4120ce93968ba6abbd538c257b53b2fc6",
//! #     "351e2dba810564b23d62d8716b7657c33bc272ff0f4acea4be701c645a5a70768b5db39ededc9a9e",
//! #     "300a06082a8648ce3d0403020348003045022100c6db055927517dd9fea0114b52c8a41c3ebbcad8",
//! #     "4a677b75098c1a010d99b8720220489c7adc04f18698323e2e37185158dc1ef2f0c6fdb0256d3bed",
//! #     "72acc684285931820109308201050201013032301a3118301606035504030c0f5468652057617465",
//! #     "7220426f61726402143ea3dfbeec7176a95ae859dfb31c91bcadc374ab300b060960864801650304",
//! #     "0201a069301806092a864886f70d010903310b06092a864886f70d010701301c06092a864886f70d",
//! #     "010905310f170d3236313232373134323832305a302f06092a864886f70d010904312204204b44c8",
//! #     "0811fdcc87bef40e4b9d003e29a1885a136f4a49256dbbc2ddfaa5a456300a06082a8648ce3d0403",
//! #     "02044830460221008cb33dc8ebc7b24e75021c8eda413a5afa2ede313ab5faf9cb74d2133de87004",
//! #     "022100f6de899b095179e4a7227c2fa10f16a9a91b11ed0570622587814a8e0abd1e26",
//! # );
//! # let cms = cms.as_bytes().chunks(2).map(|pair| std::str::from_utf8(pair).expect("ASCII"));
//! # let cms = cms
//! #     .map(|pair| u8::from_str_radix(pair, 16).expect("two digits"))
//! #     .collect::<Vec<u8>>();
//! # let certificate = cms[58..366].to_vec();
//! # struct Card(Vec<u8>);
//! # impl tinker_pdf::Signer for Card {
//! #     fn digest_algorithm(&self) -> tinker_pdf::DigestAlgorithm {
//! #         tinker_pdf::DigestAlgorithm::Sha256
//! #     }
//! #     fn sign(&self, _: &[u8]) -> Result<Vec<u8>, tinker_pdf::SignRefused> {
//! #         Ok(self.0.clone())
//! #     }
//! # }
//! # let mut builder = tinker_pdf::DocumentBuilder::new();
//! # builder.add_page(300.0, 200.0, |_| {});
//! # let mut editor = tinker_pdf::Document::open(builder.finish())?.editor();
//! # let rect = tinker_pdf::Rect { x0: 20.0, y0: 100.0, x1: 200.0, y1: 120.0 };
//! # let kind = tinker_pdf::NewFieldKind::Text { page: 0, rect, value: None, max_len: None };
//! # editor.add_field(&tinker_pdf::NewField::new("Name", kind))?;
//! # let form = editor.save(&tinker_pdf::WriteOptions::default());
//! # let after = tinker_pdf::WriteOptions {
//! #     mode: tinker_pdf::WriteMode::Incremental,
//! #     ..Default::default()
//! # };
//! # let card = Card(cms);
//! # let target = tinker_pdf::SigningTarget::NewInvisibleField { name: "Approval".to_owned() };
//! # let request = tinker_pdf::SigningRequest::new(target, &card);
//! # let signed = tinker_pdf::Document::open(form)?.editor().save_signed(&after, &request)?;
//! # let document = tinker_pdf::Document::open(signed.clone())?;
//! use tinker_pdf::verdict::{TrustAnchors, Weakness};
//!
//! // The first second of the year 1970.
//! let verdicts = document.verify_signatures(&TrustAnchors::new(), Some(0));
//! let weaknesses = &verdicts[0].weaknesses;
//! let is_too_early = |one: &Weakness| matches!(one, Weakness::OutsideValidity { .. });
//! assert!(weaknesses.iter().any(is_too_early));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # What is no answer
//!
//! What could not be looked at is told from what was looked at and is wrong:
//!
//! ```
//! # struct Card(Vec<u8>);
//! # impl tinker_pdf::Signer for Card {
//! #     fn digest_algorithm(&self) -> tinker_pdf::DigestAlgorithm {
//! #         tinker_pdf::DigestAlgorithm::Sha256
//! #     }
//! #     fn sign(&self, _: &[u8]) -> Result<Vec<u8>, tinker_pdf::SignRefused> {
//! #         Ok(self.0.clone())
//! #     }
//! # }
//! # let mut builder = tinker_pdf::DocumentBuilder::new();
//! # builder.add_page(300.0, 200.0, |_| {});
//! # let mut editor = tinker_pdf::Document::open(builder.finish())?.editor();
//! # let rect = tinker_pdf::Rect { x0: 20.0, y0: 100.0, x1: 200.0, y1: 120.0 };
//! # let kind = tinker_pdf::NewFieldKind::Text { page: 0, rect, value: None, max_len: None };
//! # editor.add_field(&tinker_pdf::NewField::new("Name", kind))?;
//! # let form = editor.save(&tinker_pdf::WriteOptions::default());
//! # let after = tinker_pdf::WriteOptions {
//! #     mode: tinker_pdf::WriteMode::Incremental,
//! #     ..Default::default()
//! # };
//! # let card = Card(vec![0x30, 0x03, 0x02, 0x01, 0x01]);
//! # let target = tinker_pdf::SigningTarget::NewInvisibleField { name: "Approval".to_owned() };
//! # let request = tinker_pdf::SigningRequest::new(target, &card);
//! # let signed = tinker_pdf::Document::open(form)?.editor().save_signed(&after, &request)?;
//! # let document = tinker_pdf::Document::open(signed.clone())?;
//! use tinker_pdf::verdict::{DocumentDigest, SignatureCheck, TrustAnchors, Unchecked};
//!
//! // What this one has for a signature is nothing that can be read.
//! let verdict = document.verify_signatures(&TrustAnchors::new(), None).remove(0);
//! let said = match verdict.signature {
//!     SignatureCheck::Verified => "it is the signer's",
//!     SignatureCheck::Failed => "it is not",
//!     SignatureCheck::NotChecked(Unchecked::NoSigner) => "nobody signed it",
//!     SignatureCheck::NotChecked(_) => "nobody can say",
//! };
//! assert_eq!(said, "nobody can say");
//! assert!(matches!(verdict.document_digest, DocumentDigest::NotChecked(_)));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! Of a timestamp that is not there nothing is said that could be taken for a
//! yes:
//!
//! ```
//! use tinker_pdf::verdict::{AuthorityCertificate, Stamped, TimestampVerdict};
//!
//! let none = TimestampVerdict::new(Stamped::Signature);
//! assert!(!none.is_trusted() && none.time.is_none());
//! assert_eq!(none.authority_certificate, AuthorityCertificate::Missing);
//! ```
//!
//! # What it may take
//!
//! A host that verifies what strangers send it knows how long that is at the
//! most:
//!
//! ```
//! # struct Card(Vec<u8>);
//! # impl tinker_pdf::Signer for Card {
//! #     fn digest_algorithm(&self) -> tinker_pdf::DigestAlgorithm {
//! #         tinker_pdf::DigestAlgorithm::Sha256
//! #     }
//! #     fn sign(&self, _: &[u8]) -> Result<Vec<u8>, tinker_pdf::SignRefused> {
//! #         Ok(self.0.clone())
//! #     }
//! # }
//! # let mut builder = tinker_pdf::DocumentBuilder::new();
//! # builder.add_page(300.0, 200.0, |_| {});
//! # let mut editor = tinker_pdf::Document::open(builder.finish())?.editor();
//! # let rect = tinker_pdf::Rect { x0: 20.0, y0: 100.0, x1: 200.0, y1: 120.0 };
//! # let kind = tinker_pdf::NewFieldKind::Text { page: 0, rect, value: None, max_len: None };
//! # editor.add_field(&tinker_pdf::NewField::new("Name", kind))?;
//! # let form = editor.save(&tinker_pdf::WriteOptions::default());
//! # let after = tinker_pdf::WriteOptions {
//! #     mode: tinker_pdf::WriteMode::Incremental,
//! #     ..Default::default()
//! # };
//! # let card = Card(vec![0x30, 0x03, 0x02, 0x01, 0x01]);
//! # let target = tinker_pdf::SigningTarget::NewInvisibleField { name: "Approval".to_owned() };
//! # let request = tinker_pdf::SigningRequest::new(target, &card);
//! # let signed = tinker_pdf::Document::open(form)?.editor().save_signed(&after, &request)?;
//! # let document = tinker_pdf::Document::open(signed.clone())?;
//! use tinker_pdf::verdict::MAX_SIGNATURE_WORK_MULTIPLE;
//!
//! // On a machine that digests two hundred million bytes in a second.
//! let most = signed.len() as u64 * MAX_SIGNATURE_WORK_MULTIPLE;
//! assert!(most / 200_000_000 < 1);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use std::cell::{Cell, RefCell};

use tinker_pdf_cos::sign::SpanDigests;
use tinker_pdf_crypto::dsa::{DsaPublicKey, DsaRefusal, MAX_DSA_PRIME_BITS};
use tinker_pdf_crypto::rsa::MAX_RSA_MODULUS_BITS;
use tinker_pdf_crypto::{Curve, DigestAlgorithm, EcPublicKey, RsaPublicKey, RsaRefusal};
use tinker_pdf_pki::{
    oid, pss, Certificate, ContentInfo, PublicKey, SignatureAlgorithm, SignerInfo, TimeStampToken,
};

use crate::signature::{Coverage, Signature, SubFilter};
use crate::Document;

/// The most that is digested and verified for the signatures of a document, all of them
/// together, in bytes for each byte of its file.
///
/// Any number of signature dictionaries may be in a file, a hundred bytes each, and each may
/// say that it covers nearly all of it. A range is digested once under an algorithm, what
/// ranges begin with is digested once for them all, and a CMS is verified over one range
/// once, however many dictionaries name the two; this bounds what is left, which is ranges
/// that each end in a place of their own. A verification under a public key counts as 16 KiB.
///
/// | | Bytes for each of the file |
/// | --- | --- |
/// | The most any fixture in this repository takes | 9 |
/// | A 200-page comic, which nobody signs | 0 |
/// | A dense 200-page fixed document, whose format has signatures of its own that nothing here reads | 0 |
/// | A 300-page reflowable book, the same | 0 |
/// | **This cap** | **64** |
///
/// What is verified by itself never comes to it. A document that is signed, added to and
/// signed again takes two for each algorithm its signatures name, however many they are: what
/// is before one's `/Contents` is what is before the next one's, and what is after it is the
/// rest of its own revision. A certificate and a signature are two hundred bytes of DER at the
/// least and twice that in the file, which is another forty-one. What there is nothing left
/// for is [`Unchecked::TooMuchToVerify`], and the signatures that cover the most are the last.
pub const MAX_SIGNATURE_WORK_MULTIPLE: u64 = 64;

/// What a verification under a public key counts as against [`MAX_SIGNATURE_WORK_MULTIPLE`],
/// in bytes digested.
const KEY_OPERATION: u64 = 16 << 10;

/// Whether the CMS blob could be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CmsState {
    /// Parsed, with `signers` signer informations in it.
    Read {
        /// How many `SignerInfo`s the `SignedData` carries. More than one is
        /// legal and rare; the verdict below describes the first.
        signers: usize,
    },
    /// `/Contents` held no bytes to parse — either the dictionary has none, or
    /// the `/ByteRange` gap this build trusts is not where they are.
    Absent,
    /// Bytes were there and would not parse, with the parser's own reason.
    Unreadable(String),
}

/// Whether the document still hashes to what the signature was made over.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DocumentDigest {
    /// The `messageDigest` attribute equals a digest recomputed over the
    /// covered bytes. The document has not changed inside the signed range.
    Matches,
    /// It does not. Either the bytes changed or the signature was never over
    /// them.
    Differs,
    /// Not checked, and why.
    NotChecked(Unchecked),
}

/// Whether the signature verifies against the signer's own public key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SignatureCheck {
    /// It verifies.
    Verified,
    /// The arithmetic ran and the signature is not the one that key would
    /// have made.
    Failed,
    /// Not checked, and why.
    NotChecked(Unchecked),
}

/// Why a check did not produce an answer.
///
/// Always a named reason rather than a `false`, because "we did not look" and
/// "we looked and it was wrong" are the two answers a caller must never
/// confuse — and collapsing them is the shape of every convincing forgery.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unchecked {
    /// There was no CMS to check against.
    ///
    /// Remedy: have the document signed again: there is no signature in the
    /// field.
    NoCms,
    /// The `/ByteRange` does not describe a range of this file, so there are
    /// no covered bytes to digest.
    ///
    /// Remedy: ask whoever signed the document for the file that they signed:
    /// this one was changed or cut.
    CoverageUnusable,
    /// What is there for the signature, or for the token of its time, does not
    /// read as one (RFC 5652, RFC 3161). The string says what it stops at.
    ///
    /// Remedy: ask whoever signed the document for the file that they signed,
    /// or have it signed again: what is in this one is damaged or cut.
    Unreadable(String),
    /// The `SignedData` carries no `SignerInfo`.
    ///
    /// Remedy: have the document signed again: nobody signed what is there.
    NoSigner,
    /// The signer names an algorithm this build does not implement.
    ///
    /// Remedy: verify the signature with a program that has that algorithm.
    UnsupportedAlgorithm(String),
    /// The signer's certificate is not in the blob, so there is no key.
    ///
    /// Remedy: ask whoever signed the document for their certificate, and have
    /// it signed again with it.
    SignerCertificateMissing,
    /// The certificate's public key is not one this build verifies with —
    /// not one of the algorithm the signature names, an RSA modulus wider than
    /// 16 384 bits, a DSA prime wider than 4 096, a DSA key whose group is not
    /// one or that no certificate says, or an elliptic-curve point that is on
    /// none of P-256, P-384 and Brainpool's P256r1, P384r1 and P512r1, or is
    /// not in the form this build reads. The string says which.
    ///
    /// Remedy: verify the signature with a program that has that kind of key.
    UnsupportedKey(String),
    /// The `signatureValue` did not hold the structure its algorithm's
    /// signature is encoded in — today, an ECDSA or a DSA signature that is
    /// not RFC 3279 §2.2's `SEQUENCE { r INTEGER, s INTEGER }`.
    ///
    /// Distinct from [`SignatureCheck::Failed`] on purpose, and the
    /// distinction is the module's own: `Failed` means the arithmetic ran and
    /// disagreed, and nothing ran here. Both are safe answers; only one of
    /// them is true.
    ///
    /// Remedy: have the document signed again: the signature is damaged.
    MalformedSignatureValue(String),
    /// There are no signed attributes, so there is no `messageDigest` to
    /// compare: the signature is over the content's digest directly (RFC 5652
    /// §5.4), and questions 2 and 3 are one question.
    ///
    /// Only ever the document digest's reason, and only when the signature
    /// did not verify. A detached signature with no signed attributes that
    /// verifies is a signature over these covered bytes, and the digest then
    /// reads [`DocumentDigest::Matches`]; one that does not verify cannot say
    /// whether the bytes changed or the signature was never theirs, so the
    /// digest is left unanswered rather than given the signature's answer.
    ///
    /// Remedy: none is needed: the signature is over the document itself, and
    /// that answer has it.
    NoSignedAttributes,
    /// The signature is `adbe.pkcs7.sha1` (12.8.3.3.1), whose `SignedData`
    /// must encapsulate the SHA-1 digest of the covered bytes — and this one
    /// is detached, so there is no document digest in it to compare.
    ///
    /// Whatever the signature then says: with no signed attributes it may
    /// verify over the covered bytes' own digest, and the digest still reads
    /// this, because a message under this subfilter is not that shape.
    ///
    /// Remedy: none is needed: the signature is over the document itself, and
    /// that answer has it.
    ContentNotEncapsulated,
    /// The signer has signed attributes and no `messageDigest` among them,
    /// which RFC 5652 §5.3 requires wherever there are any. The signature is
    /// over the attributes, and the attributes name no content, so nothing the
    /// signature covers binds the document — or, for a timestamp token, its
    /// `TSTInfo`. The signature over the attributes may well verify; that
    /// proves the key signed *them*, and nothing else.
    ///
    /// Remedy: trust the signature for nothing: it does not say what was
    /// signed.
    NoMessageDigest,
    /// The document's signatures take more to verify than is done for a file of
    /// its length, all of them together ([`MAX_SIGNATURE_WORK_MULTIPLE`]), and
    /// there was nothing left for this.
    ///
    /// Remedy: raise `reading.max_signature_work_multiple`, of
    /// `OpenOptions::limits`, where the document is known. One so made may be
    /// made to exhaust its reader.
    TooMuchToVerify,
}

/// How far the certificate chain reached.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Chain {
    /// A path was built to an anchor the caller supplied, and every link's
    /// signature verified. `anchor` is the anchor's subject, rendered.
    AnchoredTo {
        /// The trusted certificate's subject.
        anchor: String,
        /// How many certificates were between the signer and the anchor.
        links: usize,
    },
    /// The path ends at a self-signed certificate that is not an anchor.
    /// Cryptographically a chain; as evidence, nothing.
    SelfSigned {
        /// That certificate's subject.
        subject: String,
    },
    /// No issuer for some certificate was among the blob's own certificates
    /// or the anchors, so the path stops.
    Incomplete {
        /// The issuer that could not be found.
        missing_issuer: String,
    },
    /// A link's signature did not verify, which means the path is not a path.
    Broken {
        /// The certificate whose signature over its child failed.
        at: String,
    },
    /// No anchors were supplied, so no path was attempted. Distinct from
    /// `Incomplete`: the caller declined to say what it trusts.
    NoAnchors,
    /// The signer's certificate was not found, so there was nothing to start
    /// from.
    NoSignerCertificate,
    /// The path was not walked, or not to its end, and why.
    NotChecked(Unchecked),
}

/// Something accepted that a caller should be told about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Weakness {
    /// The document digest is SHA-1, which is not collision-resistant. Many a
    /// signature has one, so it is read — and said.
    ///
    /// Remedy: have the document signed again with SHA-256. For one of long
    /// ago, trust it as far as its date is proved.
    Sha1Digest,
    /// The signature algorithm digests with SHA-1 — `sha1WithRSAEncryption`,
    /// `ecdsa-with-SHA1` or `id-dsa-with-sha1`. The curve or the modulus may be
    /// fine; what the signer committed to is a 160-bit digest either way.
    ///
    /// Remedy: have the document signed again with SHA-256. For one of long
    /// ago, trust it as far as its date is proved.
    Sha1Signature,
    /// The signer's RSA modulus is under 2 048 bits.
    ///
    /// Remedy: have the document signed again with a key of 2 048 bits or more.
    ShortRsaKey {
        /// How many bits it is.
        bits: usize,
    },
    /// The signature covers an earlier revision, so later ones are outside it.
    ///
    /// Remedy: look at what came after it with `Document::revision_changes`, or
    /// open what was signed with `Document::at_revision`.
    CoversOnlyARevision,
    /// The `/ByteRange` did not hold up (see [`Coverage::Suspicious`]).
    ///
    /// Remedy: trust the signature for nothing: it does not cover the file. Ask
    /// whoever signed the document for the file that they signed.
    CoverageSuspicious,
    /// A certificate's validity window does not contain the instant the
    /// caller asked about.
    ///
    /// Remedy: verify the signature as of the time that it was made, where a
    /// timestamp proves that.
    OutsideValidity {
        /// The certificate's subject.
        subject: String,
    },
    /// The signer's DSA key is short: its prime `p` is under 2 048 bits, or `q`,
    /// the order of the group it is in, under 224. NIST SP 800-131A gives this
    /// line and [`Weakness::ShortRsaKey`]'s in one table (revision 2, Table 2):
    /// on the other side of it are keys to verify old signatures with, and not
    /// to make new ones.
    ///
    /// Remedy: have the document signed again with a longer key, or one of
    /// another kind.
    ShortDsaKey {
        /// How many bits `p` has. Where they are 2 048 or more it is `q` that is
        /// short.
        bits: usize,
    },
}

/// Who the signer's certificate says they are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignerDescription {
    /// The certificate's subject, rendered per RFC 4514.
    pub subject: String,
    /// Its issuer.
    pub issuer: String,
    /// `notBefore` and `notAfter`, as seconds since the Unix epoch.
    pub validity: (i64, i64),
    /// The signing time the signer *claims*, from the `signingTime` signed
    /// attribute. Nothing countersigned it; it is a number the signer wrote.
    pub claimed_signing_time: Option<i64>,
    /// Whether the blob carries an RFC 3161 timestamp token.
    /// [`Verdict::timestamps`] says what each one proves.
    pub timestamped: bool,
}

/// Everything the four questions came back with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verdict {
    /// Which bytes it covers, from the `/ByteRange` checked against the file.
    pub coverage: Coverage,
    /// Whether the CMS could be read.
    pub cms: CmsState,
    /// Whether the covered bytes still hash to what was signed.
    pub document_digest: DocumentDigest,
    /// Whether the signature verifies against the signer's key.
    pub signature: SignatureCheck,
    /// How far the chain reached.
    pub chain: Chain,
    /// What was accepted and is worth saying.
    pub weaknesses: Vec<Weakness>,
    /// Who the signer's certificate says they are.
    pub signer: Option<SignerDescription>,
    /// What each RFC 3161 timestamp token reached proves, in the order the
    /// signer's unsigned attributes carry them.
    pub timestamps: Vec<TimestampVerdict>,
}

impl Verdict {
    /// Whether all four questions came back the way a caller hoping for
    /// "this document is intact and signed by someone I trust" needs.
    ///
    /// A convenience, not the answer: it is deliberately conservative and it
    /// discards every distinction the fields make. Anything reporting to a
    /// person should read the fields.
    #[must_use]
    ///
    /// For a document timestamp the four answers describe the token, and its
    /// [`TimestampVerdict`] must be trusted too — the authority's certificate
    /// fit for timestamping is part of what a document timestamp is, where
    /// for a signature's own countersignature it is a separate matter.
    pub fn is_trusted(&self) -> bool {
        self.coverage == Coverage::WholeFile
            && self.document_digest == DocumentDigest::Matches
            && self.signature == SignatureCheck::Verified
            && matches!(self.chain, Chain::AnchoredTo { .. })
            && self
                .timestamps
                .iter()
                .filter(|stamp| stamp.stamps == Stamped::Document)
                .all(TimestampVerdict::is_trusted)
    }
}

/// What an RFC 3161 timestamp token stamps: what its `messageImprint` must
/// be the digest of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Stamped {
    /// A signature's `signature` octets, the token being an unsigned
    /// attribute of that signer (RFC 3161 Appendix A): it says the signature
    /// existed by `time`.
    Signature,
    /// The bytes a document timestamp's `/ByteRange` covers (ISO 32000-2
    /// 12.8.5, `/SubFilter /ETSI.RFC3161`): it says the document, and every
    /// signature already in it, existed by `time`.
    Document,
}

/// RFC 3161 §2.3 and §2.4.1's two requirements on the certificate a token
/// was signed with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum AuthorityCertificate {
    /// Its only extended key usage is `id-kp-timeStamping`, marked critical,
    /// and the token's ESS `signingCertificate` or `signingCertificateV2`
    /// attribute names it by digest.
    Fit,
    /// The certificate's extended key usage is absent, not critical, or names
    /// a purpose besides `id-kp-timeStamping` — not a certificate §2.3 lets
    /// an authority stamp with.
    NotForTimestamping,
    /// No ESS signing-certificate attribute names the certificate the token
    /// was signed with: the token does not bind itself to the key that signed
    /// it, which §2.4.1 requires so a certificate cannot be substituted.
    NotBound,
    /// The token's certificate set does not carry the signer's certificate.
    Missing,
}

/// What one RFC 3161 timestamp token turned out to prove.
///
/// The same refusal to collapse as [`Verdict`]: the imprint, the signature,
/// the certificate's fitness and the chain are asked separately, because a
/// token correctly signed over a different digest and a token over the right
/// digest signed by a stranger are different findings.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct TimestampVerdict {
    /// What the token stamps.
    pub stamps: Stamped,
    /// Whether the token read as a `TimeStampToken`.
    pub token: CmsState,
    /// `genTime`, Unix seconds: the instant the authority asserts.
    pub time: Option<i64>,
    /// The authority as the token names it: the `TSTInfo`'s `tsa` hint where
    /// there is one, otherwise the signing certificate's subject.
    pub authority: Option<String>,
    /// Whether `messageImprint` is the digest of what the token stamps.
    pub imprint: DocumentDigest,
    /// Whether the authority's key signed this `TSTInfo`: the signature
    /// verifies, and the `messageDigest` it covers is the `TSTInfo`'s own.
    pub signature: SignatureCheck,
    /// RFC 3161's requirements on the authority's certificate.
    pub authority_certificate: AuthorityCertificate,
    /// How far the authority's chain reached, its validity judged at `time`.
    pub chain: Chain,
    /// What was accepted and is worth saying.
    pub weaknesses: Vec<Weakness>,
}

impl TimestampVerdict {
    /// What is said of a token of which nothing is known: that there is none.
    #[must_use]
    pub fn new(stamps: Stamped) -> TimestampVerdict {
        TimestampVerdict {
            stamps,
            token: CmsState::Absent,
            time: None,
            authority: None,
            imprint: DocumentDigest::NotChecked(Unchecked::NoCms),
            signature: SignatureCheck::NotChecked(Unchecked::NoCms),
            authority_certificate: AuthorityCertificate::Missing,
            chain: Chain::NoSignerCertificate,
            weaknesses: Vec::new(),
        }
    }

    /// Whether every answer came back the way "a trusted authority vouches
    /// for this time" needs. The same convenience, with the same caveat, as
    /// [`Verdict::is_trusted`].
    #[must_use]
    pub fn is_trusted(&self) -> bool {
        matches!(self.token, CmsState::Read { .. })
            && self.imprint == DocumentDigest::Matches
            && self.signature == SignatureCheck::Verified
            && self.authority_certificate == AuthorityCertificate::Fit
            && matches!(self.chain, Chain::AnchoredTo { .. })
    }
}

/// Certificates the caller trusts, as DER.
///
/// Empty by default and never populated by the engine. A caller with no
/// anchors gets [`Chain::NoAnchors`], which is honest: without something
/// trusted to reach, a chain proves that a key signed something, not whose
/// key it was.
#[derive(Clone, Debug, Default)]
pub struct TrustAnchors {
    certificates: Vec<Vec<u8>>,
}

impl TrustAnchors {
    /// No anchors.
    #[must_use]
    pub fn new() -> TrustAnchors {
        TrustAnchors::default()
    }

    /// Adds a DER certificate. Bytes that do not parse are refused here
    /// rather than silently ignored at verification time.
    ///
    /// # Errors
    /// The parser's own reason, rendered.
    pub fn add(&mut self, der: impl Into<Vec<u8>>) -> Result<(), String> {
        let der = der.into();
        Certificate::parse(&der).map_err(|error| format!("{error:?}"))?;
        self.certificates.push(der);
        Ok(())
    }

    /// How many anchors there are.
    #[must_use]
    pub fn len(&self) -> usize {
        self.certificates.len()
    }

    /// Whether there are none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.certificates.is_empty()
    }

    /// The certificates, read.
    fn read(&self) -> Vec<Certificate<'_>> {
        self.certificates
            .iter()
            .filter_map(|der| Certificate::parse(der).ok())
            .collect()
    }
}

/// What is done for the verdicts of one document's signatures, and what may be yet.
struct Work<'d> {
    covered: RefCell<SpanDigests<'d>>,
    /// How many verifications under a public key.
    keys: Cell<u64>,
    /// In bytes digested, what may be done in all.
    most: u64,
}

impl<'d> Work<'d> {
    /// Nothing done yet over `file`, for which `most` may be.
    fn new(file: &'d [u8], most: u64) -> Work<'d> {
        Work {
            covered: RefCell::new(SpanDigests::new(file)),
            keys: Cell::new(0),
            most,
        }
    }

    /// What was done, in bytes digested.
    fn done(&self) -> u64 {
        let keys = self.keys.get().saturating_mul(KEY_OPERATION);
        self.covered.borrow().digested().saturating_add(keys)
    }

    /// Whether something may be done yet. What is begun is done to its end, so the last
    /// may take more than there was left, and no more than one range is long.
    fn is_left(&self) -> Result<(), Unchecked> {
        if self.done() < self.most {
            Ok(())
        } else {
            Err(Unchecked::TooMuchToVerify)
        }
    }

    /// The digest of the bytes `signature` covers.
    fn digest(
        &self,
        signature: &Signature,
        algorithm: DigestAlgorithm,
    ) -> Result<Vec<u8>, Unchecked> {
        self.is_left()?;
        let mut covered = self.covered.borrow_mut();
        let digest = covered.digest(&signature.spans, algorithm.into());
        digest.ok_or(Unchecked::CoverageUnusable)
    }

    /// Counts a verification under a public key that is about to be made.
    fn verify(&self) -> Result<(), Unchecked> {
        self.is_left()?;
        self.keys.set(self.keys.get().saturating_add(1));
        Ok(())
    }
}

/// The verdict for each signature of `document`, in their order.
pub(crate) fn verdicts(
    document: &Document,
    anchors: &TrustAnchors,
    at: Option<i64>,
) -> Vec<Verdict> {
    let file = document.cos().bytes();
    let multiple = document.limits().reading.max_signature_work_multiple;
    let most = (file.len() as u64).saturating_mul(multiple);
    let work = Work::new(file, most);
    verdicts_of(&document.signatures(), anchors, at, &work)
}

/// The verdict for each of `signatures`, as far as `work` goes.
fn verdicts_of(
    signatures: &[Signature],
    anchors: &TrustAnchors,
    at: Option<i64>,
    work: &Work<'_>,
) -> Vec<Verdict> {
    let trusted = anchors.read();
    // Those over one range one after the other, for one to answer for them all, and
    // the ranges in the order in which their first spans end, as `SpanDigests` asks.
    let place = |index: &usize| {
        let signature = signatures.get(*index);
        let ends = signature.map(|signature| match signature.spans.as_slice() {
            [first, second] => [first.end, second.start, second.end],
            _ => [0; 3],
        });
        let form = signature.and_then(|signature| signature.sub_filter);
        (ends, form.map(SubFilter::name))
    };
    let mut order: Vec<usize> = (0..signatures.len()).collect();
    crate::sort::by_key(&mut order, place);

    let mut verdicts: Vec<Option<Verdict>> = Vec::new();
    verdicts.resize_with(signatures.len(), || None);
    let mut before: Option<usize> = None;
    for index in order {
        let Some(signature) = signatures.get(index) else {
            continue;
        };
        // What a CMS over a range proves, whichever dictionary names the two.
        let same = before.filter(|before| {
            signatures.get(*before).is_some_and(|before| {
                !signature.spans.is_empty()
                    && before.spans == signature.spans
                    && before.sub_filter == signature.sub_filter
                    && before.coverage == signature.coverage
            })
        });
        let same = same.and_then(|same| verdicts.get(same).cloned().flatten());
        let verdict = same.unwrap_or_else(|| verdict(signature, &trusted, at, work));
        if let Some(place) = verdicts.get_mut(index) {
            *place = Some(verdict);
        }
        before = Some(index);
    }
    verdicts.into_iter().flatten().collect()
}

/// The verdict for one signature.
fn verdict(
    signature: &Signature,
    trusted: &[Certificate<'_>],
    at: Option<i64>,
    work: &Work<'_>,
) -> Verdict {
    let mut weaknesses = Vec::new();
    match &signature.coverage {
        Coverage::WholeFile => {}
        Coverage::Revision { .. } => weaknesses.push(Weakness::CoversOnlyARevision),
        Coverage::Suspicious(_) => weaknesses.push(Weakness::CoverageSuspicious),
    }

    let mut verdict = Verdict {
        coverage: signature.coverage.clone(),
        cms: CmsState::Absent,
        document_digest: DocumentDigest::NotChecked(Unchecked::NoCms),
        signature: SignatureCheck::NotChecked(Unchecked::NoCms),
        chain: Chain::NoSignerCertificate,
        weaknesses,
        signer: None,
        timestamps: Vec::new(),
    };
    let blob = signature.cms();
    if blob.is_empty() {
        return verdict;
    }
    if signature.sub_filter == Some(SubFilter::EtsiRfc3161) {
        return document_timestamp(signature, blob, trusted, work, verdict);
    }

    let content = match ContentInfo::parse(blob) {
        Ok(content) => content,
        Err(error) => {
            verdict.cms = CmsState::Unreadable(error.to_string());
            let why = Unchecked::Unreadable(error.to_string());
            verdict.document_digest = DocumentDigest::NotChecked(why.clone());
            verdict.signature = SignatureCheck::NotChecked(why);
            return verdict;
        }
    };
    let signed = content.signed_data();
    verdict.cms = CmsState::Read {
        signers: signed.signer_infos().len(),
    };

    let Some(signer) = signed.signer_infos().first() else {
        verdict.document_digest = DocumentDigest::NotChecked(Unchecked::NoSigner);
        verdict.signature = SignatureCheck::NotChecked(Unchecked::NoSigner);
        return verdict;
    };

    // The certificates, parsed once and shared by the key lookup and the walk.
    let certificates: Vec<Certificate<'_>> = signed
        .x509_certificates()
        .filter_map(|der| Certificate::parse(der).ok())
        .collect();
    let issuers = Issuers {
        trusted,
        carried: &certificates,
    };

    verdict.document_digest =
        check_document_digest(work, signature, signed, signer, &mut verdict.weaknesses);

    let signer_certificate = find_signer(signer, &certificates);
    if let Some(certificate) = signer_certificate {
        verdict.signer = Some(describe(certificate, signer, signed.signer_infos()));
        if let Some(instant) = at {
            if !certificate.validity().contains(instant) {
                verdict.weaknesses.push(Weakness::OutsideValidity {
                    subject: certificate.subject().to_rfc4514(),
                });
            }
        }
    }

    let message = Signed::of(signer, signed, signature);
    verdict.signature = match signer_certificate {
        Some(certificate) => check_signature(
            work,
            signer,
            certificate,
            issuers,
            &message,
            &mut verdict.weaknesses,
        ),
        None => SignatureCheck::NotChecked(Unchecked::SignerCertificateMissing),
    };
    // RFC 5652 §5.4's other case: with no signed attributes on a detached
    // signature, the signature *is* over the document's digest, so questions
    // 2 and 3 are one question. A signature that verifies answers both; one
    // that does not cannot say which half failed, and the digest stays
    // unchecked rather than borrowing the signature's answer.
    // Not under `adbe.pkcs7.sha1`, whose message must encapsulate the
    // document's digest: a detached one is not that subfilter's shape, and its
    // digest stays `NotChecked(ContentNotEncapsulated)` whatever the signature
    // says.
    if matches!(message, Signed::Covered(_))
        && verdict.signature == SignatureCheck::Verified
        && signature.sub_filter != Some(SubFilter::Pkcs7Sha1)
    {
        verdict.document_digest = DocumentDigest::Matches;
    }
    verdict.chain = match signer_certificate {
        Some(certificate) => walk(work, certificate, issuers, at, &mut verdict.weaknesses),
        None => Chain::NoSignerCertificate,
    };
    // RFC 3161 Appendix A: a token in the signer's unsigned attributes stamps
    // the `signature` octets, so its imprint is their digest.
    verdict.timestamps = signer
        .timestamp_tokens()
        .iter()
        .map(|token| {
            timestamp(
                token,
                Stamped::Signature,
                &|algorithm| Ok(algorithm.digest(signer.signature()).as_bytes().to_vec()),
                trusted,
                work,
            )
            .0
        })
        .collect();
    verdict
}

/// A document timestamp (ISO 32000-2 12.8.5): `/Contents` is the token
/// itself, its imprint the digest of the covered bytes.
///
/// The four answers then describe the token — question 2 is the imprint
/// against the covered bytes, question 3 the authority's signature over its
/// `TSTInfo`, question 4 the authority's chain at `genTime` — and the token's
/// own [`TimestampVerdict`] rides in `timestamps` beside them, which is where
/// its time and its certificate's fitness are.
fn document_timestamp(
    signature: &Signature,
    blob: &[u8],
    trusted: &[Certificate<'_>],
    work: &Work<'_>,
    mut verdict: Verdict,
) -> Verdict {
    let (stamp, authority) = timestamp(
        blob,
        Stamped::Document,
        &|algorithm| work.digest(signature, algorithm),
        trusted,
        work,
    );
    verdict.cms = stamp.token.clone();
    verdict.document_digest = stamp.imprint.clone();
    verdict.signature = stamp.signature.clone();
    verdict.chain = stamp.chain.clone();
    verdict.weaknesses.extend(stamp.weaknesses.iter().cloned());
    verdict.signer = authority;
    verdict.timestamps = vec![stamp];
    verdict
}

/// The verdict for one RFC 3161 token, whose imprint must be `imprinted`
/// under the token's own hash.
///
/// The authority's chain is judged at the token's own `genTime` rather than
/// at the caller's instant: §2.3 asks whether the certificate was valid when
/// it stamped, and the token says when that was. That is the token's claim,
/// not a clock, so ruling 4 is not touched by it.
fn timestamp(
    der: &[u8],
    stamps: Stamped,
    imprinted: &dyn Fn(DigestAlgorithm) -> Result<Vec<u8>, Unchecked>,
    trusted: &[Certificate<'_>],
    work: &Work<'_>,
) -> (TimestampVerdict, Option<SignerDescription>) {
    let mut verdict = TimestampVerdict::new(stamps);
    let token = match TimeStampToken::parse(der) {
        Ok(token) => token,
        Err(error) => {
            verdict.token = CmsState::Unreadable(error.to_string());
            let why = Unchecked::Unreadable(error.to_string());
            verdict.imprint = DocumentDigest::NotChecked(why.clone());
            verdict.signature = SignatureCheck::NotChecked(why);
            return (verdict, None);
        }
    };
    let info = token.info();
    let signed = token.content_info().signed_data();
    verdict.token = CmsState::Read {
        signers: signed.signer_infos().len(),
    };
    verdict.time = Some(info.time());
    verdict.imprint = match info.imprint_digest() {
        Ok(algorithm) => {
            if algorithm == DigestAlgorithm::Sha1 {
                verdict.weaknesses.push(Weakness::Sha1Digest);
            }
            match imprinted(algorithm) {
                Ok(expected) if expected == info.imprint() => DocumentDigest::Matches,
                Ok(_) => DocumentDigest::Differs,
                Err(why) => DocumentDigest::NotChecked(why),
            }
        }
        Err(error) => {
            DocumentDigest::NotChecked(Unchecked::UnsupportedAlgorithm(error.to_string()))
        }
    };

    let Some(signer) = signed.signer_infos().first() else {
        verdict.signature = SignatureCheck::NotChecked(Unchecked::NoSigner);
        return (verdict, None);
    };
    let certificates: Vec<Certificate<'_>> = signed
        .x509_certificates()
        .filter_map(|der| Certificate::parse(der).ok())
        .collect();
    let issuers = Issuers {
        trusted,
        carried: &certificates,
    };
    let certificate = find_signer(signer, &certificates);
    verdict.authority = info
        .tsa()
        .map(ToString::to_string)
        .or_else(|| certificate.map(|certificate| certificate.subject().to_rfc4514()));
    let Some(certificate) = certificate else {
        verdict.signature = SignatureCheck::NotChecked(Unchecked::SignerCertificateMissing);
        return (verdict, None);
    };
    let description = describe(certificate, signer, signed.signer_infos());

    // The token's `messageDigest` must be the digest of this `TSTInfo`, or
    // the signature is over some other one; with no signed attributes the
    // signature is over the `TSTInfo` octets themselves. Signed attributes
    // with no `messageDigest` bind no `TSTInfo` at all (RFC 5652 §5.3), so a
    // signature over them that verifies has still not been shown to be over
    // this one.
    let message = match signer.signed_attrs_to_digest() {
        Some(attributes) => Signed::Attributes(attributes),
        None => Signed::Content(info.der()),
    };
    let bound = match (signer.message_digest(), signer.effective_digest()) {
        (None, _) if signer.signed_attrs().is_some() => None,
        (None, _) => Some(true),
        (Some(expected), Ok(algorithm)) => {
            Some(algorithm.digest(info.der()).as_bytes() == expected)
        }
        (Some(_), Err(_)) => Some(false),
    };
    verdict.signature = match check_signature(
        work,
        signer,
        certificate,
        issuers,
        &message,
        &mut verdict.weaknesses,
    ) {
        SignatureCheck::Verified if bound.is_none() => {
            SignatureCheck::NotChecked(Unchecked::NoMessageDigest)
        }
        SignatureCheck::Verified if bound == Some(false) => SignatureCheck::Failed,
        other => other,
    };
    verdict.authority_certificate = authority_certificate(signer, certificate);
    verdict.chain = walk(
        work,
        certificate,
        issuers,
        Some(info.time()),
        &mut verdict.weaknesses,
    );
    if !certificate.validity().contains(info.time()) {
        verdict.weaknesses.push(Weakness::OutsideValidity {
            subject: certificate.subject().to_rfc4514(),
        });
    }
    (verdict, Some(description))
}

/// RFC 3161 §2.3 and §2.4.1, asked of the certificate a token was signed
/// with.
fn authority_certificate(
    signer: &SignerInfo<'_>,
    certificate: &Certificate<'_>,
) -> AuthorityCertificate {
    // §2.3: "The corresponding certificate MUST contain only one instance of
    // the extended key usage field extension ... with KeyPurposeID having
    // value id-kp-timeStamping. This extension MUST be critical."
    let extensions = certificate.extensions();
    let critical = extensions
        .find(oid::CE_EXT_KEY_USAGE)
        .is_some_and(|extension| extension.is_critical());
    let only_timestamping = extensions
        .extended_key_usage()
        .is_some_and(|usage| usage.purposes().len() == 1 && usage.has(oid::KP_TIME_STAMPING));
    if !critical || !only_timestamping {
        return AuthorityCertificate::NotForTimestamping;
    }
    // §2.4.1 (and RFC 5816 for the second version): the signed attributes
    // name the signing certificate by digest, and the first `ESSCertID` is
    // the one that signed. Where an `issuerSerial` is given it must name the
    // same certificate too.
    let ess = signer
        .signing_certificate_v2()
        .or_else(|| signer.signing_certificate());
    let Some(first) = ess.and_then(|ess| ess.certs().first()) else {
        return AuthorityCertificate::NotBound;
    };
    let Ok(algorithm) = first.digest() else {
        return AuthorityCertificate::NotBound;
    };
    if algorithm.digest(certificate.der()).as_bytes() != first.hash() {
        return AuthorityCertificate::NotBound;
    }
    match first.issuer_serial_decoded() {
        None => AuthorityCertificate::Fit,
        Some(Ok(issuer_serial)) if issuer_serial.identifies(certificate) => {
            AuthorityCertificate::Fit
        }
        Some(_) => AuthorityCertificate::NotBound,
    }
}

/// What a signer's signature value was computed over (RFC 5652 §5.4).
///
/// Three shapes, and the subfilter does not decide between them — the
/// `SignerInfo` does. A verifier that assumed signed attributes, which every
/// corpus signer but one carries, refused the other two by name; one that
/// guessed would have verified a signature over the wrong bytes.
enum Signed<'a> {
    /// The signed attributes, as §5.4 re-encodes them for digesting: the
    /// stored `[0] IMPLICIT` tag replaced by `SET OF`.
    Attributes(Vec<u8>),
    /// No signed attributes, and the message carries its content: the
    /// signature is over the digest of the `eContent` octets.
    Content(&'a [u8]),
    /// No signed attributes, and the message is detached: the signature is
    /// over the digest of the content itself, which for a PDF is the bytes
    /// the `/ByteRange` covers.
    Covered(&'a Signature),
}

impl<'a> Signed<'a> {
    fn of(
        signer: &SignerInfo<'a>,
        signed: &tinker_pdf_pki::SignedData<'a>,
        signature: &'a Signature,
    ) -> Signed<'a> {
        if let Some(attributes) = signer.signed_attrs_to_digest() {
            return Signed::Attributes(attributes);
        }
        match signed.encap_content_info().content() {
            Some(content) => Signed::Content(content),
            None => Signed::Covered(signature),
        }
    }

    /// The digest the signature value is over, under `algorithm`.
    ///
    /// Refused only for [`Signed::Covered`]: where its spans do not fit the
    /// file, since a digest over less than the signature covers is not one, and
    /// where `work` does not go so far.
    fn digest(&self, algorithm: DigestAlgorithm, work: &Work<'_>) -> Result<Vec<u8>, Unchecked> {
        match self {
            Signed::Attributes(bytes) => Ok(algorithm.digest(bytes).as_bytes().to_vec()),
            Signed::Content(bytes) => Ok(algorithm.digest(bytes).as_bytes().to_vec()),
            Signed::Covered(signature) => work.digest(signature, algorithm),
        }
    }
}

/// Question 2: do the covered bytes still hash to what was signed?
fn check_document_digest(
    work: &Work<'_>,
    signature: &Signature,
    signed: &tinker_pdf_pki::SignedData<'_>,
    signer: &SignerInfo<'_>,
    weaknesses: &mut Vec<Weakness>,
) -> DocumentDigest {
    if signature.sub_filter == Some(SubFilter::Pkcs7Sha1) {
        return check_encapsulated_sha1(work, signature, signed, signer, weaknesses);
    }
    let Some(expected) = signer.message_digest() else {
        // Signed attributes that name no content: the signature, verified or
        // not, is over them and binds no document.
        if signer.signed_attrs().is_some() {
            return DocumentDigest::NotChecked(Unchecked::NoMessageDigest);
        }
        // No `messageDigest` to compare: the signature is over the content
        // directly and question 3 answers this one too (see `verdict`). The
        // digest it is over is still a document digest, and still worth
        // calling weak.
        if signer.effective_digest() == Ok(DigestAlgorithm::Sha1) {
            weaknesses.push(Weakness::Sha1Digest);
        }
        return DocumentDigest::NotChecked(Unchecked::NoSignedAttributes);
    };
    let algorithm = match signer.effective_digest() {
        Ok(algorithm) => algorithm,
        Err(error) => {
            return DocumentDigest::NotChecked(Unchecked::UnsupportedAlgorithm(error.to_string()))
        }
    };
    if algorithm == DigestAlgorithm::Sha1 {
        weaknesses.push(Weakness::Sha1Digest);
    }
    let actual = match work.digest(signature, algorithm) {
        Ok(actual) => actual,
        Err(why) => return DocumentDigest::NotChecked(why),
    };
    // Not a constant-time comparison, and deliberately: both values are public
    // — one is in the document and the other is computed from it — so there is
    // no secret for a timing difference to leak.
    if actual == expected {
        DocumentDigest::Matches
    } else {
        DocumentDigest::Differs
    }
}

/// Question 2 for `adbe.pkcs7.sha1` (ISO 32000-1 12.8.3.3.1), where the
/// document's digest is *inside* the message: the `eContent` is the SHA-1
/// digest of the covered bytes, and the signer signs that content like any
/// other.
///
/// So there are two links where a detached signature has one, and both must
/// hold. The twenty octets the message carries must be the covered bytes'
/// SHA-1; and where the signer has signed attributes, its `messageDigest` must
/// be the digest of those twenty octets under the signer's own algorithm —
/// otherwise the message carries a document digest that nothing signed. With
/// no signed attributes the signature is over the twenty octets directly, and
/// question 3 is what checks that link.
fn check_encapsulated_sha1(
    work: &Work<'_>,
    signature: &Signature,
    signed: &tinker_pdf_pki::SignedData<'_>,
    signer: &SignerInfo<'_>,
    weaknesses: &mut Vec<Weakness>,
) -> DocumentDigest {
    // The subfilter fixes the document digest at SHA-1, whatever the signer
    // used for the rest — which is why ISO 32000-2 deprecates it.
    weaknesses.push(Weakness::Sha1Digest);
    let Some(content) = signed.encap_content_info().content() else {
        return DocumentDigest::NotChecked(Unchecked::ContentNotEncapsulated);
    };
    let actual = match work.digest(signature, DigestAlgorithm::Sha1) {
        Ok(actual) => actual,
        Err(why) => return DocumentDigest::NotChecked(why),
    };
    if content != actual.as_slice() {
        return DocumentDigest::Differs;
    }
    let Some(expected) = signer.message_digest() else {
        // With no signed attributes the signature is over the twenty octets
        // themselves, and question 3 checks that link. With attributes that
        // carry no `messageDigest`, nothing does: the message holds the right
        // digest and no signature covers it.
        if signer.signed_attrs().is_some() {
            return DocumentDigest::NotChecked(Unchecked::NoMessageDigest);
        }
        return DocumentDigest::Matches;
    };
    let algorithm = match signer.effective_digest() {
        Ok(algorithm) => algorithm,
        Err(error) => {
            return DocumentDigest::NotChecked(Unchecked::UnsupportedAlgorithm(error.to_string()))
        }
    };
    if algorithm.digest(content).as_bytes() == expected {
        DocumentDigest::Matches
    } else {
        DocumentDigest::Differs
    }
}

/// Question 3: was the signature made by the key in the certificate?
fn check_signature(
    work: &Work<'_>,
    signer: &SignerInfo<'_>,
    certificate: &Certificate<'_>,
    issuers: Issuers<'_, '_>,
    message: &Signed<'_>,
    weaknesses: &mut Vec<Weakness>,
) -> SignatureCheck {
    // RFC 5652 §5.4: with signed attributes present the signature is over the
    // DER of a `SET OF Attribute`, which is the stored `[0] IMPLICIT` bytes
    // with the tag replaced. `signed_attrs_to_digest` is the one place that
    // substitution happens, and fifteen real signatures say it is required.
    // Without them it is over the content's own digest; `Signed` says which.
    let algorithm = match signer.signature_algorithm() {
        Ok(algorithm) => algorithm,
        Err(error) => {
            return SignatureCheck::NotChecked(Unchecked::UnsupportedAlgorithm(error.to_string()))
        }
    };
    let digest = match signer.effective_digest() {
        Ok(digest) => digest,
        Err(error) => {
            return SignatureCheck::NotChecked(Unchecked::UnsupportedAlgorithm(error.to_string()))
        }
    };
    // One `match` per algorithm this build has arithmetic for, and a named
    // refusal for the rest. **No arm may fall through to a positive answer**:
    // an unwired algorithm that returns `NotChecked` is a gap, and one that
    // returns `Verified` is a forgery accepted, so every arm below ends in a
    // call into `tinker-pdf-crypto` or in a refusal, and there is no `_ =>`.
    match algorithm {
        SignatureAlgorithm::RsaPkcs1v15 { .. } => {
            if digest == DigestAlgorithm::Sha1 {
                weaknesses.push(Weakness::Sha1Signature);
            }
            let key = match rsa_key(certificate) {
                Ok(key) => key,
                Err(why) => return SignatureCheck::NotChecked(Unchecked::UnsupportedKey(why)),
            };
            if key.modulus_bits() < 2048 {
                weaknesses.push(Weakness::ShortRsaKey {
                    bits: key.modulus_bits(),
                });
            }
            if digest == DigestAlgorithm::Shake256 {
                // RFC 8702 gives SHAKE256 to RSASSA-PSS and to ECDSA; no
                // standard says how PKCS#1 v1.5 would wrap one.
                return SignatureCheck::NotChecked(Unchecked::UnsupportedAlgorithm(
                    "RSASSA-PKCS1-v1_5 over SHAKE256, which has no DigestInfo".to_string(),
                ));
            }
            if !key_permits_pkcs1_v15(certificate) {
                // RFC 4055 §1.2: the key's owner restricted it to RSASSA-PSS,
                // so it made no PKCS#1 v1.5 signature, whatever the arithmetic
                // would say — the same answer `key_permits_pss` gives a
                // restriction the parameters break.
                return SignatureCheck::Failed;
            }
            let digest_value = match digested(message, digest, work) {
                Ok(digest) => digest,
                Err(why) => return SignatureCheck::NotChecked(why),
            };
            match key.verify_pkcs1_v15(digest, &digest_value, signer.signature()) {
                Ok(()) => SignatureCheck::Verified,
                Err(_) => SignatureCheck::Failed,
            }
        }
        // RFC 5758 §3.2's OIDs name the digest, so `effective_digest` above
        // already resolved it; the curve comes from the certificate and never
        // from the signature, which is what stops a signer choosing the group
        // its own signature is checked in.
        SignatureAlgorithm::Ecdsa { .. } => {
            if digest == DigestAlgorithm::Sha1 {
                weaknesses.push(Weakness::Sha1Signature);
            }
            let key = match ec_key(certificate) {
                Ok(key) => key,
                Err(why) => return SignatureCheck::NotChecked(Unchecked::UnsupportedKey(why)),
            };
            let (r, s) = match tinker_pdf_pki::cms::ecdsa_signature_value(signer.signature()) {
                Ok(pair) => pair,
                Err(error) => {
                    return SignatureCheck::NotChecked(Unchecked::MalformedSignatureValue(format!(
                        "{error}"
                    )))
                }
            };
            let digest_value = match digested(message, digest, work) {
                Ok(digest) => digest,
                Err(why) => return SignatureCheck::NotChecked(why),
            };
            match key.verify(&digest_value, r, s) {
                Ok(()) => SignatureCheck::Verified,
                Err(_) => SignatureCheck::Failed,
            }
        }
        // As ECDSA, in a group the certificate gives and not the signature
        // (RFC 5758 §3.1): its own, or its issuer's where it leaves that out.
        SignatureAlgorithm::Dsa { .. } => {
            if digest == DigestAlgorithm::Sha1 {
                weaknesses.push(Weakness::Sha1Signature);
            }
            let key = match dsa_key(certificate, issuers) {
                Ok(key) => key,
                Err(why) => return SignatureCheck::NotChecked(Unchecked::UnsupportedKey(why)),
            };
            let bits = key.prime_bits();
            if bits < 2048 || key.order_bits() < 224 {
                weaknesses.push(Weakness::ShortDsaKey { bits });
            }
            let (r, s) = match tinker_pdf_pki::cms::dsa_signature_value(signer.signature()) {
                Ok(pair) => pair,
                Err(error) => {
                    return SignatureCheck::NotChecked(Unchecked::MalformedSignatureValue(format!(
                        "{error}"
                    )))
                }
            };
            let digest_value = match digested(message, digest, work) {
                Ok(digest) => digest,
                Err(why) => return SignatureCheck::NotChecked(why),
            };
            match key.verify(&digest_value, r, s) {
                Ok(()) => SignatureCheck::Verified,
                Err(_) => SignatureCheck::Failed,
            }
        }
        // RFC 4056 §3: the parameters are the signer's and come with the
        // signature; the hash in them is what digests the signed attributes.
        // That hash and the `digestAlgorithm` that reduced the document are
        // only a SHOULD apart, so a signer may use two — the document digest
        // above used the one `effective_digest` names and the signature below
        // uses the parameters', each where RFC 4056 puts it.
        SignatureAlgorithm::RsaPss => {
            let parameters = match pss::parameters(&signer.signature_algorithm_id()) {
                Ok(parameters) => parameters,
                Err(error) => {
                    return SignatureCheck::NotChecked(Unchecked::UnsupportedAlgorithm(
                        error.to_string(),
                    ))
                }
            };
            if parameters.hash == DigestAlgorithm::Sha1 {
                weaknesses.push(Weakness::Sha1Signature);
            }
            let key = match rsa_key(certificate) {
                Ok(key) => key,
                Err(why) => return SignatureCheck::NotChecked(Unchecked::UnsupportedKey(why)),
            };
            if key.modulus_bits() < 2048 {
                weaknesses.push(Weakness::ShortRsaKey {
                    bits: key.modulus_bits(),
                });
            }
            if !key_permits_pss(certificate, parameters) {
                // RFC 4056 §3: "If any of the above four steps is not true,
                // the signature checking algorithm MUST fail validation." A
                // key that restricted itself to other parameters did not make
                // this signature, whatever the arithmetic would say.
                return SignatureCheck::Failed;
            }
            let digest_value = match digested(message, parameters.hash, work) {
                Ok(digest) => digest,
                Err(why) => return SignatureCheck::NotChecked(why),
            };
            match key.verify_pss(parameters, &digest_value, signer.signature()) {
                Ok(()) => SignatureCheck::Verified,
                Err(_) => SignatureCheck::Failed,
            }
        }
    }
}

/// What `message`'s signature is over, for the verification under a key that is
/// counted with it.
fn digested(
    message: &Signed<'_>,
    algorithm: DigestAlgorithm,
    work: &Work<'_>,
) -> Result<Vec<u8>, Unchecked> {
    let digest = message.digest(algorithm, work)?;
    work.verify()?;
    Ok(digest)
}

/// Whether the certificate's RSA key may have made an RSASSA-PKCS1-v1_5
/// signature at all.
///
/// RFC 4055 §1.2: `rsaEncryption` leaves a key unrestricted, and a key
/// published under `id-RSASSA-PSS` — or RFC 8692 §4's
/// `id-RSASSA-PSS-SHAKE256` — is one its owner limited to RSASSA-PSS. The
/// `RSAPublicKey` is the same either way, so the arithmetic cannot tell them
/// apart and only the OID can.
fn key_permits_pkcs1_v15(certificate: &Certificate<'_>) -> bool {
    certificate.subject_public_key_info().algorithm().oid() == oid::RSA_ENCRYPTION
}

/// RFC 4056 §3's four checks, where the key's own `SubjectPublicKeyInfo` is
/// `id-RSASSA-PSS` with parameters: the same hash, the same mask generation,
/// a salt at least as long as the key's, and the same trailer.
///
/// A key under `rsaEncryption`, or under `id-RSASSA-PSS` with no parameters,
/// restricts nothing (RFC 4055 §3.3, cases 1 and 2), and one under
/// `id-RSASSA-PSS-SHAKE256` restricts by its identifier alone (RFC 8692 §4).
/// Parameters the key carries and this build cannot read are a refusal, not a
/// pass — a restriction nobody read is not one anybody honoured.
fn key_permits_pss(
    certificate: &Certificate<'_>,
    signature: tinker_pdf_crypto::PssParameters,
) -> bool {
    let algorithm = certificate.subject_public_key_info().algorithm();
    if algorithm.oid() == oid::RSA_ENCRYPTION
        || (algorithm.oid() == oid::RSASSA_PSS && algorithm.parameters().is_none())
    {
        return true;
    }
    let Ok(key) = pss::parameters(&algorithm) else {
        return false;
    };
    // Step 4, the trailer field, is `trailerFieldBC(1)` on both sides by
    // construction: `pss::parameters` refuses any other value.
    key.hash == signature.hash
        && key.mask_hash == signature.mask_hash
        && signature.salt_length >= key.salt_length
}

/// How many certificates a path may have above the signer's.
///
/// Bounded because a certificate set is attacker-supplied and two certificates
/// can name each other as issuer. Eight is past any real hierarchy; the web's
/// longest are four.
const MAX_LINKS: usize = 8;

/// The certificates a path is built from: those the caller trusts, and those
/// the message carries.
///
/// One rule, [`Issuers::of`], says whose word is taken for a certificate, and
/// both that ask go by it: [`walk`], which checks that the issuer signed the
/// certificate, and [`dsa_key`], for a DSA key that leaves its group to its
/// issuer's certificate (RFC 3279 §2.3.2). Were the trust taken from one
/// certificate and the group from another under the same name, anybody could
/// sign for such a key: whoever may choose its generator can choose one under
/// which they know the private key, and can compute a second key for the
/// issuer under which the issuer's real signature over the certificate still
/// verifies.
#[derive(Clone, Copy)]
struct Issuers<'b, 'a> {
    trusted: &'b [Certificate<'a>],
    carried: &'b [Certificate<'a>],
}

/// Who vouches for a certificate.
enum Issuer<'b, 'a> {
    /// A certificate the caller trusts has the issuer's name.
    Trusted(&'b Certificate<'a>),
    /// The caller trusts the certificate itself, so nobody has to.
    Itself,
    /// It is its own issuer, and the caller does not trust it.
    SelfIssued,
    /// A certificate the message carries has the issuer's name.
    Carried(&'b Certificate<'a>),
    /// No certificate has.
    Missing,
}

impl<'b, 'a> Issuers<'b, 'a> {
    /// What the caller trusts comes first, and what the message carries is
    /// asked last, for a certificate that needs somebody's word.
    fn of(&self, certificate: &Certificate<'_>) -> Issuer<'b, 'a> {
        let issued = |issuer: &&'b Certificate<'a>| issuer.subject().matches(certificate.issuer());
        if let Some(anchor) = self.trusted.iter().find(issued) {
            return Issuer::Trusted(anchor);
        }
        if self
            .trusted
            .iter()
            .any(|anchor| anchor.der() == certificate.der())
        {
            return Issuer::Itself;
        }
        if certificate.is_self_issued() {
            return Issuer::SelfIssued;
        }
        self.carried
            .iter()
            .find(issued)
            .map_or(Issuer::Missing, Issuer::Carried)
    }

    /// The group of a DSA key whose certificate leaves it out: the issuer's,
    /// or that one's issuer's (RFC 3279 §2.3.2, RFC 5280 §6.1.4 (d) to (f)).
    ///
    /// `None` where no certificate here says, and where an issuer's key is of
    /// another algorithm, for which RFC 3279 has the certificate rejected.
    fn group_of(&self, certificate: &Certificate<'_>) -> Option<DsaGroup> {
        let own = |certificate: &Certificate<'_>| match certificate
            .subject_public_key_info()
            .public_key()
        {
            PublicKey::Dsa { group, .. } => Some(group.map(|group| DsaGroup {
                p: group.p.to_vec(),
                q: group.q.to_vec(),
                g: group.g.to_vec(),
            })),
            _ => None,
        };
        if let Some(group) = own(certificate)? {
            return Some(group);
        }
        let mut issuer = self.of(certificate);
        for _ in 0..MAX_LINKS {
            let (Issuer::Trusted(above) | Issuer::Carried(above)) = issuer else {
                return None;
            };
            if let Some(group) = own(above)? {
                return Some(group);
            }
            issuer = self.of(above);
        }
        None
    }
}

/// The three numbers a DSA key is used under.
struct DsaGroup {
    p: Vec<u8>,
    q: Vec<u8>,
    g: Vec<u8>,
}

/// Question 4: how far up does the chain go?
///
/// Each link is verified: the issuer's key must actually have signed the
/// child's `TBSCertificate`. A path assembled by name alone is a list of
/// certificates, not a chain, and the difference is the whole point.
fn walk(
    work: &Work<'_>,
    signer: &Certificate<'_>,
    issuers: Issuers<'_, '_>,
    at: Option<i64>,
    weaknesses: &mut Vec<Weakness>,
) -> Chain {
    if issuers.trusted.is_empty() {
        return Chain::NoAnchors;
    }
    let mut current = signer;
    for links in 0..MAX_LINKS {
        let issuer = issuers.of(current);
        let above = match issuer {
            Issuer::Trusted(certificate) | Issuer::Carried(certificate) => certificate,
            Issuer::Itself => {
                return Chain::AnchoredTo {
                    anchor: current.subject().to_rfc4514(),
                    links,
                }
            }
            Issuer::SelfIssued => {
                return Chain::SelfSigned {
                    subject: current.subject().to_rfc4514(),
                }
            }
            Issuer::Missing => {
                return Chain::Incomplete {
                    missing_issuer: current.issuer().to_rfc4514(),
                }
            }
        };
        if let Err(why) = work.verify() {
            return Chain::NotChecked(why);
        }
        if !verifies(current, above, issuers) {
            return Chain::Broken {
                at: above.subject().to_rfc4514(),
            };
        }
        if let Some(instant) = at {
            if !above.validity().contains(instant) {
                weaknesses.push(Weakness::OutsideValidity {
                    subject: above.subject().to_rfc4514(),
                });
            }
        }
        if matches!(issuer, Issuer::Trusted(_)) {
            return Chain::AnchoredTo {
                anchor: above.subject().to_rfc4514(),
                links,
            };
        }
        current = above;
    }
    Chain::Incomplete {
        missing_issuer: format!("more than {MAX_LINKS} links from the signer"),
    }
}

/// Whether `issuer`'s key signed `child`'s `TBSCertificate`.
///
/// Over `child.tbs()`, which is the *stored* encoding: re-encoding it would
/// produce different bytes for any certificate whose DER is not exactly what
/// this engine would emit, and the signature is over what the issuer saw.
///
/// `issuers` is for an issuer whose own DSA key leaves its group to the one
/// above it.
fn verifies(child: &Certificate<'_>, issuer: &Certificate<'_>, issuers: Issuers<'_, '_>) -> bool {
    // A certificate's `signatureAlgorithm` is a *signature* OID —
    // `sha256WithRSAEncryption` — not a digest one, and resolving it through
    // the digest table returns nothing for every certificate ever issued.
    // Doing exactly that made every chain in the corpus read `Broken`, which
    // is the failure mode a chain walk should have: it does not crash and it
    // does not accept, it reports a path that is not a path.
    let algorithm = tinker_pdf_pki::cms::signature_algorithm(child.signature_algorithm().oid());
    let Ok(signature) = child.signature().whole_bytes() else {
        return false;
    };
    match algorithm {
        Some(SignatureAlgorithm::RsaPkcs1v15 {
            digest: Some(digest),
        }) => {
            let Ok(key) = rsa_key(issuer) else {
                return false;
            };
            key_permits_pkcs1_v15(issuer)
                && key
                    .verify_pkcs1_v15_message(digest, child.tbs(), signature)
                    .is_ok()
        }
        Some(SignatureAlgorithm::Ecdsa { digest }) => {
            let Ok(key) = ec_key(issuer) else {
                return false;
            };
            let Ok((r, s)) = tinker_pdf_pki::cms::ecdsa_signature_value(signature) else {
                return false;
            };
            key.verify_message(digest, child.tbs(), r, s).is_ok()
        }
        Some(SignatureAlgorithm::Dsa { digest }) => {
            let Ok(key) = dsa_key(issuer, issuers) else {
                return false;
            };
            let Ok((r, s)) = tinker_pdf_pki::cms::dsa_signature_value(signature) else {
                return false;
            };
            key.verify_message(digest, child.tbs(), r, s).is_ok()
        }
        // RFC 4055 §3.2: a certificate's PSS signature is the same octet
        // string a CMS one is, carried in a BIT STRING; its parameters are the
        // child's `signatureAlgorithm`, and the issuer's key may restrict them.
        Some(SignatureAlgorithm::RsaPss) => {
            let Ok(parameters) = pss::parameters(&child.signature_algorithm()) else {
                return false;
            };
            let Ok(key) = rsa_key(issuer) else {
                return false;
            };
            key_permits_pss(issuer, parameters)
                && key
                    .verify_pss_message(parameters, child.tbs(), signature)
                    .is_ok()
        }
        // Bare `rsaEncryption` names no digest and is not a legal certificate
        // `signatureAlgorithm`; anything else this build cannot name. The walk
        // reports the path as broken rather than pretending to have checked
        // it.
        Some(SignatureAlgorithm::RsaPkcs1v15 { digest: None }) | None => false,
    }
}

/// The certificate's RSA key, published under `rsaEncryption` or under either
/// of RSASSA-PSS's identifiers, or why it is not one to verify with. Which
/// signatures that OID lets it have made is [`key_permits_pkcs1_v15`]'s and
/// [`key_permits_pss`]'s to say, at every call site.
///
/// A key wider than this build verifies with is a key, and what is said of it
/// is how wide it may be: `RsaPublicKey` refuses it before any arithmetic,
/// since what a verification costs grows with a number the document chose.
fn rsa_key(certificate: &Certificate<'_>) -> Result<RsaPublicKey, String> {
    let PublicKey::Rsa { modulus, exponent } = certificate.subject_public_key_info().public_key()
    else {
        return Err("the subject public key is not RSA".to_string());
    };
    RsaPublicKey::new(modulus, exponent).map_err(|refusal| match refusal {
        RsaRefusal::ModulusTooWide => format!(
            "the RSA modulus is wider than the {MAX_RSA_MODULUS_BITS} bits this build verifies with"
        ),
        other => format!("the RSA key was refused: {other:?}"),
    })
}

/// The certificate's DSA key in the group it is used in, or why it is not one
/// to verify with.
///
/// The group comes with the key, so what an elliptic-curve key's curve is
/// known to be has to be checked of it, and [`DsaPublicKey::new`] does: that
/// `q` divides `p - 1`, and that the generator and the key are of order `q`.
/// Under a generator of 1 anybody could sign.
fn dsa_key(
    certificate: &Certificate<'_>,
    issuers: Issuers<'_, '_>,
) -> Result<DsaPublicKey, String> {
    let info = certificate.subject_public_key_info();
    let PublicKey::Dsa { key, .. } = info.public_key() else {
        return Err(if info.algorithm().oid() == oid::DSA {
            "the DSA key is not in the form RFC 3279 §2.3.2 gives one".to_string()
        } else {
            "the subject public key is not DSA".to_string()
        });
    };
    let Some(group) = issuers.group_of(certificate) else {
        return Err(
            "the DSA key's parameters are left to its issuer's certificate, and none that has \
             them is there (RFC 3279 §2.3.2)"
                .to_string(),
        );
    };
    DsaPublicKey::new(&group.p, &group.q, &group.g, key).map_err(|refusal| match refusal {
        DsaRefusal::PrimeTooWide => format!(
            "the DSA prime is wider than the {MAX_DSA_PRIME_BITS} bits this build verifies with"
        ),
        other => format!("the DSA key was refused: {other:?}"),
    })
}

/// The certificate's elliptic-curve key, or why it is not one to verify with.
///
/// Three refusals, and each is a different attack if it is skipped rather than
/// made:
///
/// * **The curve comes from `parameters` and nowhere else.** RFC 5480 §2.1.1
///   puts a named-curve OID there and this reads it; a build that assumed
///   P-256 because the point happened to be 65 bytes would take one on
///   Brainpool's P256r1 for a point of it, and a build that let the
///   *signature* algorithm pick the curve would let the signer pick it.
/// * **Only SEC 1 §2.3.3's uncompressed form is read.** A compressed point
///   needs a square root in the field to recover `y`, and guessing the sign
///   would produce a different key half the time. Declining is the honest
///   answer; there is no compressed point in the corpus to decline.
/// * **The point is checked against the curve equation**, inside
///   [`EcPublicKey::new`]. A point off the curve lies in a group where the
///   discrete logarithm may be easy, which is the invalid-curve attack.
fn ec_key(certificate: &Certificate<'_>) -> Result<EcPublicKey, String> {
    let PublicKey::Ec { curve, point } = certificate.subject_public_key_info().public_key() else {
        return Err("the subject public key is not an elliptic-curve point".to_string());
    };
    let Some(named) = curve else {
        return Err(
            "the key's parameters do not name a curve, which RFC 5480 §2.1.1 requires".to_string(),
        );
    };
    let curve = [
        (oid::SECP256R1, Curve::P256),
        (oid::SECP384R1, Curve::P384),
        (oid::BRAINPOOL_P256R1, Curve::BrainpoolP256r1),
        (oid::BRAINPOOL_P384R1, Curve::BrainpoolP384r1),
        (oid::BRAINPOOL_P512R1, Curve::BrainpoolP512r1),
    ]
    .into_iter()
    .find_map(|(oid, curve)| (oid == named).then_some(curve))
    .ok_or_else(|| {
        format!(
            "the named curve {} is not one this build implements",
            named.to_dotted()
        )
    })?;

    let Some((form, coordinates)) = point.split_first() else {
        return Err("the subject public key holds no point".to_string());
    };
    if *form != 0x04 {
        return Err(format!(
            "the point's form octet is 0x{form:02x}; only SEC 1 §2.3.3's uncompressed 0x04 is read"
        ));
    }
    let width = curve.field_bytes();
    if coordinates.len() != width * 2 {
        return Err(format!(
            "the point is {} octets after its form octet, not the {} {curve:?} takes",
            coordinates.len(),
            width * 2
        ));
    }
    let (x, y) = coordinates.split_at(width);
    EcPublicKey::new(curve, x, y).map_err(|refusal| format!("the point was refused: {refusal:?}"))
}

/// The signer's own certificate, found by whichever identifier it used.
fn find_signer<'a, 'b>(
    signer: &SignerInfo<'_>,
    certificates: &'b [Certificate<'a>],
) -> Option<&'b Certificate<'a>> {
    use tinker_pdf_pki::SignerIdentifier;
    match signer.sid() {
        SignerIdentifier::IssuerAndSerialNumber { issuer, serial, .. } => {
            certificates.iter().find(|certificate| {
                certificate.serial().as_bytes() == serial.as_bytes()
                    && certificate.issuer().matches(issuer)
            })
        }
        SignerIdentifier::SubjectKeyIdentifier(wanted) => {
            certificates.iter().find(|certificate| {
                certificate.extensions().subject_key_identifier() == Some(*wanted)
                    // RFC 5280 §4.2.1.2 method (1) for a certificate that
                    // carries no extension, which is what a version 1
                    // certificate is.
                    || certificate.key_identifier_sha1().as_slice() == *wanted
            })
        }
    }
}

fn describe(
    certificate: &Certificate<'_>,
    signer: &SignerInfo<'_>,
    _all: &[SignerInfo<'_>],
) -> SignerDescription {
    let validity = certificate.validity();
    SignerDescription {
        subject: certificate.subject().to_rfc4514(),
        issuer: certificate.issuer().to_rfc4514(),
        validity: (validity.not_before, validity.not_after),
        claimed_signing_time: signer.signing_time(),
        timestamped: !signer.timestamp_tokens().is_empty(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_anchor_that_is_not_a_certificate_is_refused_when_it_is_added() {
        let mut anchors = TrustAnchors::new();
        assert!(anchors.add(vec![0x30, 0x00]).is_err(), "an empty SEQUENCE");
        assert!(anchors.add(Vec::new()).is_err(), "nothing at all");
        assert!(anchors.is_empty(), "and neither was kept");
    }

    #[test]
    fn the_convenience_needs_all_four_questions_to_agree() {
        let good = Verdict {
            coverage: Coverage::WholeFile,
            cms: CmsState::Read { signers: 1 },
            document_digest: DocumentDigest::Matches,
            signature: SignatureCheck::Verified,
            chain: Chain::AnchoredTo {
                anchor: "CN=A".into(),
                links: 1,
            },
            weaknesses: Vec::new(),
            signer: None,
            timestamps: Vec::new(),
        };
        assert!(good.is_trusted());

        // Each of the four, spoiled on its own.
        let mut coverage = good.clone();
        coverage.coverage = Coverage::Revision { index: 1 };
        assert!(!coverage.is_trusted(), "a revision is not the document");

        let mut digest = good.clone();
        digest.document_digest = DocumentDigest::Differs;
        assert!(!digest.is_trusted());

        let mut signed = good.clone();
        signed.signature = SignatureCheck::Failed;
        assert!(!signed.is_trusted());

        let mut chain = good.clone();
        chain.chain = Chain::SelfSigned {
            subject: "CN=A".into(),
        };
        assert!(!chain.is_trusted(), "self-signed is not anchored");

        // A token whose authority certificate is not fit for timestamping:
        // as a signature's countersignature it says nothing about the
        // signature, and as a document timestamp it is the signature.
        let unfit = |stamps| TimestampVerdict {
            stamps,
            token: CmsState::Read { signers: 1 },
            time: Some(0),
            authority: None,
            imprint: DocumentDigest::Matches,
            signature: SignatureCheck::Verified,
            authority_certificate: AuthorityCertificate::NotForTimestamping,
            chain: Chain::AnchoredTo {
                anchor: "CN=TSA".into(),
                links: 0,
            },
            weaknesses: Vec::new(),
        };
        assert!(!TimestampVerdict::new(Stamped::Document).is_trusted());
        let mut countersigned = good.clone();
        countersigned.timestamps = vec![unfit(Stamped::Signature)];
        assert!(
            countersigned.is_trusted(),
            "a bad countersignature is not a bad signature"
        );
        let mut document = good.clone();
        document.timestamps = vec![unfit(Stamped::Document)];
        assert!(
            !document.is_trusted(),
            "a document timestamp's authority must be fit to stamp"
        );
    }

    /// A document of one signature, OpenSSL's, whose certificate a root signed.
    const SIGNED: &[u8] = include_bytes!("../tests/signature_support/ecdsa-p256.pdf");
    const ROOT: &[u8] = include_bytes!("../tests/signature_support/ecdsa-p256-root.der");

    fn root() -> TrustAnchors {
        let mut anchors = TrustAnchors::new();
        anchors.add(ROOT).expect("the root is a certificate");
        anchors
    }

    /// [`SIGNED`] and an update that adds `count` signature fields, the `/ByteRange` of each
    /// being what `range` makes of its place among them and of how long the whole file is.
    fn signed_and(count: usize, range: impl Fn(u64, u64) -> [u64; 4]) -> Document {
        let written = |length: u64| {
            let mut out = SIGNED.to_vec();
            let mut places = vec![out.len()];
            let fields: String = (0..count)
                .map(|at| format!(" {} 0 R", 7 + 2 * at))
                .collect();
            let catalog = format!(
                "1 0 obj\n<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R{fields}] \
                 /SigFlags 3 >> >>\nendobj\n"
            );
            out.extend_from_slice(catalog.as_bytes());
            for at in 0..count {
                let [a, b, c, d] = range(at as u64, length);
                let field = 7 + 2 * at;
                places.push(out.len());
                out.extend_from_slice(
                    format!(
                        "{field} 0 obj\n<< /FT /Sig /T (S{at}) /V {} 0 R >>\nendobj\n",
                        field + 1
                    )
                    .as_bytes(),
                );
                places.push(out.len());
                out.extend_from_slice(
                    format!(
                        "{} 0 obj\n<< /Type /Sig /Filter /Adobe.PPKLite /SubFilter \
                         /adbe.pkcs7.detached /ByteRange [{a:010} {b:010} {c:010} {d:010}] \
                         /Contents <00> >>\nendobj\n",
                        field + 1
                    )
                    .as_bytes(),
                );
            }
            let xref = out.len();
            let mut table = format!("xref\n1 1\n{:010} 00000 n \n7 {}\n", places[0], 2 * count);
            for place in &places[1..] {
                table.push_str(&format!("{place:010} 00000 n \n"));
            }
            let before = SIGNED.windows(9).rposition(|at| at == b"startxref");
            let before = String::from_utf8_lossy(&SIGNED[before.expect("one") + 9..]);
            let before = before
                .split_whitespace()
                .next()
                .expect("an offset")
                .to_owned();
            table.push_str(&format!(
                "trailer\n<< /Size {} /Root 1 0 R /Prev {before} >>\nstartxref\n{xref}\n%%EOF\n",
                7 + 2 * count
            ));
            out.extend_from_slice(table.as_bytes());
            out
        };
        // Every number is written ten digits wide, so what it is moves nothing.
        let length = written(u64::from(u32::MAX)).len() as u64;
        Document::open(written(length)).expect("it opens")
    }

    /// The verdicts of `document` where `most` may be done for them, and what was.
    fn done_for(document: &Document, anchors: &TrustAnchors, most: u64) -> (Vec<Verdict>, u64) {
        let work = Work::new(document.cos().bytes(), most);
        let verdicts = verdicts_of(&document.signatures(), anchors, None, &work);
        (verdicts, work.done())
    }

    /// Any number of dictionaries may name one CMS over one range, and what it proves is found
    /// out once; and of ranges that begin alike what they begin with is digested once.
    #[test]
    fn what_signatures_share_is_digested_and_verified_once() {
        let alone = Document::open(SIGNED).expect("it opens");
        let signature = &alone.signatures()[0];
        let spans = signature.spans.clone();
        let (verdict, once) = done_for(&alone, &root(), u64::MAX);
        assert!(verdict[0].is_trusted());
        let covered: u64 = spans.iter().map(|span| span.end - span.start).sum();
        assert_eq!(
            once,
            covered + 2 * KEY_OPERATION,
            "itself and its certificate"
        );

        let named = [
            0,
            spans[0].end,
            spans[1].start,
            spans[1].end - spans[1].start,
        ];
        let many = signed_and(50, |_, _| named);
        assert_eq!(many.signatures().len(), 51);
        let (verdicts, done) = done_for(&many, &root(), u64::MAX);
        assert_eq!(done, once, "as for one");
        assert_eq!(verdicts.len(), 51);
        for verdict in &verdicts {
            assert_eq!(verdict.document_digest, DocumentDigest::Matches);
            assert_eq!(verdict.signature, SignatureCheck::Verified);
            assert!(matches!(verdict.chain, Chain::AnchoredTo { .. }));
            assert_eq!(verdict, &verdicts[0]);
        }

        // Each of a range of its own, which ends a byte before the last one's: what is
        // before the CMS is digested once for all, and the CMS verified with each.
        let ends = |at: u64| spans[1].end - at;
        let apart = signed_and(50, |at, _| {
            [0, spans[0].end, spans[1].start, ends(at) - spans[1].start]
        });
        let (verdicts, done) = done_for(&apart, &root(), u64::MAX);
        let tails: u64 = (0..50).map(|at| ends(at) - spans[1].start).sum();
        assert_eq!(done, spans[0].end + tails + 50 * 2 * KEY_OPERATION);
        let matching = |verdict: &&Verdict| verdict.document_digest == DocumentDigest::Matches;
        assert_eq!(
            verdicts.iter().filter(matching).count(),
            2,
            "the range as it was signed"
        );
        let verified = |verdict: &Verdict| verdict.signature == SignatureCheck::Verified;
        assert!(
            verdicts.iter().all(verified),
            "its attributes are what it signs"
        );
    }

    /// What a document asks for past the cap is not done, and is said not to have been: the
    /// signatures that cover less come first, and a check that was begun is ended.
    #[test]
    fn what_there_is_no_work_left_for_is_not_verified() {
        let alone = Document::open(SIGNED).expect("it opens");
        let gap = alone.signatures()[0]
            .contents_at
            .clone()
            .expect("its contents");
        let left = DocumentDigest::NotChecked(Unchecked::TooMuchToVerify);
        let unverified = SignatureCheck::NotChecked(Unchecked::TooMuchToVerify);
        let unwalked = Chain::NotChecked(Unchecked::TooMuchToVerify);

        let head = gap.start;
        let whole = alone.cos().bytes().len() as u64 - (gap.end - gap.start);
        for (most, digest, signature, chain) in [
            (0, false, false, false),
            (1, true, false, false),
            (whole, true, false, false),
            (whole + 1, true, true, false),
            (whole + KEY_OPERATION, true, true, false),
            (whole + KEY_OPERATION + 1, true, true, true),
        ] {
            let (verdicts, done) = done_for(&alone, &root(), most);
            let verdict = &verdicts[0];
            assert_eq!(verdict.cms, CmsState::Read { signers: 1 }, "{most}");
            assert_eq!(verdict.document_digest != left, digest, "{most}");
            assert_eq!(verdict.signature != unverified, signature, "{most}");
            assert_eq!(verdict.chain != unwalked, chain, "{most}");
            let keys = u64::from(signature) + u64::from(chain);
            assert_eq!(
                done,
                if digest { whole } else { 0 } + keys * KEY_OPERATION,
                "{most}"
            );
        }

        // A hundred and fifty that each cover the file but for the CMS and its last bytes, by
        // the call that a caller has.
        let many = signed_and(150, |at, length| [0, head, gap.end, length - gap.end - at]);
        let length = many.cos().bytes().len() as u64;
        let cap = MAX_SIGNATURE_WORK_MULTIPLE * length;
        let (_, unbounded) = done_for(&many, &root(), u64::MAX);
        assert!(unbounded > 3 * cap, "{unbounded} is not much past {cap}");
        let (within, done) = done_for(&many, &root(), cap);
        assert!((cap..cap + length).contains(&done), "{done} of {cap}");
        let verdicts = many.verify_signatures(&root(), None);
        assert_eq!(verdicts, within, "what is done is the cap");
        let is_left = |verdict: &&Verdict| verdict.document_digest == left;
        let refused = verdicts.iter().filter(is_left).count();
        assert!((75..150).contains(&refused), "{refused} of 151");
        assert_eq!(
            verdicts[0].document_digest,
            DocumentDigest::Matches,
            "the shortest range"
        );
        assert_eq!(verdicts[1].signature, unverified, "the longest");
        assert_eq!(verdicts[1].chain, unwalked);
        for verdict in &verdicts {
            assert!(verdict.document_digest != left || verdict.signature == unverified);
        }
    }

    /// The signed documents of the suite take little of what may be done for them.
    #[test]
    fn a_signed_document_is_far_from_the_cap() {
        let support =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/signature_support");
        let mut most = 0;
        let mut read = 0;
        for entry in std::fs::read_dir(support).expect("the fixtures") {
            let path = entry.expect("a file").path();
            if path.extension().and_then(|is| is.to_str()) != Some("pdf") {
                continue;
            }
            let document =
                Document::open(std::fs::read(&path).expect("it reads")).expect("it opens");
            let mut anchors = TrustAnchors::new();
            for of in ["-root.der", "-tsa-root.der"] {
                let name = path
                    .file_stem()
                    .and_then(|name| name.to_str())
                    .expect("a name");
                if let Ok(root) = std::fs::read(path.with_file_name(format!("{name}{of}"))) {
                    anchors.add(root).expect("a certificate");
                }
            }
            assert!(!anchors.is_empty(), "{}", path.display());
            let (_, done) = done_for(&document, &anchors, u64::MAX);
            most = most.max(done.div_ceil(document.cos().bytes().len() as u64));
            read += 1;
        }
        assert_eq!((read, most), (9, 9), "what the cap's own table says");
    }

    /// The distinction the whole module exists to keep: "we did not look" is
    /// not "we looked and it was wrong".
    #[test]
    fn a_check_that_did_not_run_is_not_a_failure() {
        let unchecked = DocumentDigest::NotChecked(Unchecked::NoCms);
        assert_ne!(unchecked, DocumentDigest::Differs);
        assert_ne!(unchecked, DocumentDigest::Matches);

        let unchecked = SignatureCheck::NotChecked(Unchecked::SignerCertificateMissing);
        assert_ne!(unchecked, SignatureCheck::Failed);
        assert_ne!(unchecked, SignatureCheck::Verified);
    }
}
