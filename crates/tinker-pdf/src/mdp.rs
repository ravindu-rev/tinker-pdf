//! What changed after a signature, and whether it was allowed to (12.8.2).
//!
//! A signature over an earlier revision still proves what it proved. The
//! question this module answers is the next one: *given* that later revisions
//! exist, which objects did they touch, and does the signature's own
//! certification permit that?
//!
//! # Why cross-reference entries rather than objects
//!
//! The obvious method is to reparse the signed prefix as its own document and
//! compare object values, which means parsing every object of both documents
//! to answer a question about which bytes were written.
//!
//! Comparing **cross-reference entries** answers the real question directly.
//! 7.5.6 says an incremental update writes a new entry for exactly the objects
//! it changed, so an entry that differs between the prefix's table and the
//! whole file's table *is* an object a later revision wrote, and one parse of
//! each object that actually changed says what it is. Two things change with no
//! entry of their own to say so, and are looked for: an object in an object
//! stream that was itself written again (7.5.7), and the catalog, where the
//! trailer names another (7.5.5). And what a save adds to store objects and
//! their places in (7.5.7, 7.5.8) is no change of the document.
//!
//! # Why the signed revision is asked what an object is
//!
//! A later revision is not to be believed about what it changed. It can have
//! any object of the document be a field's look, or a page's list of
//! annotations, which an operation that is permitted rewrites, and then
//! rewrite it. So an object that was there when the signature was made is
//! classified by both, and where they do not have it be the same thing it is
//! [`Touched::Other`]. What was not there is what the whole file has it be,
//! and what a look is made of, its images and its fonts, is of the field or
//! the annotation whose look it is where a later revision added it beside it.
//!
//! What the signature permits is what it said when it was made, for the same
//! reason: its dictionary is one of the signed objects, and a later revision can
//! write that again, or what it names, to have it permit more. That is a change
//! no signature permits.
//!
//! What is added for signatures to be validated by, a document security store
//! or a document timestamp, is no change that a certification or a lock is asked
//! about (`mdp/evidence.rs`). A page made of a template that the signed revision
//! has is told by being drawn as that is, and by all the other pages being where
//! they were (`mdp/instances.rs`). An object that the signed revision names and did
//! not have is no part of any of these, whatever a later one has it be.
//!
//! The limit is a document made for this before it was signed, whose signed
//! revision has a page draw a field's look as well, or name an object that it
//! does not have. A later revision that writes that object is reported as a
//! change of the field, and not of the page.
//!
//! # What this is not
//!
//! It is not a verdict. `/DocMDP` is a claim the signer made about what
//! *should* be permitted; a reader learns from it what the signer intended,
//! not whether a change was legitimate. So the result is a list with each
//! entry classified and marked, and there is no boolean that discards the
//! list. Where the classification is uncertain the entry says
//! [`Touched::Other`] and is not permitted at any level, which errs toward
//! reporting a change rather than toward excusing one.
//!
//! # What was done to a signed form
//!
//! Its author lets others fill it in and nothing else:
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
//! use tinker_pdf::mdp::{Change, Modification, Modifications, Touched};
//! use tinker_pdf::{Document, WriteMode, WriteOptions};
//!
//! let document = filled("Mills");
//! let since: Modifications = document.signatures()[0].modifications(&document);
//! let is_the_field = |one: &&Modification| match &one.what {
//!     Touched::FormField { name, .. } => name.as_deref() == Some("Name"),
//!     _ => false,
//! };
//! let field = since.changes.iter().find(is_the_field).ok_or("it was filled in")?;
//! assert_eq!((field.change, field.permitted), (Change::Altered, true));
//! assert!(!since.is_unmodified() && since.disallowed().next().is_none());
//!
//! // A page that was turned is no form that was filled in.
//! let mut editor = document.editor();
//! editor.rotate_page(0, 90);
//! let update = WriteOptions { mode: WriteMode::Incremental, ..WriteOptions::default() };
//! let turned = Document::open(editor.save(&update))?;
//! let since = turned.signatures()[0].modifications(&turned);
//! let found: Vec<&Touched> = since.disallowed().map(|one| &one.what).collect();
//! assert_eq!(found, [&Touched::Page]);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use std::collections::{BTreeMap, BTreeSet};

use tinker_pdf_cos::limits;
use tinker_pdf_cos::resolve::Looked;
use tinker_pdf_cos::sign::{Certification, FieldLock};
use tinker_pdf_cos::xref::XrefEntry;
use tinker_pdf_cos::{CosDocument, Dict, DocumentEditor, FieldKind, Name, ObjRef, Object};

use crate::signature::{as_signed, Coverage, Signature, UsageRight, UsageRights};
use crate::Document;

mod evidence;
mod instances;

/// How an object differs between the signed bytes and the whole file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// The object did not exist when the signature was made.
    Added,
    /// It existed and a later revision wrote it again.
    Altered,
    /// It existed and a later revision freed it, or wrote null in its place.
    Removed,
}

