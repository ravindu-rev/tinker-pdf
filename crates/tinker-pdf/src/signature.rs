//! Digital signatures, read (12.8).
//!
//! A signature in a PDF is a dictionary naming two things: a `/ByteRange`
//! saying which of the file's bytes it covers, and a `/Contents` holding a CMS
//! blob over the digest of those bytes. This module is the first half — it
//! finds the signatures, works out what each one actually covers, and hands
//! back the stored CMS bytes and a digest over the covered spans. Nothing here
//! verifies anything; that arrives with the certificate and CMS parsing in
//! `tinker-pdf-pki`.
//!
//! # Why the coverage is classified rather than reported
//!
//! `/ByteRange` is four numbers a producer wrote, and a reader that trusts
//! them has already lost. The interesting attack is not a forged signature but
//! an honest signature over a range that omits the part of the file that
//! matters — a range that stops short of the end, a range whose gap is not
//! where `/Contents` actually sits. So every span is checked against the file
//! it claims to describe and the answer is a [`Coverage`], not a pair of
//! offsets: `WholeFile` for the one honest shape, `Revision` for a signature
//! over an earlier revision that later incremental updates left intact
//! (7.5.6), and `Suspicious` with the reason named for everything else.
//!
//! # Why `/Contents` is read from the file rather than from the object model
//!
//! Two reasons, and both matter. The gap between the two `/ByteRange` spans is
//! *defined* to be the `/Contents` string, so reading it from the gap is the
//! only reading that can disagree with a lying `/ByteRange` — and a
//! disagreement is exactly what this module exists to notice. And in an
//! encrypted document the object model hands back a *decrypted* string, while
//! a signature covers the bytes as stored; digesting one and parsing the other
//! would be two different documents.
//!
//! # Why two roots rather than one
//!
//! 12.7.4.5 says a signature is the `/V` of a signature field, and a reader
//! that believes only that finds 13 of the 18 signatures in the fetched
//! corpora. The other five are reachable only through the catalog's `/Perms`
//! (12.8.4): three files carry a `/UR3` usage-rights signature and no
//! signature field at all, and one has a `/FT /Sig` annotation in a document
//! with no `/AcroForm`, so no field walk can reach it.
//!
//! Both roots are walked, results deduplicated by object, and every entry says
//! which root found it — because a usage-rights signature grants a reader
//! capabilities and makes no claim about the document's content, and a reader
//! that cannot tell the two apart will report that it does.
//!
//! [`Anchor::MergedField`] is the third shape and **no corpus file needs it**.
//! It is here because a field dictionary carrying `/ByteRange` with no `/V` is
//! unambiguous about what it is, and dropping it would drop a signature
//! silently; it is exercised by a fixture rather than by a document, and this
//! sentence is the record of that.
//!
//! # A trap worth naming
//!
//! An encrypted document's object streams do not decompress until the file key
//! exists, so a signature living in one is invisible until the caller
//! authenticates — `form_fields()` returns nothing and this module honestly
//! reports no signatures. Two corpus files behave that way, and the first
//! reading of one of them made it look as though its producer merged the
//! signature dictionary into the field. It does not; it was simply unread.
//!
//! # The signatures of a document
//!
//! Which there are, what each covers, and what it is written in:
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
//! use tinker_pdf::signature::{Coverage, Signature, SubFilter};
//! use tinker_pdf::DigestAlgorithm;
//!
//! let signatures: Vec<Signature> = document.signatures();
//! let one = &signatures[0];
//! assert_eq!(one.field.as_deref(), Some("Approval"));
//! assert!(one.covers_whole_file() && one.coverage == Coverage::WholeFile);
//! assert_eq!(one.sub_filter.map(SubFilter::name), Some("adbe.pkcs7.detached"));
//! // Another program checks it by these: what it covers, digested, and what the signer made.
//! let digest = one.digest(&document, DigestAlgorithm::Sha256).ok_or("it covers what is there")?;
//! assert_eq!((digest.len(), one.cms()), (32, &[0x30, 0x03, 0x02, 0x01, 0x01][..]));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! One that covers nothing that can be told is there all the same, and says
//! why:
//!
//! ```
//! # let file = br#"%PDF-1.7
//! # 1 0 obj <</Type/Catalog/Pages 2 0 R/AcroForm<</Fields[4 0 R]>>>> endobj
//! # 2 0 obj <</Type/Pages/Kids[3 0 R]/Count 1>> endobj
//! # 3 0 obj <</Type/Page/Parent 2 0 R/MediaBox[0 0 200 100]>> endobj
//! # 4 0 obj <</FT/Sig/T(Approval)/V<</Type/Sig/Filter/Adobe.PPKLite
//! # /Contents<3003020101>>>>> endobj
//! # trailer <</Root 1 0 R>>"#;
//! # let document = tinker_pdf::Document::open(&file[..])?;
//! use tinker_pdf::signature::{Coverage, CoverageDefect, SignatureWarning};
//!
//! let signatures = document.signatures();
//! let one = &signatures[0];
//! assert_eq!(one.coverage, Coverage::Suspicious(CoverageDefect::Missing));
//! assert_eq!(one.warnings, [SignatureWarning::SubFilterMissing]);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! What came after one, held to what its signer permitted:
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
//! # let mut request = tinker_pdf::SigningRequest::new(target, &card);
//! # request.certification = Some(tinker_pdf::Certification::FormFillAndSigning);
//! # let signed = tinker_pdf::Document::open(form)?.editor().save_signed(&after, &request)?;
//! # let signed = tinker_pdf::Document::open(signed.clone())?;
//! # let filled = |value: &str| {
//! #     let mut editor = signed.editor();
//! #     assert!(editor.set_field_value("Name", value));
//! #     tinker_pdf::Document::open(editor.save(&after)).expect("it opens")
//! # };
//! // The form, filled in after it was signed.
//! let document = filled("Mills");
//! let signatures = document.signatures();
//! let since = signatures[0].modifications(&document);
//! assert!(!signatures[0].covers_whole_file());
//! assert!(!since.is_unmodified());
//! assert_eq!(since.disallowed().count(), 0);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # A signature that grants something
//!
//! Some are of no person: the maker of a program grants the reader of a file
//! more than that program would let them do:
//!
//! ```
//! # let file = br#"%PDF-1.7
//! # 1 0 obj <</Type/Catalog/Pages 2 0 R/Perms<</UR3 4 0 R>>>> endobj
//! # 2 0 obj <</Type/Pages/Kids[3 0 R]/Count 1>> endobj
//! # 3 0 obj <</Type/Page/Parent 2 0 R/MediaBox[0 0 200 100]>> endobj
//! # 4 0 obj <</Type/Sig/Filter/Adobe.PPKLite/SubFilter/adbe.pkcs7.detached/Contents<3003020101>
//! # /ByteRange[0 1 2 3]/Reference[<</Type/SigRef/TransformMethod/UR3/TransformParams<<
//! # /Type/TransformParams/V/2.2/P true/Annots[/Create/Print]/Form[/FillIn]>>>>]>> endobj
//! # trailer <</Root 1 0 R>>"#;
//! # let document = tinker_pdf::Document::open(&file[..])?;
//! use tinker_pdf::signature::{Anchor, IgnoredRight, UsageRight, UsageRights};
//!
//! let signatures = document.signatures();
//! let one = &signatures[0];
//! assert!(one.is_usage_rights());
//! assert_eq!(one.anchor, Anchor::Permissions("UR3".to_owned()));
//! let rights: &UsageRights = one.usage_rights.as_ref().ok_or("its rights")?;
//! let names =
//!     rights.granted.iter().map(|one: &UsageRight| format!("{} {}", one.entry(), one.name()));
//! // To save what was done by them comes with the others.
//! assert_eq!(names.collect::<Vec<_>>(), ["Document FullSave", "Annots Create", "Form FillIn"]);
//! // What is no right of the standard's is none here.
//! let ignored: &IgnoredRight = &rights.ignored[0];
//! assert_eq!((ignored.entry.as_str(), ignored.name.as_deref()), ("Annots", Some("Print")));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # What proves a signature later on
//!
//! The certificates and the answers that it was checked by, kept in the
//! document under a name that is made of the signature:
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
//! use tinker_pdf::signature::{SecurityStore, ValidationEntry};
//! use tinker_pdf::{Document, ValidationData, WriteMode, WriteOptions};
//!
//! let own = document.signatures().remove(0);
//! let mut data = ValidationData::new();
//! data.certificates.push(b"a certificate".to_vec());
//! data.signatures.push(own.contents.clone());
//! let mut editor = document.editor();
//! assert!(editor.add_validation_data(&data));
//! // What is saved comes after the file as it is, so that what was signed is there as it was.
//! let update = WriteOptions { mode: WriteMode::Incremental, ..WriteOptions::default() };
//! let kept = Document::open(editor.save(&update))?;
//! let store: SecurityStore = kept.security_store().ok_or("a store")?;
//! let entry: &ValidationEntry = store.entry_for(&own).ok_or("the signature's own")?;
//! assert_eq!((entry.key == own.validation_key(), entry.certificates.len()), (true, 1));
//! assert!(store.warnings.is_empty());
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! And what is no part of such a store is passed over and named:
//!
//! ```
//! # let file = br#"%PDF-1.7
//! # 1 0 obj <</Type/Catalog/Pages 2 0 R/DSS<</Certs(none)>>>> endobj
//! # 2 0 obj <</Type/Pages/Kids[3 0 R]/Count 1>> endobj
//! # 3 0 obj <</Type/Page/Parent 2 0 R/MediaBox[0 0 200 100]>> endobj
//! # trailer <</Root 1 0 R>>"#;
//! # let document = tinker_pdf::Document::open(&file[..])?;
//! use tinker_pdf::signature::SecurityStoreWarning;
//!
//! let store = document.security_store().ok_or("a store")?;
//! let array = "Certs".to_owned();
//! assert_eq!(store.warnings, [SecurityStoreWarning::NotAnArray { store: None, array }]);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # A signature, taken back
//!
//! Its field is a place to sign again:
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
//! use tinker_pdf::signature::{self, ClearedSignature};
//! use tinker_pdf::{Document, WriteOptions};
//!
//! let mut editor = document.editor();
//! let cleared: ClearedSignature = signature::clear(&mut editor, "Approval")?;
//! // No other signature is of a file that has this one.
//! assert!(cleared.covered_by.is_empty());
//! let document = Document::open(editor.save(&WriteOptions::default()))?;
//! assert!(document.signatures().is_empty());
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! What certifies the document, and says what may be done to it, is taken away
//! by a call of its own:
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
//! # let target = tinker_pdf::SigningTarget::NewInvisibleField { name: "Author".to_owned() };
//! # let mut request = tinker_pdf::SigningRequest::new(target, &card);
//! # request.certification = Some(tinker_pdf::Certification::NoChanges);
//! # let signed = tinker_pdf::Document::open(form)?.editor().save_signed(&after, &request)?;
//! # let document = tinker_pdf::Document::open(signed.clone())?;
//! use tinker_pdf::signature::{self, ClearSignatureError};
//! use tinker_pdf::{Certification, Document, WriteOptions};
//!
//! let mut editor = document.editor();
//! let refused = signature::clear(&mut editor, "Author").err();
//! let why = ClearSignatureError::IsCertification(Certification::NoChanges);
//! assert_eq!(refused, Some(why));
//! signature::clear_certification(&mut editor, "Author")?;
//! let document = Document::open(editor.save(&WriteOptions::default()))?;
//! assert!(document.signatures().is_empty());
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use std::collections::{BTreeSet, HashMap};
use std::mem::size_of;
use std::ops::Range;
use std::sync::Arc;

