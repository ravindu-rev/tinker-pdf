//! Whether a saved document has kept a page that was taken out of it.
//!
//! `DocumentEditor::delete_page` and `DocumentEditor::keep_pages` take pages
//! out of a document, and a save of it leads to none of them: whatever is
//! reached from the trailer a rewrite that collects what is not needed keeps,
//! and any reader can follow. Every test that takes a page out holds what it
//! saved to that by [`none_is_left`]; one in the facade's tests takes this
//! module by `#[path]`.

#![allow(dead_code)]

use std::collections::BTreeSet;

use tinker_pdf_cos::{pages, CosDocument, ObjRef, Object};

/// Every reference in `value`.
fn references(value: &Object, found: &mut Vec<ObjRef>) {
    match value {
        Object::Ref(at) => found.push(*at),
        Object::Array(items) => items.iter().for_each(|item| references(item, found)),
        Object::Dict(dict) => dict.iter().for_each(|(_, item)| references(item, found)),
        Object::Stream(stream) => {
            let entries = stream.dict.iter();
            entries.for_each(|(_, item)| references(item, found));
        }
        _ => {}
    }
}

/// The numbers of the objects that the trailer of `doc` leads to, through
/// every object on the way.
pub fn reached(doc: &CosDocument) -> BTreeSet<u32> {
    let mut waiting = Vec::new();
    references(&Object::Dict(doc.trailer().clone()), &mut waiting);
    let mut met = BTreeSet::new();
    while let Some(at) = waiting.pop() {
        if met.insert(at.num) {
            let object = doc.get(at).expect("it reads");
            references(&object, &mut waiting);
        }
    }
    met
}

/// Whether the object `number` of `doc` is a page object.
fn is_page(doc: &CosDocument, number: u32) -> bool {
    let object = doc.get(ObjRef::new(number, 0)).expect("it reads");
    let dict = object.as_dict();
    let kind = dict.and_then(|dict| dict.get_name(doc.intern(b"Type")));
    kind == Some(doc.intern(b"Page"))
}

/// The page objects of `doc` that its page tree does not have, whether
/// anything leads to them or not.
pub fn left_over(doc: &CosDocument) -> BTreeSet<u32> {
    let kids = pages::collect(doc);
    let tree: BTreeSet<u32> = kids.iter().map(|page| page.reference.num).collect();
    let others = (1..=doc.max_object_number()).filter(|number| !tree.contains(number));
    others.filter(|number| is_page(doc, *number)).collect()
}

/// The page objects that the trailer of `doc` leads to and its page tree does
/// not have.
pub fn outside_the_tree(doc: &CosDocument) -> BTreeSet<u32> {
    &left_over(doc) & &reached(doc)
}

/// Holds `doc`, saved without some of the pages it had, to leading to none of
/// them.
#[track_caller]
pub fn none_is_left(label: &str, doc: &CosDocument) {
    let left = outside_the_tree(doc);
    assert!(
        left.is_empty(),
        "{label}: something still names pages that were taken out: {left:?}"
    );
}
