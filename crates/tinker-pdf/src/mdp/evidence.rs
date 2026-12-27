//! What later revisions add for signatures to be validated by: the document security store
//! (ISO 32000-2 12.8.4.3) and document timestamps (12.8.5).
//!
//! Changes "which include only the data necessary to add" them "shall not be considered as
//! changes to the document" (Table 236 as the approved erratum 131 has it, `pdf-issues` at
//! `d9b2519`), and are ignored where a certification or a lock is judged by (its note on
//! 12.8.5.3). So neither forbids them, at any level.
//!
//! What more than adds them is not taken for that: a store that loses something, a form or a
//! page that gains another field beside, a timestamp whose widget draws or does something, and an
//! object that the signed revision names and did not have, which is a part of what names it.

use std::collections::BTreeSet;
use std::sync::Arc;

use tinker_pdf_cos::{CosDocument, Dict, FieldKind, Name, ObjRef, Object, Rect, Resolve};

use super::{entries, moved, references, same, Kinds};

/// The lists of a security store (Table 261) and of what it has for one signature (Table 262).
const LISTS: [&[u8]; 6] = [b"Certs", b"CRLs", b"OCSPs", b"Cert", b"CRL", b"OCSP"];

/// How many dictionaries of a store are in one another: itself, those of its signatures, and one
/// of those.
const DEPTH: u32 = 3;

/// What `value` leads to, the object of each reference on the way counted among `met`. Nothing
/// where one of them was gone through before.
fn behind(document: &CosDocument, met: &mut BTreeSet<u32>, value: &Object) -> Option<Arc<Object>> {
    let mut at = value.as_objref();
    let mut object = Arc::new(match at {
        Some(_) => Object::Null,
        None => value.clone(),
    });
    while let Some(r) = at {
        if !met.insert(r.num) {
            return None;
        }
        object = document.get(r).ok()?;
        at = object.as_objref();
    }
    Some(object)
}

/// The objects that the security store of `document` is made of, by their numbers.
pub(super) fn store(document: &CosDocument) -> BTreeSet<u32> {
    let mut own = BTreeSet::new();
    let key = |key: &[u8]| document.intern(key);
    let catalog = document.catalog();
    let store = catalog.and_then(|catalog| catalog.get(key(b"DSS")).cloned());
    let mut open: Vec<(Arc<Object>, bool)> = Vec::new();
    open.extend(store.and_then(|store| Some((behind(document, &mut own, &store)?, true))));
    while let Some((object, is_the_store)) = open.pop() {
        let Some(dict) = object.as_dict() else {
            continue;
        };
        for (entry, value) in dict.iter() {
            let Some(value) = behind(document, &mut own, value) else {
                continue;
            };
            if is_the_store && *entry == key(b"VRI") {
                let signatures = value.as_dict().into_iter().flat_map(Dict::iter);
                for (_, signature) in signatures {
                    open.extend(behind(document, &mut own, signature).map(|own| (own, false)));
                }
            } else if LISTS.iter().any(|list| *entry == key(list)) {
                for item in value.as_array().unwrap_or_default() {
                    behind(document, &mut own, item);
                }
            }
        }
    }
    own
}

/// Whether `new`, of a security store, has all that `old` has: one that is added to loses
/// nothing. When it was gathered is said anew each time.
pub(super) fn extends(
    after: &CosDocument,
    before: &CosDocument,
    new: &Object,
    old: &Object,
    depth: u32,
) -> bool {
    let (new, old) = (after.resolve(new), before.resolve(old));
    match (&*new, &*old) {
        (Object::Array(new), Object::Array(old)) => {
            let new: BTreeSet<ObjRef> = new.iter().filter_map(Object::as_objref).collect();
            let has = |item: &Object| item.as_objref().is_some_and(|item| new.contains(&item));
            old.iter().all(has)
        }
        (Object::Dict(new), Object::Dict(old)) if depth < DEPTH => {
            let new = entries(after, new);
            let old = entries(before, old).into_iter();
            let mut old = old.filter(|(key, _)| !matches!(key.as_slice(), b"TU" | b"TS"));
            old.all(|(key, old)| {
                let new = new.get(&key);
                new.is_some_and(|new| {
                    same(after, before, new, &old) || extends(after, before, new, &old, depth + 1)
                })
            })
        }
        (new, old) => same(after, before, new, old),
    }
}