use tinker_pdf_cos::resolve::Looked;
use tinker_pdf_cos::sign::{digest_spans, Certification, DigestAlgorithm, FieldLock};
use tinker_pdf_cos::{decode_text_string, CosDocument, Date, Dict, Field, FieldKind, Name};
use tinker_pdf_cos::{ObjRef, Object, Resolve};

use crate::copies::Copies;
use crate::Document;

mod clear;
mod rights;

pub use clear::{clear, clear_certification, ClearSignatureError, ClearedSignature};
pub use rights::{IgnoredRight, UsageRight, UsageRights};

/// How a signature dictionary was reached, which is part of what it means.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Anchor {
    /// The `/V` of a `/FT /Sig` form field (12.7.4.5) — an author or approval
    /// signature over the document.
    Field,
    /// The field dictionary *is* the signature dictionary: `/ByteRange` and
    /// `/FT /Sig` are siblings and there is no `/V`.
    ///
    /// Not what 12.7.4.5 describes, and no file in the fetched corpora emits
    /// it — this is read because the shape is unambiguous and refusing it
    /// would drop a signature without saying so, not because anything was
    /// measured needing it.
    MergedField,
    /// A catalog `/Perms` entry (12.8.4). `/DocMDP` certifies the document and
    /// restricts what later changes are allowed; `/UR3` and `/UR` grant a
    /// reader extra usage rights and say **nothing** about the content.
    Permissions(String),
}

/// What a signature's `/ByteRange` covers, after checking it against the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Coverage {
    /// Every byte of the file except the one gap holding `/Contents`.
    ///
    /// This is the only shape that means "this signature covers the document
    /// you are looking at".
    WholeFile,
    /// Every byte up to the end of revision `index` of
    /// [`CosDocument::revisions`], with later revisions outside it.
    ///
    /// Legitimate and common: a document signed, then filled in, then signed
    /// again. The earlier signature still proves what it proved; it just does
    /// not prove anything about the bytes that came after. `index` counts the
    /// same way `revisions()` does, newest first.
    Revision {
        /// Index into [`CosDocument::revisions`].
        index: usize,
    },
    /// Anything else, with the reason named.
    Suspicious(CoverageDefect),
}

/// Why a `/ByteRange` could not be read as honest coverage.
///
/// Remedy: trust the signature for nothing: it does not cover the file. Ask
/// whoever signed the document for the file that they signed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CoverageDefect {
    /// No `/ByteRange` at all.
    Missing,
    /// `/ByteRange` is not four numbers. 12.8.1 fixes the count at four — a
    /// longer array would describe a second gap, which is the shape of the
    /// attack this rejects rather than tries to accommodate.
    NotFourNumbers {
        /// How many entries were present.
        count: usize,
    },
    /// A start or a length was not a non-negative integer that fits a file
    /// offset.
    NotAnOffset,
    /// The first span does not start at byte zero, so the file's header is
    /// outside the signature.
    DoesNotStartAtZero {
        /// Where the first span does start.
        first: u64,
    },
    /// The second span starts before the first one ends.
    SpansOverlap,
    /// A span runs past the end of the file, as on a document edited after
    /// signing, where the `/ByteRange` still describes the longer file it was
    /// written against.
    PastEndOfFile {
        /// Where the coverage claims to end.
        end: u64,
        /// How long the file actually is.
        file: u64,
    },
    /// The gap between the spans is not a hexadecimal string, so it is not
    /// where `/Contents` sits — whatever the dictionary says.
    ///
    /// Four corpus signatures reach this, and **not one of them is a document
    /// somebody edited**: in every one the declared gap is exactly as long as
    /// the real `<…>` blob, so the signer wrote a correct `/ByteRange` and a
    /// later full re-serialisation moved it. Two land inside the signature's
    /// own CMS blob, one in an ASCII85 stream, one in XFA markup. **None lands
    /// in an XMP packet**, which this comment claimed until 14 September 2026:
    /// the two corpus files whose gap does fall in XMP declare a coverage that
    /// ends past the end of the file, so they answer
    /// [`CoverageDefect::PastEndOfFile`] before the gap is ever looked at.
    GapIsNotContents,
    /// Coverage stops before the end of the file at a place that is not a
    /// revision boundary, leaving unsigned bytes that no update explains.
    EndsMidFile {
        /// The last byte offset the signature covers.
        covered_to: u64,
    },
    /// The document's signatures say more than the 256 MiB that are read of
    /// what they say, all of them together, and this one says some of what is
    /// not read. Any number of signatures may have one text, or state the same
    /// gap: what one says counts for it, whoever else says it.
    ///
    /// [`Signature::contents`] is empty, so there is nothing to verify, and
    /// what else is absent may have been stated.
    ///
    /// Remedy: none in the engine, which reads no more of what signatures say.
    /// A document so made is made to exhaust its reader.
    Unread,
}

/// How many bytes are read of what the signatures of a document say.
const MOST_SAID: usize = 256 << 20;

/// Something read leniently, or not read at all, while inventorying one
/// signature (ruling 10: every leniency names what it touched).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SignatureWarning {
    /// The field's `/V` is present but is not a dictionary.
    ///
    /// Remedy: have the document signed again: nothing can be verified of this
    /// signature.
    ValueNotADictionary,
    /// `/Contents` is absent from the dictionary. The gap is still decoded if
    /// `/ByteRange` describes one, because the gap is the authority.
    ///
    /// Remedy: none is needed for a verdict: what stands in the file is
    /// verified.
    ContentsMissing,
    /// The gap held characters that are neither hexadecimal digits nor
    /// whitespace.
    ///
    /// Remedy: have the document signed again: the signature is damaged.
    ContentsNotHexadecimal,
    /// The gap held an odd number of hexadecimal digits, so the last one names
    /// half a byte. 7.3.4.3 pads a trailing odd digit with zero and this does
    /// the same, rather than dropping a byte from a signature.
    ///
    /// Remedy: have the document signed again, where it does not verify: the
    /// signature may be damaged.
    ContentsOddDigitCount,
    /// The gap holds the hexadecimal digits but not the `<` and `>` around
    /// them, so the signature covers its own delimiters.
    ///
    /// Accepted, and named, because the two conventions are both in the
    /// corpus and the difference is two bytes — but it is two bytes inside or
    /// outside the digest, so a reader that silently normalised it would be
    /// computing a different number from the one the signer computed.
    ///
    /// Remedy: have the document signed again with a program that leaves both
    /// out of what is signed.
    ContentsGapExcludesDelimiters,
    /// `/SubFilter` names a scheme this build does not know how to verify. It
    /// is still inventoried, because knowing a signature is there matters even
    /// when its scheme does not verify.
    ///
    /// Remedy: verify the signature with the program that made it.
    SubFilterUnknown(String),
    /// `/SubFilter` is absent, so nothing says how `/Contents` is encoded.
    ///
    /// Remedy: have the document signed again with a program that states it.
    SubFilterMissing,
}

