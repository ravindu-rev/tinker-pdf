//! Taking a signature out of its field again (12.7.4.5): what is asked of the signatures that
//! stand before it, and what is said of those made over it.
//!
//! A clear is an edit like any other, for an incremental save (7.5.6): the revision that was
//! signed keeps its bytes, and what was signed in it still verifies there. It is a change to a
//! document that signatures may have something to say about, so it is held to what
//! [`Signature::modifications`] would say of it afterwards ([`crate::mdp`]): a certification at
//! [`Certification::NoChanges`] permits none, one at the two other levels permits what is done
//! to a signature field, which the standard counts as one thing whether a signature is put into
//! it or taken out (12.8.2.3 Table 255, `Modify`), and a field that is locked (12.8.2.4) is not
//! to be changed at any level.
//!
//! What a signature says for itself ends with it: 12.8.2 has a change that is not permitted
//! *invalidate* the signature that does not permit it, which is no harm to one that is taken
//! away. Its own lock is therefore not asked. Its certification is another matter, since what a
//! document's permissions dictionary names is to be enforced and not only validated (12.8.4
//! Table 258): [`clear`] refuses it, and [`clear_certification`] is for whoever may take the
//! document's certification away.

use tinker_pdf_cos::sign::Certification;
use tinker_pdf_cos::{DocumentEditor, Field, FieldKind, ObjRef, Resolve};

use super::{signatures_in, standing, Candidate, Keys, Said, Signature, MOST_SAID};
use crate::mdp::{permits, Touched};

/// What became of a signature that was cleared ([`clear`], [`clear_certification`]).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ClearedSignature {
    /// The field it was in, which has none now.
    pub field: ObjRef,
    /// The fields whose signatures were made over it, by their names (12.7.3.2), in the order
    /// [`crate::Document::signatures`] has them: a counter-signature, or a document timestamp.
    ///
    /// Each still verifies over its own revision, in which the signature that is gone still is,
    /// and says that the field was changed after it ([`Signature::modifications`]).
    pub covered_by: Vec<String>,
}

/// Why a signature was not cleared. Nothing of the document is changed then.
///
/// `by` is the name of the field whose signature does not permit it, or `None` for a
/// signature that is in no field, which the catalog's `/Perms` alone names (12.8.4).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ClearSignatureError {
    /// The document has no field of this name.
    ///
    /// Remedy: name a field that `Document::signatures` lists.
    NoSuchField(String),
    /// The field of this name is no signature field.
    ///
    /// Remedy: name a field that `Document::signatures` lists.
    NotASignatureField(String),
    /// The signature field of this name has no signature.
    ///
    /// Remedy: none is needed: there is nothing to clear.
    NotSigned(String),
    /// The signature is the document's certification (12.8.2.2), at this level: [`clear`] does
    /// not take that away, and [`clear_certification`] does.
    ///
    /// Remedy: clear it with `signature::clear_certification`, where the
    /// certification is to go.
    IsCertification(Certification),
    /// The signature in the field of this name certifies nothing, so [`clear_certification`]
    /// leaves it to [`clear`].
    ///
    /// Remedy: clear it with `signature::clear`.
    IsNoCertification(String),
    /// Another signature certifies the document and permits no change (12.8.2.2).
    ///
    /// Remedy: clear the certification first with
    /// `signature::clear_certification`, or have whoever made it do so.
    Certified {
        /// The field it is in.
        by: Option<String>,
    },
    /// Another signature locks the field (12.8.2.4), or has a lock that is not read whole
    /// since the document's signatures say too much ([`super::CoverageDefect::Unread`]).
    ///
    /// Remedy: clear the signature that locks the field first.
    Locked {
        /// The field it is in.
        by: Option<String>,
    },
}

impl std::fmt::Display for ClearSignatureError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let of = |by: &Option<String>| match by {
            Some(field) => format!("the signature in {field:?}"),
            None => "a signature in the document's permissions".to_owned(),
        };
        match self {
            ClearSignatureError::NoSuchField(name) => write!(f, "no field named {name:?}"),
            ClearSignatureError::NotASignatureField(name) => {
                write!(f, "{name:?} is not a signature field")
            }
            ClearSignatureError::NotSigned(name) => write!(f, "{name:?} is not signed"),
            ClearSignatureError::IsCertification(level) => write!(
                f,
                "the signature certifies the document, at level {}",
                level.level()
            ),
            ClearSignatureError::IsNoCertification(name) => {
                write!(f, "the signature in {name:?} does not certify the document")
            }
            ClearSignatureError::Certified { by } => {
                write!(f, "{} permits no change to the document", of(by))
            }
            ClearSignatureError::Locked { by } => write!(f, "{} locks the field", of(by)),
        }
    }
}

impl std::error::Error for ClearSignatureError {}