/// Whether the catalog `new` is `old` with a security store, or with more in the one it has, as
/// far as the entries `moved` go, by which the two differ; those that are for the store are taken
/// out of them.
pub(super) fn adds_a_store(
    (after, before): (&CosDocument, &CosDocument),
    (new, old): (&Dict, &Dict),
    moved: &mut Vec<Vec<u8>>,
) -> bool {
    if !moved.iter().any(|key| key == b"DSS") {
        return false;
    }
    let Some(now) = new.get(after.intern(b"DSS")) else {
        return false;
    };
    let was = old.get(before.intern(b"DSS"));
    if was.is_some_and(|was| !extends(after, before, now, was, 0)) {
        return false;
    }
    let is_declared = declares_it((after, before), (new, old));
    moved.retain(|key| match key.as_slice() {
        b"DSS" => false,
        b"Extensions" => !is_declared,
        _ => true,
    });
    true
}

/// Whether the developer extensions of the two catalogs (7.12) differ by `/ESIC`'s alone, by
/// which a document of a version before 2.0 says that it has such a store.
fn declares_it((after, before): (&CosDocument, &CosDocument), (new, old): (&Dict, &Dict)) -> bool {
    let others = |document: &CosDocument, catalog: &Dict| {
        let all = document.resolve_key(catalog, document.intern(b"Extensions"));
        let all = all.as_dict().map(|all| entries(document, all));
        let mut all = all.unwrap_or_default();
        all.remove(b"ESIC".as_slice());
        all
    };
    let (new, old) = (others(after, new), others(before, old));
    new.len() == old.len()
        && new.iter().all(|(key, new)| {
            let old = old.get(key);
            old.is_some_and(|old| same(after, before, new, old))
        })
}

/// What later revisions wrote to add document timestamps and nothing else, by its numbers: the
/// field of each with its value, and what has those fields, where they are all that it gained.
pub(super) fn timestamps(are: &Kinds<'_>, were: &Kinds<'_>) -> BTreeSet<u32> {
    let (after, before) = (are.document, were.document);
    let is_new = |object: &ObjRef| were.classify(*object).is_none();
    let mut stamps = BTreeSet::new();
    for field in tinker_pdf_cos::fields(after) {
        if field.kind != FieldKind::Signature {
            continue;
        }
        let Some(value) = stamp_of(after, field.reference) else {
            continue;
        };
        let mut parts = field.widgets;
        parts.push(field.reference);
        if parts
            .iter()
            .all(|part| is_new(part) && is_idle(after, *part))
            && is_new(&value)
        {
            stamps.extend(parts.iter().map(|part| part.num).chain([value.num]));
        }
    }
    let (Some(new), Some(old)) = (after.catalog(), before.catalog()) else {
        return BTreeSet::new();
    };
    if stamps.is_empty() {
        return stamps;
    }

    let both = (after, before);
    let form = |document: &CosDocument, catalog: &Dict| {
        let form = catalog.get(document.intern(b"AcroForm"));
        form.cloned().unwrap_or(Object::Null)
    };
    let mut holders = BTreeSet::new();
    let forms = (form(after, &new), form(before, &old));
    let is_of_the_form = form_gains(both, (&forms.0, &forms.1), &stamps, &mut holders);
    for page in tinker_pdf_cos::pages::collect(after) {
        let page = page.reference;
        let of = |document: &CosDocument| document.get(page).ok()?.as_dict().cloned();
        let (Some(is), Some(was)) = (of(after), of(before)) else {
            continue;
        };
        let lists = (
            is.get(after.intern(b"Annots")).cloned(),
            was.get(before.intern(b"Annots")).cloned(),
        );
        let mut met = BTreeSet::from([page.num]);
        let lists = (lists.0.as_ref(), lists.1.as_ref());
        let is_all = moved(after, before, &is, &was)
            .iter()
            .all(|key| key == b"Annots");
        if is_all && list_gains(both, lists, &stamps, &mut met) {
            holders.extend(met);
        }
    }
    let mut left = moved(after, before, &new, &old);
    adds_a_store(both, (&new, &old), &mut left);
    left.retain(|key| !(is_of_the_form && key == b"AcroForm"));
    let root = after.trailer().get_ref(Name::ROOT);
    holders.extend(root.filter(|_| left.is_empty()).map(|root| root.num));
    stamps.extend(holders);
    stamps
}

/// The value of `field`, where that is a document timestamp (ISO 32000-2, Table 255).
fn stamp_of(document: &CosDocument, field: ObjRef) -> Option<ObjRef> {
    let field = document.get(field).ok()?;
    let value = field.as_dict()?.get(document.intern(b"V"))?;
    let value = document.object_named(value)?;
    let dict = document.get(value).ok()?;
    let kind = document
        .resolve_key(dict.as_dict()?, Name::TYPE)
        .as_name()?;
    let kind = document.name_bytes(kind)?;
    (*kind == *b"DocTimeStamp").then_some(value)
}