/// The `/SubFilter` schemes 12.8.3 defines, and what this build makes of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubFilter {
    /// `adbe.pkcs7.detached` (12.8.3.3.2) — `/Contents` is a detached CMS
    /// `SignedData` whose message digest is over the covered bytes. Seventeen
    /// of the eighteen signed documents in the fetched corpora use this.
    Pkcs7Detached,
    /// `adbe.pkcs7.sha1` (12.8.3.3.1) — the legacy shape, where the CMS
    /// encapsulates the SHA-1 digest of the covered bytes rather than being
    /// detached from it. Deprecated in ISO 32000-2, and verified: the verdict
    /// checks the encapsulated digest against the covered bytes and the
    /// signer's `messageDigest` against the encapsulated digest.
    Pkcs7Sha1,
    /// `adbe.x509.rsa_sha1` (12.8.3.2) — a bare PKCS#1 signature, with the
    /// certificate chain in `/Cert` rather than in `/Contents`.
    X509RsaSha1,
    /// `ETSI.CAdES.detached` — the PAdES profile, a CMS `SignedData` with
    /// additional signed attributes.
    EtsiCadesDetached,
    /// `ETSI.RFC3161` — a document timestamp rather than an author signature.
    EtsiRfc3161,
}

impl SubFilter {
    /// The `/SubFilter` name this stands for.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            SubFilter::Pkcs7Detached => "adbe.pkcs7.detached",
            SubFilter::Pkcs7Sha1 => "adbe.pkcs7.sha1",
            SubFilter::X509RsaSha1 => "adbe.x509.rsa_sha1",
            SubFilter::EtsiCadesDetached => "ETSI.CAdES.detached",
            SubFilter::EtsiRfc3161 => "ETSI.RFC3161",
        }
    }

    fn from_bytes(bytes: &[u8]) -> Option<SubFilter> {
        match bytes {
            b"adbe.pkcs7.detached" => Some(SubFilter::Pkcs7Detached),
            b"adbe.pkcs7.sha1" => Some(SubFilter::Pkcs7Sha1),
            b"adbe.x509.rsa_sha1" => Some(SubFilter::X509RsaSha1),
            b"ETSI.CAdES.detached" => Some(SubFilter::EtsiCadesDetached),
            b"ETSI.RFC3161" => Some(SubFilter::EtsiRfc3161),
            _ => None,
        }
    }
}

/// One signature found in a document.
///
/// Everything here is what the file says plus what checking it against the
/// file established. No field is a verdict.
#[derive(Clone, Debug)]
pub struct Signature {
    /// How the dictionary was reached, which is part of what it claims.
    pub anchor: Anchor,
    /// The fully qualified name of the field holding it (12.7.3.2), when it
    /// was reached through one.
    pub field: Option<String>,
    /// The field object, when there was one.
    pub field_ref: Option<ObjRef>,
    /// The signature dictionary's own object, when it is an indirect one.
    pub value_ref: Option<ObjRef>,
    /// `/Filter` — the handler that produced it, `/Adobe.PPKLite` in practice.
    pub filter: Option<String>,
    /// `/SubFilter`, recognised.
    pub sub_filter: Option<SubFilter>,
    /// `/SubFilter` exactly as written, recognised or not.
    pub sub_filter_name: Option<String>,
    /// The spans `/ByteRange` names, as offsets into the file. Empty when
    /// `/ByteRange` was missing or unreadable.
    pub spans: Vec<Range<u64>>,
    /// What those spans amount to, checked against the file.
    pub coverage: Coverage,
    /// The stored `/Contents` bytes, read from the gap between the spans.
    ///
    /// For `adbe.pkcs7.*` and the ETSI profiles this is DER. Empty when there
    /// was no readable gap.
    pub contents: Vec<u8>,
    /// The byte range of the gap the spans leave.
    pub contents_at: Option<Range<u64>>,
    /// `/M`, the time the signer claims. Unverified by construction: it is a
    /// string the signer wrote, not a timestamp anything countersigned.
    pub signed_at: Option<Date>,
    /// `/Reason`.
    pub reason: Option<String>,
    /// `/Location`.
    pub location: Option<String>,
    /// `/Name`, the signer's own claim about who they are.
    pub name: Option<String>,
    /// `/ContactInfo`.
    pub contact: Option<String>,
    /// `/Reference` with `/TransformMethod /DocMDP` (12.8.2.2): this signature
    /// certifies the document and says what later revisions may change. One
    /// that states no `/P`, or no parameters at all, is of Table 254's default,
    /// [`Certification::FormFillAndSigning`].
    ///
    /// `None` for an ordinary approval signature, which restricts nothing —
    /// and also for a `/DocMDP` whose `/P` is a value 12.8.2.2 does not
    /// define, which is a document saying something meaningless rather than
    /// something strict.
    pub certification: Option<Certification>,
    /// `/Reference` with `/TransformMethod /FieldMDP` (12.8.2.4): the form
    /// fields this signature locks against later change.
    pub field_lock: Option<FieldLock>,
    /// `/Reference` with `/TransformMethod /UR` (12.8.2.3), of a signature
    /// that the catalog's `/Perms` names as `/UR3` or `/UR`: what it lets a
    /// program do with the document.
    ///
    /// `Some` for every signature that [`Signature::is_usage_rights`] is true
    /// of, with nothing granted where it has no such transform, and `None` for
    /// all others: 12.8.4 has the rights given by the permissions dictionary,
    /// and what a signature elsewhere says of them gives none.
    pub usage_rights: Option<UsageRights>,
    /// What was read leniently, or not at all.
    pub warnings: Vec<SignatureWarning>,
}

impl Signature {
    /// The digest of the covered bytes, which is what a CMS `messageDigest`
    /// has to match.
    ///
    /// Returns `None` when the spans do not fit the file — the same condition
    /// that makes [`Coverage::Suspicious`] carry
    /// [`CoverageDefect::PastEndOfFile`] — because digesting a truncated
    /// approximation of what a signature covers produces a number that looks
    /// like an answer and is not one.
    ///
    /// The algorithm is a parameter rather than a field because nothing knows
    /// it until the CMS is parsed, and computing all four eagerly would read
    /// the file four times for the three that get thrown away.
    #[must_use]
    pub fn digest(&self, document: &Document, algorithm: DigestAlgorithm) -> Option<Vec<u8>> {
        digest_spans(document.cos().bytes(), &self.spans, algorithm)
    }

    /// Whether the signature covers every byte of the file it was read from.
    #[must_use]
    pub fn covers_whole_file(&self) -> bool {
        self.coverage == Coverage::WholeFile
    }

    /// [`Signature::contents`] with the reservation's trailing fill removed,
    /// which is what a CMS parser must be handed.
    ///
    /// A signer reserves space before the file is laid out and cannot shrink
    /// it afterwards, so `/Contents` is the blob followed by zero fill
    /// (12.8.1). A DER parser reading the whole reservation refuses it as
    /// trailing bytes — correctly, which is why the trimming happens here
    /// rather than by loosening the parser.
    ///
    /// **Only zeros are trimmed.** If the bytes after the outer structure's
    /// declared length are anything else they are not fill, and the whole
    /// reservation is returned so the parser refuses it. Trimming whatever
    /// follows would be a second reading of a signed structure, which is the
    /// shape of a signature bypass.
    ///
    /// Falls back to the whole of `contents` when no outer structure can be
    /// read, because then there is no declared length to trust.
    #[must_use]
    pub fn cms(&self) -> &[u8] {
        let budget = tinker_pdf_pki::Budget::new(tinker_pdf_pki::Limits::CMS);
        let mut cursor = tinker_pdf_pki::Cursor::new(&self.contents, &budget);
        let Ok(outer) = cursor.read() else {
            return &self.contents;
        };
        let declared = outer.raw().len();
        match self.contents.get(declared..) {
            Some(rest) if rest.iter().all(|byte| *byte == 0) => &self.contents[..declared],
            _ => &self.contents,
        }
    }