/// Takes the signature out of the signature field called `field` (12.7.4.5), which is a place
/// to sign again.
///
/// Its value goes, with what shows it: a widget that is seen is drawn as an empty box again,
/// with the ground and the border that it states. What the revisions before have of it stays
/// in them, so save incrementally ([`tinker_pdf_cos::WriteMode::Incremental`]): the revision it
/// signed is kept to the byte, and verifies as it did.
///
/// A signature that was signed over, by a counter-signature or a document timestamp, is cleared
/// as any other is. Those keep what they prove, which is of their own revision, and
/// [`ClearedSignature::covered_by`] names them.
///
/// # Errors
/// [`ClearSignatureError`], with nothing changed: where the field is not there, is not one for a
/// signature or has none; where the signature certifies the document, which is for
/// [`clear_certification`] to take away; and where another signature that stands permits no
/// change of the field (12.8.2.2, 12.8.2.4).
pub fn clear(
    editor: &mut DocumentEditor,
    field: &str,
) -> Result<ClearedSignature, ClearSignatureError> {
    let _entry = editor.enter("signature::clear");
    take(editor, field, false)
}

/// [`clear`] for the signature that certifies the document (12.8.2.2), and its certification
/// with it: the catalog's `/Perms` no longer names one (12.8.4), and what it did not permit
/// may be done.
///
/// The one it is of is whoever certified the document. Everybody else is held to it, at every
/// level: taking it away is none of the changes it can permit. Nothing here can tell who asks,
/// so this is a call of its own.
///
/// # Errors
/// As [`clear`], and [`ClearSignatureError::IsNoCertification`] for a signature that certifies
/// nothing.
pub fn clear_certification(
    editor: &mut DocumentEditor,
    field: &str,
) -> Result<ClearedSignature, ClearSignatureError> {
    let _entry = editor.enter("signature::clear_certification");
    take(editor, field, true)
}

/// [`clear`], and [`clear_certification`] where it `certifies`.
fn take(
    editor: &mut DocumentEditor,
    name: &str,
    certifies: bool,
) -> Result<ClearedSignature, ClearSignatureError> {
    let named = || name.to_owned();
    let fields = editor.fields();
    let field = fields.iter().find(|field| field.name == name);
    let field = field.ok_or_else(|| ClearSignatureError::NoSuchField(named()))?;
    if field.kind != FieldKind::Signature {
        return Err(ClearSignatureError::NotASignatureField(named()));
    }
    let own = permitted(editor, &fields, field, certifies)?;
    let covered_by = made_over(editor, &fields, &own);
    let reference = field.reference;
    if !editor.unsign(reference) {
        return Err(ClearSignatureError::NotSigned(named()));
    }
    Ok(ClearedSignature {
        field: reference,
        covered_by,
    })
}

/// The signature of `field`, one of `fields`, where nothing that stands is against its going.
fn permitted(
    editor: &DocumentEditor,
    fields: &[Field],
    field: &Field,
    certifies: bool,
) -> Result<Candidate, ClearSignatureError> {
    let doc: &dyn Resolve = editor;
    let keys = Keys::new(doc);
    let name = field.name.as_str();
    let own = Candidate::of_field(doc, &keys, field);
    let own = own.ok_or_else(|| ClearSignatureError::NotSigned(name.to_owned()))?;
    let mut said = Said::new(MOST_SAID);
    let level = said.transforms(doc, &own.dict, &keys).certification;
    match level {
        Some(level) if !certifies => return Err(ClearSignatureError::IsCertification(level)),
        None if certifies => return Err(ClearSignatureError::IsNoCertification(name.to_owned())),
        _ => {}
    }
    let change = Touched::FormField {
        name: Some(name.to_owned()),
        kind: FieldKind::Signature,
    };
    for signature in standing(doc, &keys, fields) {
        if signature.is(&own) {
            continue;
        }
        let refused = said.copies.refused();
        let (level, lock) = said.claims(doc, &signature.dict, &keys);
        let by = signature.field;
        if said.copies.refused() > refused || !permits(None, lock.as_ref(), &change) {
            return Err(ClearSignatureError::Locked { by });
        }
        if !permits(level, None, &change) {
            return Err(ClearSignatureError::Certified { by });
        }
    }
    Ok(own)
}

/// The fields whose signatures cover the one that is `own`, of those that stand yet.
fn made_over(editor: &DocumentEditor, fields: &[Field], own: &Candidate) -> Vec<String> {
    let signatures = signatures_in(editor.document(), MOST_SAID);
    let is_own = |of: &&Signature| of.field_ref == own.field_ref || of.is_at(own.value_ref);
    let at = signatures.iter().find(is_own);
    let Some(at) = at.and_then(|own| own.contents_at.clone()) else {
        return Vec::new();
    };
    let doc: &dyn Resolve = editor;
    let keys = Keys::new(doc);
    let covers = |of: &&Signature| {
        let mut spans = of.spans.iter();
        spans.any(|span| span.start <= at.start && at.end <= span.end)
    };
    let stands = |of: &Signature| {
        let field = fields
            .iter()
            .find(|field| Some(field.reference) == of.field_ref)?;
        let now = Candidate::of_field(doc, &keys, field)?;
        (now.value_ref == of.value_ref).then(|| field.name.clone())
    };
    signatures
        .iter()
        .filter(covers)
        .filter_map(stands)
        .collect()
}
