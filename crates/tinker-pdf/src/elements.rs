//! Structure elements added to a document that is open (14.7).
//!
//! A tagged document claims every piece of its content: what is drawn on one
//! is an artifact, or it is in the structure tree. This puts it there: an
//! [`Element`] with everything in it goes in where the pages it is on are
//! read, and the parent tree (14.7.4.4) learns which element each piece of
//! content and each annotation is in.

use std::collections::BTreeMap;

use tinker_pdf_cos::{limits, trees, Dict, DocumentEditor, Name, ObjRef, Object, Resolve};

/// An element to be added, and what is in it.
pub(crate) struct Element {
    /// Its type, one of 14.8.4's.
    pub(crate) role: &'static [u8],
    /// What it holds, in the order it is read.
    pub(crate) kids: Vec<Kid>,
}

/// Something an [`Element`] holds.
pub(crate) enum Kid {
    /// An element of its own.
    Element(Element),
    /// The marked content `mcid` of `page` (14.7.4.2).
    Content { page: ObjRef, mcid: u32 },
    /// `annotation`, which is on `page` (14.7.4.3).
    Annotation { page: ObjRef, annotation: ObjRef },
}

/// Whether `editor`'s document has a structure tree elements can be added to.
pub(crate) fn has_tree(editor: &DocumentEditor) -> bool {
    tree(editor).is_some()
}

/// The structure tree root and its dictionary.
fn tree(editor: &DocumentEditor) -> Option<(ObjRef, Dict)> {
    let key = editor.intern(b"StructTreeRoot");
    let root = editor.catalog()?.get_ref(key)?;
    match editor.get(root)? {
        Object::Dict(dict) => Some((root, dict)),
        _ => None,
    }
}

/// Adds `element` to the structure tree, read before what is on page
/// `before` and the pages after it.
///
/// Returns `false`, having added nothing, for a document that has no tree.
pub(crate) fn insert(editor: &mut DocumentEditor, element: &Element, before: u32) -> bool {
    let Some((root, dict)) = tree(editor) else {
        return false;
    };
    // The one element that holds a whole document's content (14.8.4.2), or the
    // tree itself where it holds each piece on its own.
    let (parent, mut holder) = document_element(editor, &dict).unwrap_or((root, dict));
    let mut kids = kids_of(editor, &holder);
    let mut places = BTreeMap::new();
    for (index, page) in (0u32..).zip(editor.page_refs()) {
        places.entry(page).or_insert(index);
    }
    let after = |kid: &Object| page_of(editor, kid, &places).is_some_and(|page| page >= before);
    let at = kids.iter().position(after).unwrap_or(kids.len());

    let mut claims = Claims::default();
    let added = claims.write(editor, element, parent);
    kids.insert(at, Object::Ref(added));
    holder.insert(editor.intern(b"K"), Object::Array(kids));
    editor.put(parent, Object::Dict(holder));
    claims.record(editor, root);
    true
}

/// Has the annotations of `pages` gone through in the order the structure has them
/// (12.5.1).
pub(crate) fn tab_as_read(editor: &mut DocumentEditor, pages: &[ObjRef]) {
    let (tabs, by_structure) = (editor.intern(b"Tabs"), editor.intern(b"S"));
    for page in pages {
        if let Some(Object::Dict(mut dict)) = editor.get(*page) {
            dict.insert(tabs, Object::Name(by_structure));
            editor.put(*page, Object::Dict(dict));
        }
    }
}

/// The `Document` element that is all the tree directly holds.
fn document_element(editor: &DocumentEditor, tree: &Dict) -> Option<(ObjRef, Dict)> {
    let kids = kids_of(editor, tree);
    let [only] = kids.as_slice() else {
        return None;
    };
    let reference = only.as_objref()?;
    let Some(Object::Dict(dict)) = editor.get(reference) else {
        return None;
    };
    let role = editor.resolve_key(&dict, editor.intern(b"S")).as_name();
    (role == Some(editor.intern(b"Document"))).then_some((reference, dict))
}

/// What `/K` of an element or of the tree's root holds: one kid stands for an
/// array of it.
fn kids_of(editor: &DocumentEditor, dict: &Dict) -> Vec<Object> {
    let Some(kids) = dict.get(editor.intern(b"K")) else {
        return Vec::new();
    };
    match Resolve::resolve(editor, kids).as_ref() {
        Object::Array(kids) => kids.clone(),
        Object::Null => Vec::new(),
        _ => vec![kids.clone()],
    }
}

/// The place of the page `kid`, or the first thing in it, says it is on.
fn page_of(editor: &DocumentEditor, kid: &Object, places: &BTreeMap<ObjRef, u32>) -> Option<u32> {
    let page = editor.intern(b"Pg");
    let mut kid = kid.clone();
    for _ in 0..limits::MAX_NEST_DEPTH {
        let resolved = Resolve::resolve(editor, &kid);
        let dict = resolved.as_dict()?;
        if let Some(page) = dict.get_ref(page) {
            return places.get(&page).copied();
        }
        kid = kids_of(editor, dict).into_iter().next()?;
    }
    None
}

/// What the parent tree is to say of the elements added: which holds each
/// marked content of a page, by its `/MCID`, and which each annotation.
#[derive(Default)]
struct Claims {
    pages: BTreeMap<ObjRef, BTreeMap<u32, ObjRef>>,
    annotations: Vec<(ObjRef, ObjRef)>,
}