    /// What revisions after this signature changed, and whether its own
    /// `/DocMDP` and `/FieldMDP` permit it (12.8.2).
    ///
    /// Empty for a signature covering the whole file, because nothing came
    /// after it, and empty for one whose coverage did not hold up, because
    /// there is then no trustworthy prefix to compare against — the coverage
    /// is what says which.
    #[must_use]
    pub fn modifications(&self, document: &Document) -> crate::mdp::Modifications {
        crate::mdp::modifications(document, self)
    }

    /// The key the document security store files this signature's
    /// validation material under: the SHA-1 of [`Signature::contents`] as
    /// uppercase hexadecimal (ETSI EN 319 142-1 §5.4.2.2) — the writer's own
    /// function, so the two cannot disagree. [`SecurityStore::entry_for`]
    /// looks it up.
    #[must_use]
    pub fn validation_key(&self) -> String {
        tinker_pdf_cos::sign::validation_key(&self.contents)
    }

    /// Whether its dictionary is the object `value`.
    fn is_at(&self, value: Option<ObjRef>) -> bool {
        value.is_some() && self.value_ref == value
    }

    /// Whether this is a usage-rights signature (12.8.4), which grants a
    /// reader capabilities and makes no claim about the document's content.
    /// [`Signature::usage_rights`] has which.
    #[must_use]
    pub fn is_usage_rights(&self) -> bool {
        self.usage_rights.is_some()
    }
}

/// The document security store (ISO 32000-2 12.8.4.3): the catalog's `/DSS`,
/// read back as references to its streams.
///
/// **References, not bytes**, by the precedent `Document::attachments` set:
/// listing what a document carries should not cost what it costs to decode
/// it, and a store may name thousands of streams. `Document::cos` and
/// `CosDocument::stream_decoded` read any one of them, under the per-stream
/// bound every stream read has.
///
/// **Surfaced, never evaluated.** A CRL or an OCSP response is a statement
/// about a moment, and whether it is still fresh is a question with a clock in
/// it, which ruling 4 keeps out of this engine; nothing here parses one, and
/// the verdict does not consult the store.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct SecurityStore {
    /// The store's own object, when it is an indirect one.
    pub object: Option<ObjRef>,
    /// `/Certs`: DER certificates.
    pub certificates: Vec<ObjRef>,
    /// `/CRLs`: DER certificate revocation lists.
    pub crls: Vec<ObjRef>,
    /// `/OCSPs`: DER OCSP responses.
    pub ocsp_responses: Vec<ObjRef>,
    /// `/VRI`: the material filed for particular signatures.
    pub entries: Vec<ValidationEntry>,
    /// What was read leniently or skipped (ruling 10).
    pub warnings: Vec<SecurityStoreWarning>,
}

impl SecurityStore {
    /// The `/VRI` entry filed for `signature`, by
    /// [`Signature::validation_key`].
    #[must_use]
    pub fn entry_for(&self, signature: &Signature) -> Option<&ValidationEntry> {
        let key = signature.validation_key();
        self.entries.iter().find(|entry| entry.key == key)
    }
}

/// One `/VRI` entry: the validation material filed for one signature.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ValidationEntry {
    /// The key, as stored: forty hexadecimal digits naming a signature.
    pub key: String,
    /// `/Cert`.
    pub certificates: Vec<ObjRef>,
    /// `/CRL`.
    pub crls: Vec<ObjRef>,
    /// `/OCSP`.
    pub ocsp_responses: Vec<ObjRef>,
    /// `/TU`: when the material was gathered, as the writer said.
    pub updated: Option<Date>,
}

/// Something in the security store read leniently or skipped, named by the
/// store's object (ruling 10).
///
/// Remedy: write the store again with `DocumentEditor::add_validation_data`,
/// from the certificates, the lists and the answers themselves.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SecurityStoreWarning {
    /// A member of `array` that is not a reference to a stream, skipped.
    NotAStream {
        /// The store's object.
        store: Option<ObjRef>,
        /// Which array: `Certs`, `CRLs`, `OCSPs`, or a `/VRI` entry's
        /// `Cert`, `CRL` or `OCSP`.
        array: String,
    },
    /// A `/VRI` key that is not forty hexadecimal digits, so it names no
    /// signature this reader can match. Kept, and named.
    ///
    /// Remedy: none is needed: what is under the key is used for no signature.
    KeyNotADigest {
        /// The store's object.
        store: Option<ObjRef>,
        /// The key as stored.
        key: String,
    },
    /// A `/VRI` value that is not a dictionary, skipped.
    EntryNotADictionary {
        /// The store's object.
        store: Option<ObjRef>,
        /// Its key.
        key: String,
    },
    /// The catalog's `/DSS` is there and is not a dictionary, so the store is
    /// read as empty. A `/DSS` that is absent or null — a reference to no
    /// object is null (7.3.10) — is no store at all, and not this.
    ///
    /// Remedy: write a store with `DocumentEditor::add_validation_data`.
    NotADictionary {
        /// The store's object, when `/DSS` was a reference.
        store: Option<ObjRef>,
    },
    /// An entry that must be an array of streams is something else, so none
    /// of it was read.
    NotAnArray {
        /// The store's object.
        store: Option<ObjRef>,
        /// Which entry: `Certs`, `CRLs`, `OCSPs`, or a `/VRI` entry's `Cert`,
        /// `CRL` or `OCSP`.
        array: String,
    },
    /// `/VRI` is there and is not a dictionary, so no entry was read.
    VriNotADictionary {
        /// The store's object.
        store: Option<ObjRef>,
    },
    /// A `/VRI` entry's `/TU` is not a date this reader can read (7.9.4), so
    /// the entry is kept with no `updated` time.
    DateUnreadable {
        /// The store's object.
        store: Option<ObjRef>,
        /// The entry's key.
        key: String,
    },
    /// The store lists more than the 256 MiB of references that are read of
    /// it, and what there was no room for reads as empty or absent. Any number
    /// of `/VRI` entries may name one array: it counts for each.
    ///
    /// Remedy: none in the engine, which reads no more of one. A store so made
    /// is made to exhaust its reader.
    Truncated {
        /// The store's object.
        store: Option<ObjRef>,
    },
}

/// Reads the catalog's `/DSS`, if there is one.
///
/// Absent and null are the same (7.3.7), and so is a reference to an object
/// that does not exist (7.3.10): no store. Anything else that is not a
/// dictionary is a store that could not be read, and says so.
pub(crate) fn security_store(document: &Document) -> Option<SecurityStore> {
    security_store_within(document, MOST_SAID)
}

/// [`security_store`], of what it lists no more than `most` bytes.
fn security_store_within(document: &Document, most: usize) -> Option<SecurityStore> {
    let cos = document.cos();
    let catalog = cos.catalog()?;
    let dss_key = cos.intern(b"DSS");
    let (object, value) = match catalog.get(dss_key)? {
        Object::Ref(r) => (Some(*r), cos.get(*r).ok()?),
        other => (None, Arc::new(other.clone())),
    };
    if matches!(*value, Object::Null) {
        return None;
    }
    let mut store = SecurityStore {
        object,
        ..SecurityStore::default()
    };
    let Some(dss) = value.as_dict() else {
        store
            .warnings
            .push(SecurityStoreWarning::NotADictionary { store: object });
        return Some(store);
    };
    let mut copies = Copies::new(most);
    let mut warnings = Vec::new();
    store.certificates = streams(cos, dss, b"Certs", object, &mut warnings, &mut copies);
    store.crls = streams(cos, dss, b"CRLs", object, &mut warnings, &mut copies);
    store.ocsp_responses = streams(cos, dss, b"OCSPs", object, &mut warnings, &mut copies);

    let vri = Looked::key(cos, dss, cos.intern(b"VRI"));
    if !matches!(*vri, Object::Null | Object::Dict(_)) {
        warnings.push(SecurityStoreWarning::VriNotADictionary { store: object });
    }
    if let Some(vri) = vri.as_dict() {
        for (name, value) in vri.iter() {
            let key = cos
                .name_bytes(*name)
                .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
                .unwrap_or_default();
            if key.len() != 40 || !key.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                warnings.push(SecurityStoreWarning::KeyNotADigest {
                    store: object,
                    key: key.clone(),
                });
            }
            let resolved = Looked::at(cos, value);
            let Some(entry) = resolved.as_dict() else {
                warnings.push(SecurityStoreWarning::EntryNotADictionary { store: object, key });
                continue;
            };
            let refused = copies.refused();
            let updated = copies.text(cos, entry, b"TU");
            let updated = updated.as_deref().and_then(tinker_pdf_cos::parse_date);
            let is_read = updated.is_some() || copies.refused() > refused;
            if !is_read && !matches!(*Looked::key(cos, entry, cos.intern(b"TU")), Object::Null) {
                warnings.push(SecurityStoreWarning::DateUnreadable {
                    store: object,
                    key: key.clone(),
                });
            }
            store.entries.push(ValidationEntry {
                certificates: streams(cos, entry, b"Cert", object, &mut warnings, &mut copies),
                crls: streams(cos, entry, b"CRL", object, &mut warnings, &mut copies),
                ocsp_responses: streams(cos, entry, b"OCSP", object, &mut warnings, &mut copies),
                updated,
                key,
            });
        }
    }
    if copies.refused() > 0 {
        warnings.push(SecurityStoreWarning::Truncated { store: object });
    }
    store.warnings = warnings;
    Some(store)
}