/// What the changed object turned out to be.
///
/// Classified from the object as the *whole file* has it, because that is the
/// state a reader is being asked about, and one a later revision freed from the
/// signed revision, since the whole file no longer has one to look at. One that
/// is in both has to be the same thing in both, or it is [`Touched::Other`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Touched {
    /// A form field, named as 12.7.3.2 qualifies it. Filling one is what
    /// certification level 2 exists to permit.
    FormField {
        /// The fully qualified field name, when it could be resolved.
        name: Option<String>,
        /// What kind of control it is.
        kind: FieldKind,
    },
    /// A signature dictionary — the object a later signing operation adds.
    SignatureValue,
    /// An annotation (12.5) or what it is drawn as (12.5.5), which level 3
    /// permits and level 2 does not.
    Annotation,
    /// The interactive form dictionary, or a page's `/Annots` list: the
    /// objects a permitted fill or signing operation *necessarily* rewrites.
    /// Grouped together because they are permitted for the same reason and
    /// neither carries content of its own.
    FormPlumbing,
    /// A page dictionary or its content.
    Page,
    /// The document catalog.
    Catalog,
    /// Anything else, including an object this build could not classify.
    /// Not permitted at any level, deliberately: an unclassified change is a
    /// change, and treating it as harmless is the failure that matters.
    Other,
    /// The document security store (ISO 32000-2 12.8.4.3), or an object that it
    /// has, added or added to: what signatures are validated by later on. Every
    /// level permits it, and so does every lock.
    ValidationData,
    /// A page that was made of a template of the signed revision (12.7.6) and is
    /// drawn as that is, with what it draws and its copies of the template's
    /// annotations, or a part of the tree of the pages that only gained such
    /// pages. Certification levels 2 and 3 permit it.
    TemplateInstance,
}

/// One object a later revision touched.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Modification {
    /// Which object.
    pub object: ObjRef,
    /// How it differs.
    pub change: Change,
    /// What it is.
    pub what: Touched,
    /// Whether the signature's own `/DocMDP` and `/FieldMDP` permit it, and,
    /// for one that grants usage rights, whether a right it grants is to do it:
    /// a change that none is to ends them (12.8.2.3).
    ///
    /// `true` when the signature certifies nothing, because a signature that
    /// certifies nothing forbids nothing — it simply does not cover the
    /// change. [`Modifications::certification`] is what distinguishes the two.
    pub permitted: bool,
}

/// Everything later revisions did to a signed document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Modifications {
    /// The certification in force, when this signature certifies the document:
    /// the one it was made with, whatever a later revision has its dictionary say.
    pub certification: Option<Certification>,
    /// The fields this signature locks, when it locks any, by what it was made
    /// with too.
    pub field_lock: Option<FieldLock>,
    /// What this signature granted, when it is one that grants usage rights.
    pub usage_rights: Option<UsageRights>,
    /// Every object a revision after the signed bytes wrote, freed or added.
    pub changes: Vec<Modification>,
}

impl Modifications {
    /// What `signature` says of what may come after it, and nothing that did:
    /// nothing at all, for a dictionary that says it of a revision it was not in.
    fn by(signature: Option<&Signature>) -> Modifications {
        Modifications {
            certification: signature.and_then(|own| own.certification),
            field_lock: signature.and_then(|own| own.field_lock.clone()),
            usage_rights: signature.and_then(|own| own.usage_rights.clone()),
            changes: Vec::new(),
        }
    }

    /// Nothing came after the signature.
    #[must_use]
    pub fn is_unmodified(&self) -> bool {
        self.changes.is_empty()
    }

    /// The changes that what the signature says does not permit.
    pub fn disallowed(&self) -> impl Iterator<Item = &Modification> {
        self.changes.iter().filter(|change| !change.permitted)
    }
}