impl Claims {
    /// Writes `element` and what is in it, under `parent`.
    fn write(&mut self, editor: &mut DocumentEditor, element: &Element, parent: ObjRef) -> ObjRef {
        let reference = editor.allocate();
        let mut kids = Vec::with_capacity(element.kids.len());
        for kid in &element.kids {
            let item = |editor: &DocumentEditor, kind: &[u8], page: ObjRef| {
                let mut item = Dict::new();
                item.insert(Name::TYPE, Object::Name(editor.intern(kind)));
                item.insert(editor.intern(b"Pg"), Object::Ref(page));
                item
            };
            kids.push(match kid {
                Kid::Element(inner) => Object::Ref(self.write(editor, inner, reference)),
                Kid::Content { page, mcid } => {
                    self.pages
                        .entry(*page)
                        .or_default()
                        .insert(*mcid, reference);
                    let mut item = item(editor, b"MCR", *page);
                    item.insert(editor.intern(b"MCID"), Object::Int(i64::from(*mcid)));
                    Object::Dict(item)
                }
                Kid::Annotation { page, annotation } => {
                    self.annotations.push((*annotation, reference));
                    let mut item = item(editor, b"OBJR", *page);
                    item.insert(editor.intern(b"Obj"), Object::Ref(*annotation));
                    Object::Dict(item)
                }
            });
        }
        let mut dict = Dict::new();
        dict.insert(Name::TYPE, Object::Name(editor.intern(b"StructElem")));
        dict.insert(
            editor.intern(b"S"),
            Object::Name(editor.intern(element.role)),
        );
        dict.insert(editor.intern(b"P"), Object::Ref(parent));
        dict.insert(editor.intern(b"K"), Object::Array(kids));
        editor.put(reference, Object::Dict(dict));
        reference
    }

    /// Gives every page and annotation claimed a key of its own in the parent
    /// tree of the structure tree at `root`, after all it has.
    fn record(self, editor: &mut DocumentEditor, root: ObjRef) {
        let Some(Object::Dict(mut dict)) = editor.get(root) else {
            return;
        };
        let (tree_key, next_key) = (
            editor.intern(b"ParentTree"),
            editor.intern(b"ParentTreeNextKey"),
        );
        let tree = editor.resolve_key(&dict, tree_key);
        let parents = tree.as_dict().map(|tree| {
            let own = dict.get(tree_key).and_then(|at| editor.object_named(at));
            // A tree written into the root's dictionary is an object of its own
            // from here on.
            own.unwrap_or_else(|| {
                let own = editor.allocate();
                editor.put(own, Object::Dict(tree.clone()));
                own
            })
        });
        let had = parents.map(|tree| trees::number_tree_in(editor, tree));
        let last = had.unwrap_or_default().iter().map(|(key, _)| *key).max();
        let stated = editor.resolve_key(&dict, next_key).as_int().unwrap_or(0);
        let mut key = last
            .map_or(0, |last| last.saturating_add(1))
            .max(stated)
            .max(0);

        let mut entries = Vec::new();
        let mut named = |editor: &mut DocumentEditor, object: ObjRef, entry: &[u8], value| {
            if let Some(Object::Dict(mut dict)) = editor.get(object) {
                dict.insert(editor.intern(entry), Object::Int(key));
                editor.put(object, Object::Dict(dict));
                entries.push((key, value));
                key = key.saturating_add(1);
            }
        };
        for (page, marks) in self.pages {
            let length = marks
                .keys()
                .next_back()
                .map_or(0, |last| *last as usize + 1);
            let mut held = vec![Object::Null; length];
            for (mcid, element) in marks {
                if let Some(slot) = held.get_mut(mcid as usize) {
                    *slot = Object::Ref(element);
                }
            }
            named(editor, page, b"StructParents", Object::Array(held));
        }
        for (annotation, element) in self.annotations {
            named(editor, annotation, b"StructParent", Object::Ref(element));
        }

        let tree = match parents {
            Some(tree) => {
                extend(editor, tree, entries);
                Some(tree)
            }
            None => editor.add_number_tree(entries).ok(),
        };
        if let Some(tree) = tree {
            dict.insert(tree_key, Object::Ref(tree));
        }
        dict.insert(next_key, Object::Int(key));
        editor.put(root, Object::Dict(dict));
    }
}

/// Adds `entries`, each past every key it has, to the number tree at `root`
/// (7.9.7): to its own `/Nums`, or as one more leaf where it has `/Kids`.
fn extend(editor: &mut DocumentEditor, root: ObjRef, entries: Vec<(i64, Object)>) {
    let (Some((first, _)), Some((last, _))) = (entries.first(), entries.last()) else {
        return;
    };
    let limits = Object::Array(vec![Object::Int(*first), Object::Int(*last)]);
    let Some(Object::Dict(mut node)) = editor.get(root) else {
        return;
    };
    let added = entries
        .into_iter()
        .flat_map(|(key, value)| [Object::Int(key), value]);
    let numbers = editor.intern(b"Nums");
    let array = |editor: &DocumentEditor, node: &Dict, key: Name| {
        let array = Resolve::resolve_key(editor, node, key);
        array.as_array().map(<[Object]>::to_vec)
    };
    if let Some(mut kids) = array(editor, &node, Name::KIDS) {
        let mut leaf = Dict::new();
        leaf.insert(editor.intern(b"Limits"), limits);
        leaf.insert(numbers, Object::Array(added.collect()));
        let reference = editor.allocate();
        editor.put(reference, Object::Dict(leaf));
        kids.push(Object::Ref(reference));
        node.insert(Name::KIDS, Object::Array(kids));
    } else {
        let mut held = array(editor, &node, numbers).unwrap_or_default();
        held.extend(added);
        node.insert(numbers, Object::Array(held));
    }
    editor.put(root, Object::Dict(node));
}