/// The stream references in `dict`'s array `key`; anything else is skipped
/// and named, and none is read where `copies` does not do for them all.
fn streams(
    cos: &CosDocument,
    dict: &Dict,
    key: &[u8],
    store: Option<ObjRef>,
    warnings: &mut Vec<SecurityStoreWarning>,
    copies: &mut Copies,
) -> Vec<ObjRef> {
    let array = Looked::key(cos, dict, cos.intern(key));
    let Some(items) = array.as_array() else {
        // Absent is an empty list; anything else is a list that could not be
        // read, and is named.
        if !matches!(*array, Object::Null) {
            warnings.push(SecurityStoreWarning::NotAnArray {
                store,
                array: String::from_utf8_lossy(key).into_owned(),
            });
        }
        return Vec::new();
    };
    if !copies.charge(items.len().saturating_mul(size_of::<ObjRef>())) {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(items.len());
    let mut skipped = false;
    for item in items {
        match item {
            Object::Ref(r) if matches!(cos.get(*r).as_deref(), Ok(Object::Stream(_))) => {
                out.push(*r);
            }
            _ => skipped = true,
        }
    }
    // One warning per array rather than per member: a store of ten thousand
    // bad members is one finding, not ten thousand.
    if skipped {
        warnings.push(SecurityStoreWarning::NotAStream {
            store,
            array: String::from_utf8_lossy(key).into_owned(),
        });
    }
    out
}

/// One signature dictionary and how it was reached, before it is read.
#[derive(Clone)]
struct Candidate {
    anchor: Anchor,
    field: Option<String>,
    field_ref: Option<ObjRef>,
    value_ref: Option<ObjRef>,
    dict: Dict,
    warnings: Vec<SignatureWarning>,
}

impl Candidate {
    /// The signature that `field` has, if it is a signature field and has one.
    fn of_field(doc: &dyn Resolve, keys: &Keys, field: &Field) -> Option<Candidate> {
        if field.kind != FieldKind::Signature {
            return None;
        }
        let object = doc.get(field.reference).ok()?;
        let of_it = object.as_dict()?;
        let reached = |anchor: Anchor, value_ref: Option<ObjRef>, dict: Dict| Candidate {
            anchor,
            field: Some(field.name.clone()),
            field_ref: Some(field.reference),
            value_ref,
            dict,
            warnings: Vec::new(),
        };

        let value_ref = of_it.get(keys.value).and_then(Object::as_objref);
        let resolved = doc.resolve_key(of_it, keys.value);
        if let Some(sig) = resolved.as_dict() {
            return Some(reached(Anchor::Field, value_ref, sig.clone()));
        }

        // 12.7.4.5 says the dictionary is the `/V`. One commercial signing
        // service writes `/ByteRange` and `/FT /Sig` as siblings instead, and
        // refusing to read that would drop a real signature on the floor.
        if of_it.get(keys.byte_range).is_some() {
            let own = Some(field.reference);
            return Some(reached(Anchor::MergedField, own, of_it.clone()));
        }

        of_it.get(keys.value)?;
        Some(Candidate {
            warnings: vec![SignatureWarning::ValueNotADictionary],
            ..reached(Anchor::Field, value_ref, Dict::default())
        })
    }

    /// Whether this is the signature `other` is: of one field, or of one object.
    fn is(&self, other: &Candidate) -> bool {
        let is_one = |own: Option<ObjRef>, other: Option<ObjRef>| own.is_some() && own == other;
        is_one(self.field_ref, other.field_ref) || is_one(self.value_ref, other.value_ref)
    }
}

/// Every signature in the document, field signatures first, then `/Perms`.
///
/// A signature field with no `/V` and no `/ByteRange` of its own is not a
/// signature — it is a place for one — and is left to
/// [`Document::form_fields`], which already lists it.
pub(crate) fn signatures(document: &Document) -> Vec<Signature> {
    signatures_in(document.cos(), MOST_SAID)
}

/// The signature `of` as `signed`, an earlier revision of its document, has it:
/// none, where its dictionary came later.
pub(crate) fn as_signed(signed: &CosDocument, of: &Signature) -> Option<Signature> {
    let is_it = |signature: &Signature| match of.value_ref {
        Some(at) => signature.value_ref == Some(at),
        None => signature.anchor == of.anchor && signature.field_ref == of.field_ref,
    };
    signatures_in(signed, MOST_SAID).into_iter().find(is_it)
}

/// The signatures of `fields`, all of the document's that `doc` is a view of, and then those
/// that its `/Perms` alone names.
fn standing(doc: &dyn Resolve, keys: &Keys, fields: &[Field]) -> Vec<Candidate> {
    let mut seen: BTreeSet<(u32, u16)> = BTreeSet::new();
    let mut candidates = Vec::new();
    for field in fields {
        let Some(candidate) = Candidate::of_field(doc, keys, field) else {
            continue;
        };
        // A value that is no dictionary is no signature that another field may have too.
        if candidate.warnings.is_empty() && !remember(&mut seen, candidate.value_ref) {
            continue;
        }
        candidates.push(candidate);
    }
    collect_permissions(doc, keys, &mut seen, &mut candidates);
    candidates
}

/// [`signatures`], of what they say no more than `most` bytes.
fn signatures_in(cos: &CosDocument, most: usize) -> Vec<Signature> {
    let keys = Keys::new(cos);
    let candidates = standing(cos, &keys, &tinker_pdf_cos::fields(cos));

    let mut revisions = HashMap::new();
    for (index, revision) in cos.revisions().iter().enumerate() {
        revisions.entry(revision.byte_range.end).or_insert(index);
    }
    let mut said = Said::new(most);
    let grants = |of: &Candidate| matches!(&of.anchor, Anchor::Permissions(key) if key == "UR3");
    said.has_ur3 = candidates.iter().any(grants);
    candidates
        .into_iter()
        .map(|candidate| read(cos, &keys, &revisions, candidate, &mut said))
        .collect()
}

/// What a document's signatures say, all of them together.
struct Said {
    /// What may be copied of it still.
    copies: Copies,
    /// What the `/Reference` arrays say that are objects of their own, each
    /// gone through once.
    transforms: HashMap<ObjRef, Transforms>,
    /// Whether one of them is a usage-rights signature under `/UR3`, by which
    /// Table 255 has what the rights of the document imply.
    has_ur3: bool,
}

impl Said {
    fn new(most: usize) -> Said {
        Said {
            copies: Copies::new(most),
            transforms: HashMap::new(),
            has_ur3: false,
        }
    }

    /// What the `/Reference` array of `sig` says.
    fn transforms(&mut self, doc: &dyn Resolve, sig: &Dict, keys: &Keys) -> Transforms {
        match sig.get(keys.reference) {
            Some(Object::Ref(at)) => {
                let stated = self.transforms.entry(*at);
                stated.or_insert_with(|| transforms(doc, sig, keys)).clone()
            }
            _ => transforms(doc, sig, keys),
        }
    }

    /// What `sig` says of the changes that may be made after it: its certification
    /// (12.8.2.2) and the fields it locks (12.8.2.4).
    fn claims(
        &mut self,
        doc: &dyn Resolve,
        sig: &Dict,
        keys: &Keys,
    ) -> (Option<Certification>, Option<FieldLock>) {
        let Transforms {
            certification,
            lock,
            ..
        } = self.transforms(doc, sig, keys);
        let lock = lock.and_then(|lock| field_lock(doc, &lock, keys, &mut self.copies));
        (certification, lock)
    }
}

/// The dictionary keys this module interns once rather than per signature.
struct Keys {
    byte_range: Name,
    sub_filter: Name,
    modified: Name,
    reason: Name,
    location: Name,
    signer: Name,
    contact: Name,
    value: Name,
    perms: Name,
    reference: Name,
    transform_method: Name,
    transform_params: Name,
    permissions: Name,
    action: Name,
    fields: Name,
}

impl Keys {
    fn new(cos: &dyn Resolve) -> Keys {
        Keys {
            byte_range: cos.intern(b"ByteRange"),
            sub_filter: cos.intern(b"SubFilter"),
            modified: cos.intern(b"M"),
            reason: cos.intern(b"Reason"),
            location: cos.intern(b"Location"),
            signer: cos.intern(b"Name"),
            contact: cos.intern(b"ContactInfo"),
            value: cos.intern(b"V"),
            perms: cos.intern(b"Perms"),
            reference: cos.intern(b"Reference"),
            transform_method: cos.intern(b"TransformMethod"),
            transform_params: cos.intern(b"TransformParams"),
            permissions: cos.intern(b"P"),
            action: cos.intern(b"Action"),
            fields: cos.intern(b"Fields"),
        }
    }
}

fn remember(seen: &mut BTreeSet<(u32, u16)>, reference: Option<ObjRef>) -> bool {
    match reference {
        Some(r) => seen.insert((r.num, r.gen)),
        // A direct dictionary has no identity to deduplicate on, and two
        // direct signature dictionaries in one file are two signatures.
        None => true,
    }
}

/// 12.8.4: the catalog's `/Perms` entries, each of which is a signature
/// dictionary that need not be any field's value.
///
/// Three corpus files carry a signature this way and no other, and one more is
/// a `/FT /Sig` annotation in a document with no `/AcroForm` at all, so no
/// field walk can reach it.
fn collect_permissions(
    cos: &dyn Resolve,
    keys: &Keys,
    seen: &mut BTreeSet<(u32, u16)>,
    into: &mut Vec<Candidate>,
) {
    let Some(catalog) = cos.catalog() else {
        return;
    };
    let perms = cos.resolve_key(&catalog, keys.perms);
    let Some(perms) = perms.as_dict() else {
        return;
    };
    for (key, value) in perms.iter() {
        let Some(label) = cos.name_bytes(*key) else {
            continue;
        };
        let value_ref = value.as_objref();
        let resolved = cos.resolve(value);
        let Some(sig) = resolved.as_dict() else {
            continue;
        };
        if sig.get(keys.byte_range).is_none() {
            continue;
        }
        if !remember(seen, value_ref) {
            continue;
        }
        into.push(Candidate {
            anchor: Anchor::Permissions(String::from_utf8_lossy(&label).into_owned()),
            field: None,
            field_ref: None,
            value_ref,
            dict: sig.clone(),
            warnings: Vec::new(),
        });
    }
}

fn read(
    cos: &CosDocument,
    keys: &Keys,
    revisions: &HashMap<u64, usize>,
    candidate: Candidate,
    said: &mut Said,
) -> Signature {
    let refused = said.copies.refused();
    let bytes = cos.bytes();
    let file_len = bytes.len() as u64;
    let sig = &candidate.dict;
    let mut warnings = candidate.warnings;

    let (spans, from_range) = read_byte_range(cos, sig, keys.byte_range, file_len);
    let gap = match spans.as_slice() {
        [first, second] => second.start.saturating_sub(first.end),
        _ => 0,
    };
    let gap = usize::try_from(gap).unwrap_or(usize::MAX);
    let (contents, contents_at, gap) = if said.copies.charge(gap) {
        read_contents(bytes, &spans, &mut warnings)
    } else {
        (Vec::new(), None, Gap::Elsewhere)
    };
    if sig.get(Name::CONTENTS).is_none() && !spans.is_empty() {
        warnings.push(SignatureWarning::ContentsMissing);
    }

    let coverage = match from_range {
        Ok(()) => classify(revisions, bytes, &spans, gap),
        Err(defect) => Coverage::Suspicious(defect),
    };

    let (certification, field_lock) = said.claims(cos, sig, keys);
    let usage_rights = match &candidate.anchor {
        Anchor::Permissions(key) if key == "UR3" || key == "UR" => {
            let grant = said.transforms(cos, sig, keys).grant;
            let by = rights::GrantedBy {
                is_ur3: key == "UR3",
                has_ur3: said.has_ur3,
            };
            Some(rights::read(cos, grant.as_deref(), by, &mut said.copies))
        }
        _ => None,
    };
    let copies = &mut said.copies;

    let mut named = |key: Name| {
        let name = cos.name_bytes(Looked::key(cos, sig, key).as_name()?)?;
        copies.charge(name.len()).then_some(name)
    };
    let filter = named(Name::FILTER);
    let sub_filter_bytes = named(keys.sub_filter);
    let recognised = sub_filter_bytes.as_deref().and_then(SubFilter::from_bytes);
    let sub_filter_name = sub_filter_bytes
        .as_deref()
        .map(|bytes| String::from_utf8_lossy(bytes).into_owned());
    match (&sub_filter_name, recognised) {
        (None, _) if copies.refused() > refused => {}
        (None, _) => warnings.push(SignatureWarning::SubFilterMissing),
        (Some(name), None) => warnings.push(SignatureWarning::SubFilterUnknown(name.clone())),
        (Some(_), Some(_)) => {}
    }

    let mut text = |key: Name| {
        let text = Looked::key(cos, sig, key);
        let text = &text.as_string()?.bytes;
        let is_read = copies.charge(text.len());
        is_read.then(|| decode_text_string(text))
    };
    let signed_at = text(keys.modified);
    let reason = text(keys.reason);
    let location = text(keys.location);
    let name = text(keys.signer);
    let contact = text(keys.contact);

    let (contents, coverage) = if copies.refused() == refused {
        (contents, coverage)
    } else {
        let unread = Coverage::Suspicious(CoverageDefect::Unread);
        (Vec::new(), unread)
    };
    Signature {
        anchor: candidate.anchor,
        field: candidate.field,
        field_ref: candidate.field_ref,
        value_ref: candidate.value_ref,
        filter: filter.map(|bytes| String::from_utf8_lossy(&bytes).into_owned()),
        sub_filter: recognised,
        sub_filter_name,
        spans,
        coverage,
        contents,
        contents_at,
        signed_at: signed_at.as_deref().and_then(tinker_pdf_cos::parse_date),
        reason,
        location,
        name,
        contact,
        certification,
        field_lock,
        usage_rights,
        warnings,
    }
}

/// 12.8.2: what the transforms of a `/Reference` array say, which is where a
/// signature stops being a claim about bytes and becomes a claim about what may
/// change.
#[derive(Clone, Default)]
struct Transforms {
    certification: Option<Certification>,
    /// The entry of the array that says which fields are locked.
    lock: Option<Arc<Object>>,
    /// The entry of the array that says which rights are granted.
    grant: Option<Arc<Object>>,
}

/// The methods are read from the same array in one pass, because a signature
/// may carry several and reading it twice would be two chances to disagree
/// about what it said. Of two entries of one method the last says it. The
/// method of Table 255 is called by the name of the entry that has the
/// signature as well as by its own.
fn transforms(cos: &dyn Resolve, sig: &Dict, keys: &Keys) -> Transforms {
    let array = Looked::key(cos, sig, keys.reference);
    let entries = array.as_array().unwrap_or_default();
    let (mut certification, mut lock, mut grant) = (None, None, None);
    for entry in entries {
        let reference = Looked::at(cos, entry);
        let Some(reference) = reference.as_dict() else {
            continue;
        };
        let method = Looked::key(cos, reference, keys.transform_method).as_name();
        let Some(method) = method.and_then(|name| cos.name_bytes(name)) else {
            continue;
        };
        // Table 253: a method's parameters are optional, and Table 254 gives
        // the level a default, which Table 256 does not give a lock.
        let params = Looked::key(cos, reference, keys.transform_params);
        match (method.as_ref(), params.as_dict()) {
            (b"DocMDP", params) => {
                let level = params.map(|params| Looked::key(cos, params, keys.permissions));
                certification = match level.as_deref() {
                    None | Some(Object::Null) => Some(Certification::FormFillAndSigning),
                    Some(level) => level.as_int().and_then(Certification::from_level),
                };
            }
            (b"FieldMDP", Some(_)) => lock = Some(entry),
            (b"UR" | b"UR3", _) => grant = Some(entry),
            _ => {}
        }
    }
    let held = |entry: Option<&Object>| entry.map(|entry| Arc::new(entry.clone()));
    Transforms {
        certification,
        lock: held(lock),
        grant: held(grant),
    }
}

/// 12.8.2.4 Table 257's `/Action` and `/Fields`, as `entry` of a `/Reference`
/// array states them.
fn field_lock(
    cos: &dyn Resolve,
    entry: &Object,
    keys: &Keys,
    copies: &mut Copies,
) -> Option<FieldLock> {
    let reference = Looked::at(cos, entry);
    let params = Looked::key(cos, reference.as_dict()?, keys.transform_params);
    let params = params.as_dict()?;
    let action = Looked::key(cos, params, keys.action).as_name();
    let action = action.and_then(|name| cos.name_bytes(name))?;
    let mut named = || -> Vec<String> {
        let fields = Looked::key(cos, params, keys.fields);
        let fields = fields.as_array().unwrap_or_default();
        let mut names = Vec::new();
        if !copies.charge(fields.len().saturating_mul(size_of::<String>())) {
            return names;
        }
        for field in fields {
            let field = Looked::at(cos, field);
            let Some(name) = field.as_string() else {
                continue;
            };
            if !copies.charge(name.bytes.len()) {
                break;
            }
            names.push(decode_text_string(&name.bytes));
        }
        names
    };
    match action.as_ref() {
        b"All" => Some(FieldLock::All),
        b"Include" => Some(FieldLock::Include(named())),
        b"Exclude" => Some(FieldLock::Exclude(named())),
        // An `/Action` outside the three 12.8.2.4 defines locks nothing, which
        // is the reading that does not invent a restriction the file did not
        // ask for.
        _ => None,
    }
}

/// `/ByteRange` as spans, with the checks that do not need the file's
/// revisions.
///
/// Splitting the checks in two is deliberate: everything here is arithmetic on
/// four numbers and holds whatever the document is, while [`classify`] needs
/// to know where the revision boundaries are.
fn read_byte_range(
    cos: &CosDocument,
    sig: &Dict,
    key: Name,
    file_len: u64,
) -> (Vec<Range<u64>>, Result<(), CoverageDefect>) {
    let object = cos.resolve_key(sig, key);
    let Some(array) = object.as_array() else {
        return (Vec::new(), Err(CoverageDefect::Missing));
    };
    if array.len() != 4 {
        return (
            Vec::new(),
            Err(CoverageDefect::NotFourNumbers { count: array.len() }),
        );
    }

    let mut numbers = [0u64; 4];
    for (slot, entry) in numbers.iter_mut().zip(array) {
        let resolved = cos.resolve(entry);
        let Some(value) = resolved
            .as_int()
            .and_then(|value| u64::try_from(value).ok())
        else {
            return (Vec::new(), Err(CoverageDefect::NotAnOffset));
        };
        *slot = value;
    }

    let [first_at, first_len, second_at, second_len] = numbers;
    let (Some(first_end), Some(second_end)) = (
        first_at.checked_add(first_len),
        second_at.checked_add(second_len),
    ) else {
        return (Vec::new(), Err(CoverageDefect::NotAnOffset));
    };

    if first_at != 0 {
        return (
            Vec::new(),
            Err(CoverageDefect::DoesNotStartAtZero { first: first_at }),
        );
    }
    if second_at < first_end {
        return (Vec::new(), Err(CoverageDefect::SpansOverlap));
    }
    if second_end > file_len {
        return (
            Vec::new(),
            Err(CoverageDefect::PastEndOfFile {
                end: second_end,
                file: file_len,
            }),
        );
    }

    (vec![first_at..first_end, second_at..second_end], Ok(()))
}

/// What the gap between the spans turned out to hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Gap {
    /// `<` hex `>`, the delimiters inside the gap.
    Delimited,
    /// The hexadecimal digits alone, with `<` and `>` covered by the
    /// signature.
    Tight,
    /// Anything else, which means `/ByteRange` does not point at `/Contents`.
    Elsewhere,
}