/// What later revisions changed, for one signature.
pub(crate) fn modifications(document: &Document, signature: &Signature) -> Modifications {
    let mut report = Modifications::by(Some(signature));

    // A signature over the whole file has nothing after it, and one whose
    // coverage did not hold up has no trustworthy prefix to compare against —
    // reporting "unmodified" for the latter would be the worst possible
    // reading, so it reports nothing and `coverage` is what says why.
    let Coverage::Revision { index } = signature.coverage else {
        return report;
    };

    // Texts that nobody has opened all read as empty, which would have one that a later
    // revision wrote be as it was. So they are compared as the file has them, which is
    // what an editor is shown.
    let stored = crate::glyph_match::locked(document.cos())
        .then(|| DocumentEditor::new(document.shared_cos()));
    let cos = stored
        .as_ref()
        .map_or(document.cos(), |editor| editor.document());
    // The prefix is a whole document in its own right — that is what an
    // incremental update means — so it opens the same way any file does, and
    // unlocked as far as this one is. Revisions are numbered from the oldest,
    // and `index` counts from the newest.
    let number = u32::try_from(index).unwrap_or(u32::MAX);
    let number = cos.revision_count().saturating_sub(number);
    let Ok(before) = cos.at_revision(number) else {
        return report;
    };

    report = Modifications::by(as_signed(&before, signature).as_ref());
    let own = signature.value_ref.or(signature.field_ref);
    let own = own.map(|own| ObjRef::new(own.num, 0));
    let own = own.filter(|own| !is_as_it_was(cos, &before, *own, signature.value_ref.is_none()));

    let (are, were) = (Kinds::of(cos), Kinds::of(&before));
    let catalog = another_catalog(cos, &before);
    let changed = changed(cos, &before, catalog);
    let parts = parts_of_looks(&are, &were, &changed);
    let is_judged = report.certification.is_some()
        || report.field_lock.is_some()
        || report.usage_rights.is_some();
    let stamps = match is_judged {
        true => evidence::timestamps(&are, &were),
        false => BTreeSet::new(),
    };
    let made = match is_judged {
        true => instances::instances(&are, &were),
        false => instances::Instances::default(),
    };
    let added = changed.iter().copied().filter(|num| {
        let of_it = [&stamps, &are.store, &made.own];
        let is_of_it = of_it.iter().any(|own| own.contains(num));
        is_judged && is_of_it && were.classify(ObjRef::new(*num, 0)).is_none()
    });
    let missed = evidence::missed(&before, &added.collect());
    for num in changed {
        let object = ObjRef::new(num, 0);
        // What was done to the field or the annotation that the object is of: a
        // look that is new is a change of one that was there.
        let of = parts.get(&num).or_else(|| are.of.get(&num));
        let of = of.or_else(|| were.of.get(&num)).map(|(of, _)| *of);
        let done = match of.map(|of| (were.of.contains_key(&of), are.of.contains_key(&of))) {
            Some((false, _)) => Change::Added,
            Some((_, false)) => Change::Removed,
            _ => Change::Altered,
        };
        let its = [Some(num), of].into_iter().flatten();
        let is_on_one = its.into_iter().any(|num| made.fields.contains(&num));
        let permits = |what: &Touched| {
            let rights = report.usage_rights.as_ref();
            let is_let = |rights| {
                lets(rights, done, what)
                    || is_on_one && lets(rights, done, &Touched::TemplateInstance)
            };
            own != Some(object)
                && rights.is_none_or(is_let)
                && (stamps.contains(&num)
                    || permits(report.certification, report.field_lock.as_ref(), what))
        };
        let one = |change, what: Touched| {
            let what = match what {
                Touched::Page | Touched::Annotation | Touched::Other if made.own.contains(&num) => {
                    Touched::TemplateInstance
                }
                what => what,
            };
            // A store that loses something is not one that is added to.
            let is_lost = change == Change::Removed && what == Touched::ValidationData;
            let permitted = permits(&what) && !is_lost;
            (change, what, permitted)
        };
        let (change, what, permitted) = match (were.classify(object), are.classify(object)) {
            (None, None) => continue,
            (None, Some(_)) if are.stores(object) => continue,
            (None, Some(_)) if missed.contains(&num) => (Change::Added, Touched::Other, false),
            (None, Some(is)) => {
                let of_a_look = parts.get(&num).map(|(_, what)| what.clone());
                one(Change::Added, of_a_look.unwrap_or(is))
            }
            (Some(was), None) => one(Change::Removed, was),
            // One that was written again as it was changes nothing.
            (Some(was), Some(is))
                if was == is && catalog != Some(object) && stays(cos, &before, object) =>
            {
                let what = confine(cos, &before, object, is);
                (Change::Altered, what, own != Some(object))
            }
            (Some(was), Some(is)) if was == is => match catalog == Some(object) {
                true => one(Change::Altered, is),
                false => one(Change::Altered, confine(cos, &before, object, is)),
            },
            // A field that is locked is, whichever of the two names it.
            (Some(was), Some(is)) => {
                let both = permits(&was) && permits(&is);
                let (change, what, permitted) = one(Change::Altered, Touched::Other);
                (change, what, permitted && both)
            }
        };
        report.changes.push(Modification {
            object,
            change,
            what,
            permitted,
        });
    }
    match stored {
        Some(_) => without_words(report, document.cos().at_revision(number).ok(), signature),
        None => report,
    }
}

/// `report`, which was made of the texts of a document as they are stored, for a reader of
/// it that nobody has given the key: what `before`, the signed revision, says of
/// `signature` to that one, and no name of a field.
fn without_words(
    report: Modifications,
    before: Option<CosDocument>,
    signature: &Signature,
) -> Modifications {
    let of = before.and_then(|before| as_signed(&before, signature));
    let mut changes = report.changes;
    for change in &mut changes {
        if let Touched::FormField { name, .. } = &mut change.what {
            *name = None;
        }
    }
    Modifications {
        changes,
        ..Modifications::by(of.as_ref())
    }
}