/// Whether the field or the widget `part` neither shows anything (12.5.3 Table 165) nor has
/// anything done (12.6.3).
fn is_idle(document: &CosDocument, part: ObjRef) -> bool {
    let Ok(part) = document.get(part) else {
        return false;
    };
    let Some(part) = part.as_dict() else {
        return false;
    };
    let value = |key: &[u8]| document.resolve_key(part, document.intern(key));
    let place = Rect::read(document, part, document.intern(b"Rect"));
    let has_area = place.is_some_and(|place| place.width() > 0.0 && place.height() > 0.0);
    let is_hidden = value(b"F").as_int().is_some_and(|flags| flags & 2 != 0);
    value(b"A").is_null() && value(b"AA").is_null() && (!has_area || is_hidden)
}

/// Which of `added`, which the signed revision had not, it names all the same: a reference to
/// nothing is null there (7.3.10), and what gives it a value changes what has it.
///
/// All the objects of that revision are gone through for them, so this is asked of those alone
/// that are permitted for what the later revision has them be.
pub(super) fn missed(before: &CosDocument, added: &BTreeSet<u32>) -> BTreeSet<u32> {
    let mut missed = BTreeSet::new();
    if added.is_empty() {
        return missed;
    }
    let mut look = |object: &Object| {
        let mut named = Vec::new();
        references(object, &mut named);
        let named = named.into_iter().map(|named| named.num);
        missed.extend(named.filter(|named| added.contains(named)));
    };
    look(&Object::Dict(before.trailer().clone()));
    for (num, _) in before.xref().iter() {
        if let Ok(object) = before.get(ObjRef::new(num, 0)) {
            look(&object);
        }
    }
    missed
}

/// Whether the interactive form `new` is `old` with fields of `stamps` and nothing else, and the
/// flags that a form with a signature has (12.7.2 Table 219). The objects that it is made of are
/// added to `met` then.
fn form_gains(
    (after, before): (&CosDocument, &CosDocument),
    (new, old): (&Object, &Object),
    stamps: &BTreeSet<u32>,
    met: &mut BTreeSet<u32>,
) -> bool {
    let mut on_the_way = BTreeSet::new();
    let new = behind(after, &mut on_the_way, new);
    let old = before.resolve(old);
    let empty = Dict::new();
    let Some(new) = new.as_deref().and_then(Object::as_dict) else {
        return false;
    };
    let old = old.as_dict().unwrap_or(&empty);
    let flags = |document: &CosDocument, form: &Dict| {
        let flags = document.resolve_key(form, document.intern(b"SigFlags"));
        flags.as_int().unwrap_or(0) & !3
    };
    let gains = moved(after, before, new, old)
        .iter()
        .all(|key| match key.as_slice() {
            b"SigFlags" => flags(after, new) == flags(before, old),
            b"Fields" => {
                let lists = (
                    new.get(after.intern(b"Fields")),
                    old.get(before.intern(b"Fields")),
                );
                list_gains((after, before), lists, stamps, &mut on_the_way)
            }
            _ => false,
        });
    if gains {
        met.append(&mut on_the_way);
    }
    gains
}

/// Whether the list `new` is `old` with some of `stamps` in it and nothing else. The object that
/// it is is added to `met`.
fn list_gains(
    (after, before): (&CosDocument, &CosDocument),
    (new, old): (Option<&Object>, Option<&Object>),
    stamps: &BTreeSet<u32>,
    met: &mut BTreeSet<u32>,
) -> bool {
    let new = new.map(|new| behind(after, met, new));
    let old = old.map(|old| before.resolve(old));
    let new = match &new {
        Some(None) => return false,
        Some(Some(new)) => new.as_array().unwrap_or_default(),
        None => &[],
    };
    let old = old.as_ref().and_then(|old| old.as_array());
    let old = old.unwrap_or_default();
    let is_stamp = |item: &&Object| {
        let item = item.as_objref();
        item.is_some_and(|item| stamps.contains(&item.num))
    };
    let kept: Vec<&Object> = new.iter().filter(|item| !is_stamp(item)).collect();
    let mut pairs = kept.iter().zip(old);
    kept.len() == old.len() && pairs.all(|(new, old)| same(after, before, new, old))
}