/// The `/Contents` bytes, taken from the gap the spans leave.
///
/// # The two conventions, both in the corpus
///
/// Seven of the nine well-formed signed files put the `<` and `>` **inside**
/// the gap, so the signature does not cover its own delimiters. One puts them
/// outside, covering them. Both are read; the second is named, because the
/// difference is two bytes and two bytes inside or outside a digest is a
/// different digest.
fn read_contents(
    bytes: &[u8],
    spans: &[Range<u64>],
    warnings: &mut Vec<SignatureWarning>,
) -> (Vec<u8>, Option<Range<u64>>, Gap) {
    let [first, second] = spans else {
        return (Vec::new(), None, Gap::Elsewhere);
    };
    let at = first.end..second.start;
    let (Ok(start), Ok(end)) = (usize::try_from(at.start), usize::try_from(at.end)) else {
        return (Vec::new(), None, Gap::Elsewhere);
    };
    let Some(gap) = bytes.get(start..end) else {
        return (Vec::new(), None, Gap::Elsewhere);
    };

    let trimmed = trim(gap);
    let (digits, shape) = match (trimmed.first(), trimmed.last()) {
        (Some(b'<'), Some(b'>')) if trimmed.len() >= 2 => {
            (&trimmed[1..trimmed.len() - 1], Gap::Delimited)
        }
        // 7.3.4.2: the delimiters sit just outside the gap, so the bytes
        // bracketing it have to be the ones the dictionary would have written.
        _ if start > 0 && bytes.get(start - 1) == Some(&b'<') && bytes.get(end) == Some(&b'>') => {
            warnings.push(SignatureWarning::ContentsGapExcludesDelimiters);
            (trimmed, Gap::Tight)
        }
        _ => return (Vec::new(), Some(at), Gap::Elsewhere),
    };

    let mut nibbles: Vec<u8> = Vec::with_capacity(digits.len());
    let mut clean = true;
    for byte in digits {
        if byte.is_ascii_whitespace() {
            continue;
        }
        match hex_value(*byte) {
            Some(value) => nibbles.push(value),
            None => clean = false,
        }
    }
    if !clean {
        warnings.push(SignatureWarning::ContentsNotHexadecimal);
        return (Vec::new(), Some(at), Gap::Elsewhere);
    }
    if nibbles.len() % 2 == 1 {
        warnings.push(SignatureWarning::ContentsOddDigitCount);
        nibbles.push(0);
    }

    let decoded = nibbles
        .chunks_exact(2)
        .map(|pair| (pair[0] << 4) | pair[1])
        .collect();
    (decoded, Some(at), shape)
}