/// Whether a signature's dictionary, which `object` is or which is the value of
/// the field that it is, says what it said in `before`.
fn is_as_it_was(
    after: &CosDocument,
    before: &CosDocument,
    object: ObjRef,
    is_of_a_field: bool,
) -> bool {
    let dictionary = |document: &CosDocument| {
        let own = document.get(object).ok()?;
        match is_of_a_field {
            true => Some(document.resolve_key(own.as_dict()?, document.intern(b"V"))),
            false => Some(own),
        }
    };
    match (dictionary(after), dictionary(before)) {
        (Some(is), Some(was)) => same(after, before, &is, &was),
        _ => false,
    }
}

/// Whether `object` says in `after` what it said in `before`.
fn stays(after: &CosDocument, before: &CosDocument, object: ObjRef) -> bool {
    match (after.get(object), before.get(object)) {
        (Ok(new), Ok(old)) => same(after, before, &new, &old),
        _ => false,
    }
}

/// The catalog of `after`, where it is another object than the one `before` has.
///
/// The catalog is the object the trailer names (7.5.5), so a revision that
/// writes only a trailer can have another of the document's objects be it.
fn another_catalog(after: &CosDocument, before: &CosDocument) -> Option<ObjRef> {
    let is = after.trailer().get_ref(Name::ROOT)?;
    (before.trailer().get_ref(Name::ROOT) != Some(is)).then_some(ObjRef::new(is.num, 0))
}

/// The numbers of what is not as it was in `before`, ascending: what has
/// another entry, what lies in an object stream that has (7.5.7), and a
/// `catalog` that was none.
fn changed(after: &CosDocument, before: &CosDocument, catalog: Option<ObjRef>) -> Vec<u32> {
    let stands = |num: u32| after.xref().get(num) == before.xref().get(num);
    let entries = after.xref().iter().chain(before.xref().iter());
    let mut changed: Vec<u32> = entries
        .filter(|(num, entry)| match entry {
            XrefEntry::InStream { stream_num, .. } => !stands(*num) || !stands(*stream_num),
            _ => !stands(*num),
        })
        .map(|(num, _)| num)
        .chain(catalog.map(|catalog| catalog.num))
        .filter(|num| *num != 0)
        .collect();
    changed.sort_unstable();
    changed.dedup();
    changed
}

/// What later revisions added for the looks they wrote to be made of, and the
/// field or the annotation each is for.
///
/// A look is a form XObject (12.5.5) that draws with the fonts, the images and
/// the other forms its resources name (8.10.2), all of which a program that
/// fills or signs a field or adds a comment writes beside it. What was there
/// already is not taken for the look's: a page may draw with it too. Nothing
/// does with what was added, or it was written again itself.
fn parts_of_looks(are: &Kinds, were: &Kinds, changed: &[u32]) -> BTreeMap<u32, (u32, Touched)> {
    let mut parts = BTreeMap::new();
    let mut looks = Vec::new();
    for num in changed.iter().rev() {
        let object = ObjRef::new(*num, 0);
        if let Some(of) = are.of.get(num) {
            let value = are.document.get(object);
            if value.is_ok_and(|value| value.as_stream().is_some()) {
                looks.push((object, of.clone()));
            }
        }
    }
    while let Some((object, of)) = looks.pop() {
        let Ok(value) = are.document.get(object) else {
            continue;
        };
        let mut named = Vec::new();
        references(&value, &mut named);
        for object in named {
            let is_added = !parts.contains_key(&object.num)
                && were.classify(object).is_none()
                && are.classify(object) == Some(Touched::Other);
            if is_added {
                parts.insert(object.num, of.clone());
                looks.push((object, of.clone()));
            }
        }
    }
    parts
}

/// The objects `object` names, in place or in what it holds in place.
fn references(object: &Object, out: &mut Vec<ObjRef>) {
    let mut within = |dict: &Dict| dict.iter().for_each(|(_, value)| references(value, out));
    match object {
        Object::Dict(dict) => within(dict),
        Object::Stream(stream) => within(&stream.dict),
        Object::Array(items) => items.iter().for_each(|item| references(item, out)),
        Object::Ref(to) => out.push(ObjRef::new(to.num, 0)),
        _ => {}
    }
}

/// Narrows a container's classification when its change is confined to the
/// keys a permitted operation is *obliged* to touch.
///
/// # Why this is needed, and what it costs
///
/// An object is the finest grain a cross-reference table has, and two of the
/// containers a document must have are rewritten by operations 12.8.2.2
/// explicitly permits. Adding a signature appends its widget to a page's
/// `/Annots`, and if that array is written directly in the page dictionary —
/// which is the common shape — the *page object* changes. Filling a field
/// rewrites `/AcroForm`, and if that is direct in the catalog, the *catalog*
/// changes. Classifying those as `Page` and `Catalog` would make every
/// legitimate fill and every legitimate countersignature report itself as a
/// violation, which is a check nobody can use.
///
/// So for an altered container this compares the two dictionaries key by key
/// and asks whether *everything else* is unchanged. If it is, the change is
/// confined to the plumbing and is classified as such; if anything else moved,
/// the strict classification stands.
///
/// **What it costs is stated rather than hidden.** This cannot see inside the
/// allowed key: a `/Annots` array that lost an annotation and a `/Annots` array
/// that gained one look the same here, and a `/AcroForm` whose `/Fields` were
/// emptied reads as plumbing. Object granularity is what a cross-reference
/// table offers, and a finer analysis would have to diff the values.
///
/// Keys are compared by their **bytes**, because a [`Name`] is only meaningful
/// against the table that issued it and these are two documents.
///
/// The strings of an encrypted document that nobody has unlocked are compared as
/// they are stored, sealed anew by whoever wrote them again, so what was written
/// again compares unequal and the strict classification stands.
///
/// A catalog that gains a document security store, or more in the one it has, is
/// that change, where it is no other; and so is an object of the store that has
/// all it had.
fn confine(after: &CosDocument, before: &CosDocument, object: ObjRef, kind: Touched) -> Touched {
    let allowed: &[&[u8]] = match kind {
        Touched::Page => &[b"Annots"],
        Touched::Catalog => &[b"AcroForm", b"Perms"],
        Touched::ValidationData => &[],
        _ => return kind,
    };

    let (Ok(new), Ok(old)) = (after.get(object), before.get(object)) else {
        return kind;
    };
    if kind == Touched::ValidationData {
        return match evidence::extends(after, before, &new, &old, 0) {
            true => kind,
            false => Touched::Other,
        };
    }
    let (Some(new), Some(old)) = (new.as_dict(), old.as_dict()) else {
        return kind;
    };

    let mut moved = moved(after, before, new, old);
    let adds_a_store =
        kind == Touched::Catalog && evidence::adds_a_store((after, before), (new, old), &mut moved);
    if moved.iter().any(|key| !allowed.contains(&key.as_slice())) {
        return kind;
    }
    match adds_a_store && moved.is_empty() {
        true => Touched::ValidationData,
        false => Touched::FormPlumbing,
    }
}

/// The keys under which the two dictionaries, each of its own document, do not say
/// the same, ascending.
fn moved(after: &CosDocument, before: &CosDocument, new: &Dict, old: &Dict) -> Vec<Vec<u8>> {
    let new = entries(after, new);
    let old = entries(before, old);
    let mut keys: Vec<&Vec<u8>> = new.keys().chain(old.keys()).collect();
    crate::sort::ascending(&mut keys);
    keys.dedup();
    let stays = |key: &Vec<u8>| match (new.get(key), old.get(key)) {
        (Some(new), Some(old)) => same(after, before, new, old),
        _ => false,
    };
    keys.into_iter()
        .filter(|key| !stays(key))
        .cloned()
        .collect()
}

fn entries(document: &CosDocument, dict: &Dict) -> BTreeMap<Vec<u8>, Object> {
    let mut map = BTreeMap::new();
    for (key, value) in dict.iter() {
        if let Some(bytes) = document.name_bytes(*key) {
            map.insert(bytes.to_vec(), value.clone());
        }
    }
    map
}

/// Whether two objects from **two different documents** mean the same thing.
///
/// `Object::Name` holds an interned symbol that is only meaningful against the
/// table that issued it, so `/Type /Page` in one document and `/Type /Page` in
/// another are unequal by `PartialEq` whenever the two tables happened to
/// intern in different orders. That is a trap rather than a bug in `PartialEq`
/// — the ids genuinely are not comparable — and it is why this exists.
///
/// A stream is answered `false` without looking: comparing one means comparing
/// its bytes, and a container holds none in place.
fn same(after: &CosDocument, before: &CosDocument, new: &Object, old: &Object) -> bool {
    match (new, old) {
        (Object::Name(new), Object::Name(old)) => {
            match (after.name_bytes(*new), before.name_bytes(*old)) {
                (Some(new), Some(old)) => new == old,
                _ => false,
            }
        }
        (Object::Array(new), Object::Array(old)) => {
            new.len() == old.len()
                && new
                    .iter()
                    .zip(old)
                    .all(|(new, old)| same(after, before, new, old))
        }
        (Object::Dict(new), Object::Dict(old)) => {
            let new = entries(after, new);
            let old = entries(before, old);
            new.len() == old.len()
                && new.iter().all(|(key, value)| {
                    old.get(key)
                        .is_some_and(|old| same(after, before, value, old))
                })
        }
        // One said as `(...)` and as `<...>` is one string.
        (Object::String(new), Object::String(old)) => new.bytes == old.bytes,
        (Object::Stream(_), _) | (_, Object::Stream(_)) => false,
        (new, old) => new == old,
    }
}