fn trim(bytes: &[u8]) -> &[u8] {
    let start = bytes
        .iter()
        .position(|byte| !byte.is_ascii_whitespace())
        .unwrap_or(bytes.len());
    let end = bytes
        .iter()
        .rposition(|byte| !byte.is_ascii_whitespace())
        .map_or(start, |at| at + 1);
    &bytes[start..end]
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Whether coverage ending at `covered` reaches `boundary`, allowing for the
/// end-of-line marker after `%%EOF`.
///
/// 7.5.5 ends the `%%EOF` line with an EOL marker, and `Revision::byte_range`
/// stops just past `%%EOF` itself — so a signer who included the marker and
/// one who did not are describing the same revision, two bytes apart. The
/// corpus contains the difference: `prefilled_f1040.pdf` covers to 299 340
/// where the revision ends at 299 339, and reading that as unsigned trailing
/// bytes would call a perfectly ordinary sign-then-update document suspicious.
///
/// The tolerance is exactly the EOL bytes and no others: at most two, and only
/// if they really are carriage returns or line feeds in the file.
fn reaches(bytes: &[u8], covered: u64, boundary: u64) -> bool {
    if covered == boundary {
        return true;
    }
    let Some(extra) = covered.checked_sub(boundary) else {
        return false;
    };
    if extra > 2 {
        return false;
    }
    let (Ok(from), Ok(to)) = (usize::try_from(boundary), usize::try_from(covered)) else {
        return false;
    };
    bytes
        .get(from..to)
        .is_some_and(|run| run.iter().all(|byte| *byte == b'\r' || *byte == b'\n'))
}

/// What the spans amount to, once the file's revision boundaries are known.
fn classify(
    revisions: &HashMap<u64, usize>,
    bytes: &[u8],
    spans: &[Range<u64>],
    gap: Gap,
) -> Coverage {
    if gap == Gap::Elsewhere {
        return Coverage::Suspicious(CoverageDefect::GapIsNotContents);
    }
    let Some(last) = spans.last() else {
        return Coverage::Suspicious(CoverageDefect::Missing);
    };
    let file_len = bytes.len() as u64;
    // The whole file, allowing the signer to have stopped before the final
    // end-of-line marker rather than after it.
    if last.end == file_len || reaches(bytes, file_len, last.end) {
        return Coverage::WholeFile;
    }
    // 7.5.6: a signature over an earlier revision covers exactly that
    // revision's bytes, and the updates after it are legitimately outside.
    let boundaries = (0..=2).filter_map(|marker| last.end.checked_sub(marker));
    let reached = boundaries.filter(|boundary| reaches(bytes, last.end, *boundary));
    let index = reached
        .filter_map(|boundary| revisions.get(&boundary))
        .min();
    match index {
        Some(index) => Coverage::Revision { index: *index },
        None => Coverage::Suspicious(CoverageDefect::EndsMidFile {
            covered_to: last.end,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The property milestone 1 exists to establish: a byte inside the covered
    /// range changes the digest, and a byte inside the gap does not.
    #[test]
    fn a_flipped_byte_inside_the_range_flips_the_digest_and_one_in_the_gap_does_not() {
        let original = b"0123456789".to_vec();
        let spans = [0..4u64, 6..10u64];
        let before = digest_spans(&original, &spans, DigestAlgorithm::Sha256).unwrap();

        let mut inside = original.clone();
        inside[2] ^= 0x01;
        let after_inside = digest_spans(&inside, &spans, DigestAlgorithm::Sha256).unwrap();
        assert_ne!(
            before, after_inside,
            "a covered byte must change the digest"
        );

        let mut in_gap = original.clone();
        in_gap[5] ^= 0x01;
        let after_gap = digest_spans(&in_gap, &spans, DigestAlgorithm::Sha256).unwrap();
        assert_eq!(before, after_gap, "the gap is outside the signature");
    }

    #[test]
    fn the_subfilter_names_round_trip() {
        for filter in [
            SubFilter::Pkcs7Detached,
            SubFilter::Pkcs7Sha1,
            SubFilter::X509RsaSha1,
            SubFilter::EtsiCadesDetached,
            SubFilter::EtsiRfc3161,
        ] {
            assert_eq!(
                SubFilter::from_bytes(filter.name().as_bytes()),
                Some(filter),
                "{filter:?}"
            );
        }
    }

    /// Both conventions the corpus contains, and the difference named.
    #[test]
    fn a_delimited_gap_and_a_tight_one_both_decode_and_only_one_is_silent() {
        let delimited = b"AAAA<0a0B>BBBB".to_vec();
        let mut warnings = Vec::new();
        let (contents, at, shape) = read_contents(&delimited, &[0..4u64, 10..14u64], &mut warnings);
        assert_eq!(contents, vec![0x0a, 0x0b]);
        assert_eq!(at, Some(4..10));
        assert!(shape == Gap::Delimited && warnings.is_empty());

        let tight = b"AAAA<0a0B>BBBB".to_vec();
        let mut warnings = Vec::new();
        let (contents, _, shape) = read_contents(&tight, &[0..5u64, 9..14u64], &mut warnings);
        assert_eq!(contents, vec![0x0a, 0x0b], "the same bytes either way");
        assert_eq!(shape, Gap::Tight);
        assert_eq!(
            warnings,
            vec![SignatureWarning::ContentsGapExcludesDelimiters],
            "covering its own delimiters is worth saying"
        );
    }

    /// Any number of `/VRI` entries may name one list, which counts for each.
    /// The store says so once where there is no room for all of them.
    #[test]
    fn a_security_store_is_listed_up_to_a_bound() {
        let entry = |at: u32| format!("/{at:040} << /Cert 5 0 R /CRL [6 0 R] /TU 7 0 R >>");
        let file = format!(
            "%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R /DSS 4 0 R >>\nendobj\n\
             2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\n\
             4 0 obj\n<< /Certs 5 0 R /VRI << {} {} >> >>\nendobj\n\
             5 0 obj\n[6 0 R 6 0 R 6 0 R]\nendobj\n\
             6 0 obj\n<< /Length 1 >>\nstream\n0\nendstream\nendobj\n\
             7 0 obj\n(D:20260102030405Z)\nendobj\n\
             trailer\n<< /Size 8 /Root 1 0 R >>\n%%EOF\n",
            entry(1),
            entry(2)
        );
        let document = Document::open(file.into_bytes()).expect("it opens");
        let (one, date) = (size_of::<ObjRef>(), "D:20260102030405Z".len());
        // Its certificates, and for each entry its date, its certificates and
        // its revocation list.
        let whole = 3 * one + 2 * (date + 3 * one + one);
        for (most, lists, is_dated) in [
            (whole, [3, 3, 1, 3, 1], [true, true]),
            (whole - 1, [3, 3, 1, 3, 0], [true, true]),
            (whole - one - 1, [3, 3, 1, 0, 1], [true, true]),
            (3 * one, [3, 0, 0, 0, 0], [false, false]),
            (0, [0, 0, 0, 0, 0], [false, false]),
        ] {
            let store = security_store_within(&document, most).expect("a store");
            let [first, second] = store.entries.as_slice() else {
                panic!("both entries, not {}", store.entries.len())
            };
            let read = [&store.certificates, &first.certificates, &first.crls];
            let read = read.into_iter().chain([&second.certificates, &second.crls]);
            assert_eq!(
                read.map(Vec::len).collect::<Vec<_>>(),
                lists,
                "{most} bytes"
            );
            let dated = [first, second].map(|entry| entry.updated.is_some());
            assert_eq!(dated, is_dated, "{most} bytes");
            let truncated = SecurityStoreWarning::Truncated {
                store: Some(ObjRef::new(4, 0)),
            };
            let told = (most < whole).then_some(truncated);
            assert_eq!(store.warnings, Vec::from_iter(told), "{most} bytes");
        }
    }

    /// Any number of signatures may state one gap and name one text. What each
    /// says counts for it, and one that says more than there is room for has
    /// nothing to verify (ruling 10).
    #[test]
    fn what_a_signature_says_past_the_bound_is_not_read() {
        let mut file = String::from(
            "%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R /AcroForm \
             << /Fields [10 0 R 11 0 R 12 0 R] /SigFlags 3 >> >>\nendobj\n\
             2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\n",
        );
        let mut gap = None;
        for (field, value) in (10..13).zip(20..) {
            file.push_str(&format!(
                "{field} 0 obj\n<< /FT /Sig /T (S{field}) /V {value} 0 R >>\nendobj\n\
                 {value} 0 obj\n<< /Type /Sig /Filter /Adobe.PPKLite \
                 /SubFilter /adbe.pkcs7.detached /ByteRange 30 0 R /Reason 31 0 R \
                 /Reference 32 0 R /Contents "
            ));
            let at = file.len();
            file.push_str("<0a0B>");
            gap.get_or_insert(at..file.len());
            file.push_str(" >>\nendobj\n");
        }
        let gap = gap.expect("three signatures");
        let range = "[0 0000000000 0000000000 0000000000]";
        let at = file.len() + "30 0 obj\n".len();
        file.push_str(&format!(
            "30 0 obj\n{range}\nendobj\n31 0 obj\n(Agreed)\nendobj\n\
             32 0 obj\n[<< /TransformMethod /DocMDP /TransformParams << /P 2 >> >> \
             << /TransformMethod /FieldMDP /TransformParams \
             << /Action /Include /Fields [(A) (B)] >> >>]\nendobj\n\
             trailer\n<< /Size 33 /Root 1 0 R >>\n%%EOF\n"
        ));
        let covered = format!(
            "[0 {:010} {:010} {:010}]",
            gap.start,
            gap.end,
            file.len() - gap.end
        );
        file.replace_range(at..at + range.len(), &covered);
        let document = Document::open(file.into_bytes()).expect("it opens");

        let locked = ["A", "B"].map(String::from);
        let one = "<0a0B>Adobe.PPKLiteadbe.pkcs7.detachedAgreedAB".len()
            + locked.len() * size_of::<String>();
        for (most, whole) in [
            (usize::MAX, 3),
            (3 * one, 3),
            (3 * one - 1, 2),
            (one, 1),
            (one - 1, 0),
        ] {
            let signatures = signatures_in(document.cos(), most);
            assert_eq!(signatures.len(), 3, "each is told of");
            for (at, signature) in signatures.iter().enumerate() {
                let certified = Certification::FormFillAndSigning;
                assert_eq!(signature.certification, Some(certified));
                assert_eq!(
                    signature.field_ref.map(|field| field.num),
                    Some(10 + at as u32)
                );
                if at < whole {
                    assert_eq!(signature.coverage, Coverage::WholeFile, "{most} bytes");
                    assert_eq!(signature.contents, [0x0a, 0x0b]);
                    assert_eq!(signature.reason.as_deref(), Some("Agreed"));
                    let lock = FieldLock::Include(locked.to_vec());
                    assert_eq!(signature.field_lock, Some(lock));
                    assert!(signature.warnings.is_empty());
                } else {
                    let unread = Coverage::Suspicious(CoverageDefect::Unread);
                    assert_eq!(signature.coverage, unread, "{most} bytes");
                    assert!(signature.contents.is_empty() && !signature.covers_whole_file());
                }
            }
        }
    }

    #[test]
    fn a_gap_that_is_not_a_hexadecimal_string_yields_no_contents() {
        let prose = b"AAAAnot hex!BBBB".to_vec();
        let mut warnings = Vec::new();
        let (contents, _, shape) = read_contents(&prose, &[0..4u64, 12..16u64], &mut warnings);
        assert!(contents.is_empty() && shape == Gap::Elsewhere);
        assert!(warnings.is_empty(), "a missing gap is not a lenient read");

        // The shape the corpus actually shows: brackets in the right places
        // and something that is not hexadecimal between them.
        let markup = b"AAAA<rdf:Desc>BBBB".to_vec();
        let mut warnings = Vec::new();
        let (contents, _, shape) = read_contents(&markup, &[0..4u64, 14..18u64], &mut warnings);
        assert!(contents.is_empty() && shape == Gap::Elsewhere);
        assert_eq!(warnings, vec![SignatureWarning::ContentsNotHexadecimal]);
    }

    #[test]
    fn an_odd_digit_count_is_padded_and_named() {
        let file = b"AAAA<0a0>BBBB".to_vec();
        let mut warnings = Vec::new();
        let (contents, _, _) = read_contents(&file, &[0..4u64, 9..13u64], &mut warnings);
        assert_eq!(contents, vec![0x0a, 0x00], "7.3.4.3 pads with zero");
        assert_eq!(warnings, vec![SignatureWarning::ContentsOddDigitCount]);
    }
}