/// Whether a signature that certifies at the level `certification`, if it does,
/// and locks the fields `lock` says, permits a change of this kind.
///
/// 12.8.2.2's three levels, plus 12.8.2.4's field lock, which overrides them:
/// a locked field's value may not change however permissive `/P` is.
pub(crate) fn permits(
    certification: Option<Certification>,
    lock: Option<&FieldLock>,
    what: &Touched,
) -> bool {
    // Table 236 as the approved erratum 131 has it: no change of the document.
    if *what == Touched::ValidationData {
        return true;
    }
    if let (Some(lock), Touched::FormField { name, .. }) = (lock, what) {
        // A field with no resolvable name is treated as locked when anything
        // is locked, because the alternative is excusing a change to a field
        // that could not be identified.
        let locked = name.as_deref().is_none_or(|name| lock.locks(name));
        if locked {
            return false;
        }
    }

    let Some(certification) = certification else {
        // Not a certifying signature: it restricts nothing, so nothing it
        // failed to restrict is a violation of it.
        return true;
    };
    match certification {
        Certification::NoChanges => false,
        Certification::FormFillAndSigning => matches!(
            what,
            Touched::FormField { .. }
                | Touched::SignatureValue
                | Touched::FormPlumbing
                | Touched::TemplateInstance
        ),
        Certification::FormFillSigningAndAnnotations => matches!(
            what,
            Touched::FormField { .. }
                | Touched::SignatureValue
                | Touched::FormPlumbing
                | Touched::TemplateInstance
                | Touched::Annotation
        ),
    }
}

/// Whether one of `rights` lets what was `done` to a field or an annotation be
/// done, or what holds them be changed for it (12.8.2.3).
///
/// A right is one to what Table 255 has it called: a field that was there is
/// filled in, one that was not is added, and signing one is neither. A page made of
/// a template is what `/SpawnTemplate` is for, with the fields on it. A named
/// embedded file changes the tree of the names, and what that holds besides cannot
/// be told from it, so what `/EF` lets be done is reported as not permitted. No
/// right is one to add a security store.
fn lets(rights: &UsageRights, done: Change, what: &Touched) -> bool {
    let signs = |right: &UsageRight| *right == UsageRight::SignatureModify;
    let of_it = |right: &UsageRight| match (what, done) {
        (Touched::SignatureValue, _) => signs(right),
        (Touched::FormField { kind, .. }, Change::Altered) => match kind {
            FieldKind::Signature => signs(right),
            _ => matches!(right, UsageRight::FormFillIn | UsageRight::FormImport),
        },
        (Touched::FormField { .. }, Change::Added) => *right == UsageRight::FormAdd,
        (Touched::FormField { .. }, Change::Removed) => *right == UsageRight::FormDelete,
        (Touched::Annotation, Change::Altered) => {
            matches!(right, UsageRight::AnnotsModify | UsageRight::AnnotsImport)
        }
        (Touched::Annotation, Change::Added) => {
            matches!(right, UsageRight::AnnotsCreate | UsageRight::AnnotsImport)
        }
        (Touched::Annotation, Change::Removed) => *right == UsageRight::AnnotsDelete,
        (Touched::FormPlumbing, _) => signs(right) || right.modifies() && right.entry() != "EF",
        (Touched::TemplateInstance, _) => *right == UsageRight::FormSpawnTemplate,
        (Touched::Page | Touched::Catalog | Touched::Other | Touched::ValidationData, _) => false,
    };
    rights.granted.iter().any(of_it)
}

/// The numbers of the objects that `value` leads over, the last of them of what
/// it leads to: an object that is a reference leads to the next (7.3.10). None
/// for a value that is no reference.
fn led_over(document: &CosDocument, value: &Object) -> Vec<u32> {
    let mut over = Vec::new();
    let mut next = value.as_objref();
    while let Some(object) = next.filter(|_| over.len() < limits::MAX_RESOLVE_DEPTH as usize) {
        over.push(object.num);
        let value = document.get(object).ok();
        next = value.and_then(|value| value.as_objref());
    }
    over
}

/// The numbers of the objects that the annotation `dict` is drawn as (12.5.5):
/// its streams, what leads to them, and what their dictionaries name.
///
/// `/AP` holds `/N`, `/R` and `/D`, each of which is either the stream itself
/// or — for a widget with states, which is how a checkbox is drawn — a
/// dictionary of them. One level of nesting is all 12.5.5 defines, so one
/// level is all this walks.
fn appearances(document: &CosDocument, dict: &Dict) -> Vec<u32> {
    let key = document.intern(b"AP");
    let mut found = dict
        .get(key)
        .map_or(Vec::new(), |own| led_over(document, own));
    let streams = document.resolve_key(dict, key);
    let Some(streams) = streams.as_dict() else {
        return found;
    };
    for key in [b"N".as_slice(), b"R".as_slice(), b"D".as_slice()] {
        let Some(own) = streams.get(document.intern(key)) else {
            continue;
        };
        found.extend(led_over(document, own));
        // A state dictionary, whose values are the per-state streams; or a
        // stream's own, whose values are what it is drawn with.
        let resolved = document.resolve(own);
        if let Some(states) = resolved.as_dict() {
            for (_, state) in states.iter() {
                found.extend(led_over(document, state));
            }
        }
    }
    found
}

/// What the objects of one document are.
///
/// The field map is built once from the document's own field walk rather than
/// guessed at from `/FT`, because a field's kind can be inherited from a
/// parent and its name is assembled from the whole chain — neither is visible
/// in the object alone.
struct Kinds<'d> {
    document: &'d CosDocument,
    /// What is of a field or of an annotation, and what each of those is drawn
    /// as: which it is of, by its number, and what that makes it.
    of: BTreeMap<u32, (u32, Touched)>,
    plumbing: BTreeSet<u32>,
    /// What the document security store is made of.
    store: BTreeSet<u32>,
}

impl<'d> Kinds<'d> {
    fn of(document: &'d CosDocument) -> Kinds<'d> {
        let mut of = BTreeMap::new();
        let mut plumbing = BTreeSet::new();
        for field in tinker_pdf_cos::fields(document) {
            let what = Touched::FormField {
                name: Some(field.name),
                kind: field.kind,
            };
            let entry = (field.reference.num, what);
            of.insert(field.reference.num, entry.clone());
            for widget in &field.widgets {
                of.entry(widget.num).or_insert_with(|| entry.clone());
                // A widget's appearance streams belong to the field, and
                // filling a field rewrites them (12.7.4.3). Left
                // unclassified they would be `Other`, and an ordinary
                // level-2 form fill would report itself as a violation.
                let widget = document.get(*widget).ok();
                let widget = widget.as_deref().and_then(Object::as_dict);
                for look in widget.map_or(Vec::new(), |own| appearances(document, own)) {
                    of.entry(look).or_insert_with(|| entry.clone());
                }
            }
        }
        // The interactive form dictionary and every page's `/Annots` are
        // rewritten by any operation that adds a field or an annotation,
        // so they are named here rather than falling to `Other` and making
        // every legitimate fill look like a violation.
        let form = document.intern(b"AcroForm");
        if let Some(form) = document.catalog().and_then(|own| own.get(form).cloned()) {
            plumbing.extend(led_over(document, &form));
            let form = document.resolve(&form);
            let list = document.intern(b"Fields");
            if let Some(list) = form.as_dict().and_then(|form| form.get(list)) {
                plumbing.extend(led_over(document, list));
            }
        }
        let annots = document.intern(b"Annots");
        let mut lists = BTreeSet::new();
        for page in tinker_pdf_cos::pages::collect(document) {
            let Ok(page) = document.get(page.reference) else {
                continue;
            };
            let Some(page) = page.as_dict() else {
                continue;
            };
            let over = page.get(annots).map(|list| led_over(document, list));
            let over = over.unwrap_or_default();
            plumbing.extend(over.iter().copied());
            // One that several pages have is gone through once.
            if over.last().is_some_and(|list| !lists.insert(*list)) {
                continue;
            }
            let list = Looked::key(document, page, annots);
            // Whatever stands there is an annotation, and need not say so: `/Type`
            // is optional (Table 164).
            for annotation in list.as_array().unwrap_or_default() {
                let mut its = led_over(document, annotation);
                let own = its.last().copied();
                // One that is a field's is that.
                let field = own.and_then(|own| of.get(&own).cloned());
                if field.is_none() {
                    let value = document.resolve(annotation);
                    let looks = value.as_dict().map(|own| appearances(document, own));
                    its.extend(looks.unwrap_or_default());
                }
                for num in its {
                    let what = || (own.unwrap_or(num), Touched::Annotation);
                    let entry = || field.clone().unwrap_or_else(what);
                    of.entry(num).or_insert_with(entry);
                }
            }
        }
        Kinds {
            document,
            of,
            plumbing,
            store: evidence::store(document),
        }
    }

    /// What `object` is, or `None` where the document has nothing there: no
    /// object, or null in its place (7.3.10).
    fn classify(&self, object: ObjRef) -> Option<Touched> {
        self.document.xref().get(object.num)?;
        let value = self.document.get(object);
        if value
            .as_ref()
            .is_ok_and(|value| matches!(value.as_ref(), Object::Null))
        {
            return None;
        }
        if let Some((_, what)) = self.of.get(&object.num) {
            return Some(what.clone());
        }
        if self.plumbing.contains(&object.num) {
            return Some(Touched::FormPlumbing);
        }
        if self.store.contains(&object.num) {
            return Some(Touched::ValidationData);
        }
        let Some(dict) = value.as_ref().ok().and_then(|value| value.as_dict()) else {
            return Some(Touched::Other);
        };
        // A signature dictionary is recognised by what it carries rather than
        // by `/Type`, which producers omit: `/ByteRange` says what it is.
        if dict.get(self.document.intern(b"ByteRange")).is_some() {
            return Some(Touched::SignatureValue);
        }
        Some(match self.kind_of(dict).as_deref() {
            Some(b"Annot") => Touched::Annotation,
            Some(b"Page") => Touched::Page,
            Some(b"Catalog") => Touched::Catalog,
            Some(b"Sig") => Touched::SignatureValue,
            _ => Touched::Other,
        })
    }

    /// Whether `object` is a stream that a save stored other objects in, or
    /// their places (7.5.7, 7.5.8).
    fn stores(&self, object: ObjRef) -> bool {
        self.document.get(object).is_ok_and(|value| {
            let kind = value.as_stream().and_then(|own| self.kind_of(&own.dict));
            matches!(kind.as_deref(), Some(b"ObjStm" | b"XRef"))
        })
    }

    /// What `dict` states as its `/Type`.
    fn kind_of(&self, dict: &Dict) -> Option<std::sync::Arc<[u8]>> {
        let kind = self.document.resolve_key(dict, Name::TYPE).as_name()?;
        self.document.name_bytes(kind)
    }
}

/// Convenience for a document with one certifying signature: the strictest
/// certification any of its signatures declares.
///
/// 12.8.2.2 allows only one certifying signature and requires it to be the
/// first, but nothing in a file enforces that, so this reports the strictest
/// rather than the first — a document claiming two certifications is claiming
/// both, and the stricter is the one a reader must not ignore.
#[must_use]
pub(crate) fn strictest(document: &Document) -> Option<Certification> {
    document
        .signatures()
        .iter()
        .filter_map(|signature| signature.certification)
        .min_by_key(|certification| certification.level())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_level_one_certification_permits_nothing() {
        for what in [
            Touched::FormField {
                name: Some("A".into()),
                kind: FieldKind::Text,
            },
            Touched::SignatureValue,
            Touched::Annotation,
            Touched::FormPlumbing,
            Touched::Page,
            Touched::Catalog,
            Touched::Other,
            Touched::TemplateInstance,
        ] {
            assert!(
                !permits(Some(Certification::NoChanges), None, &what),
                "{what:?}"
            );
        }
    }

    #[test]
    fn level_two_permits_filling_and_signing_and_nothing_else() {
        let permits = |what: &Touched| permits(Some(Certification::FormFillAndSigning), None, what);
        assert!(permits(&Touched::SignatureValue));
        assert!(permits(&Touched::FormPlumbing));
        assert!(permits(&Touched::FormField {
            name: Some("A".into()),
            kind: FieldKind::Text
        }));
        assert!(permits(&Touched::TemplateInstance));
        assert!(!permits(&Touched::Annotation));
        assert!(!permits(&Touched::Page));
        assert!(!permits(&Touched::Other));
    }

    #[test]
    fn level_three_adds_annotations_and_still_refuses_a_page_edit() {
        let level = Certification::FormFillSigningAndAnnotations;
        let permits = |what: &Touched| permits(Some(level), None, what);
        assert!(permits(&Touched::Annotation));
        assert!(!permits(&Touched::Page));
    }

    #[test]
    fn an_uncertified_signature_forbids_nothing() {
        let permits = |what: &Touched| permits(None, None, what);
        assert!(permits(&Touched::Page));
        assert!(permits(&Touched::Other));
    }

    /// 12.8.2.4 overrides 12.8.2.2: a locked field may not change however
    /// permissive the certification is, and an unnamed field counts as locked.
    #[test]
    fn a_field_lock_overrides_the_certification_level() {
        let level = Certification::FormFillSigningAndAnnotations;
        let lock = FieldLock::Include(vec!["Locked".into()]);
        let permits = |what: &Touched| permits(Some(level), Some(&lock), what);
        assert!(!permits(&Touched::FormField {
            name: Some("Locked".into()),
            kind: FieldKind::Text
        }));
        assert!(permits(&Touched::FormField {
            name: Some("Open".into()),
            kind: FieldKind::Text
        }));
        assert!(
            !permits(&Touched::FormField {
                name: None,
                kind: FieldKind::Text
            }),
            "a field that could not be named is not excused"
        );
    }

    #[test]
    fn a_lock_on_an_uncertified_signature_still_locks() {
        let permits = |what: &Touched| permits(None, Some(&FieldLock::All), what);
        assert!(!permits(&Touched::FormField {
            name: Some("Anything".into()),
            kind: FieldKind::Text
        }));
        assert!(permits(&Touched::Page), "and locks only the fields");
    }
}
