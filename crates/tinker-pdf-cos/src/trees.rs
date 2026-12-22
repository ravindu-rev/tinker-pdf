//! Name trees and number trees (7.9.6, 7.9.7).
//!
//! Both are balanced search trees whose leaves hold a flat array of key/value
//! pairs. The specification promises the keys are sorted; enough producers
//! break that promise that this walks every leaf and sorts afterwards, which
//! costs one pass and removes a whole class of "the destination exists but
//! cannot be found" bug.
//!
//! Where the parts of a tree stand is the producer's to choose. Its root is an
//! object of its own or written in place, since no table that names a tree asks
//! for a reference to one, and a node's arrays and what is in them are direct
//! or behind references (7.3.10). It is read the same either way.
//!
//! The writers are here too, beside the readers they must satisfy:
//! [`write_name_tree`] and [`write_number_tree`] sort, split into leaves under
//! `/Kids` with `/Limits`, and refuse what the readers above would truncate.

use crate::doc::CosDocument;
use crate::limits;
use crate::name::{Name, NameTable};
use crate::object::{Dict, ObjRef, Object, PdfString};
use crate::resolve::Resolve;
use crate::warn::WarningKind;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// Collects every entry of a name tree rooted at `root` (7.9.6).
///
/// Keys are byte strings, not text: a destination name is matched literally,
/// never after a text decoding that might normalize it.
#[must_use]
pub fn name_tree(doc: &CosDocument, root: ObjRef) -> Vec<(Vec<u8>, Object)> {
    name_tree_in(doc, root)
}

/// [`name_tree`] through a [`Resolve`] view — an editor reading a tree it
/// has written or changed and not yet saved.
#[must_use]
pub fn name_tree_in<R: Resolve + ?Sized>(doc: &R, root: ObjRef) -> Vec<(Vec<u8>, Object)> {
    name_tree_of(doc, &Object::Ref(root))
}

/// [`name_tree_in`] for the value that stands where the tree belongs: a
/// reference to its root, or the root itself.
#[must_use]
pub fn name_tree_of<R: Resolve + ?Sized>(doc: &R, root: &Object) -> Vec<(Vec<u8>, Object)> {
    read_whole(doc, root, Key::Names)
        .into_iter()
        .filter_map(|(k, v)| match k {
            KeyValue::Bytes(b) => Some((b, v)),
            KeyValue::Number(_) => None,
        })
        .collect()
}

/// Finds one entry of a name tree, descending by `/Limits` (7.9.6).
///
/// A tree exists so a lookup does not have to read all of it: each interior
/// node declares the least and greatest key beneath it, and a key outside that
/// range means the whole subtree can be skipped. Collecting every entry and
/// searching the result — the only thing available before this — turns a
/// structure designed for thousands of destinations into a linear scan of
/// them, and reads every object on the way.
///
/// A node whose `/Limits` are missing or malformed is descended into anyway.
/// The entry is likely still there, and refusing to look because the index is
/// damaged is the opposite of what the leniency ladder is for.
#[must_use]
pub fn name_tree_lookup(doc: &CosDocument, root: ObjRef, key: &[u8]) -> Option<Object> {
    name_tree_lookup_in(doc, root, key)
}

/// [`name_tree_lookup`] through a [`Resolve`] view.
#[must_use]
pub fn name_tree_lookup_in<R: Resolve + ?Sized>(
    doc: &R,
    root: ObjRef,
    key: &[u8],
) -> Option<Object> {
    let mut visited = HashSet::new();
    descend(doc, root, key, 0, &mut visited)
}

fn descend<R: Resolve + ?Sized>(
    doc: &R,
    node: ObjRef,
    key: &[u8],
    depth: u32,
    visited: &mut HashSet<u32>,
) -> Option<Object> {
    if depth > limits::MAX_NEST_DEPTH || !visited.insert(node.num) {
        return None;
    }

    let object = doc.get(node).ok()?;
    let dict = object.as_dict()?;

    // A leaf: /Names is a flat [key value key value] array, sorted, so the
    // key is found by comparison rather than by scanning for equality.
    if let Some(names) = doc.resolve_key(dict, doc.intern(b"Names")).as_array() {
        for pair in names.chunks_exact(2) {
            let Some(name) = doc.resolve(&pair[0]).as_string().map(|s| s.bytes.clone()) else {
                continue;
            };
            if name == key {
                return Some(doc.resolve(&pair[1]).as_ref().clone());
            }
        }
        return None;
    }

    let kids = doc.resolve_key(dict, Name::KIDS);
    let kids = kids.as_array()?;
    for kid in kids.iter().take(limits::MAX_ARRAY_LEN) {
        let Some(reference) = kid.as_objref() else {
            continue;
        };
        if !within_limits(doc, reference, key) {
            continue;
        }
        if let Some(found) = descend(doc, reference, key, depth + 1, visited) {
            return Some(found);
        }
    }
    None
}

/// Whether a node's `/Limits` admit a key.
///
/// Absent or malformed limits admit everything: the index being damaged is no
/// reason to conclude the entry is not there.
fn within_limits<R: Resolve + ?Sized>(doc: &R, node: ObjRef, key: &[u8]) -> bool {
    let Ok(object) = doc.get(node) else {
        return true;
    };
    let Some(dict) = object.as_dict() else {
        return true;
    };
    let value = doc.resolve_key(dict, doc.intern(b"Limits"));
    let Some(pair) = value.as_array() else {
        return true;
    };
    let (Some(low), Some(high)) = (
        pair.first()
            .and_then(|o| doc.resolve(o).as_string().map(|s| s.bytes.clone())),
        pair.get(1)
            .and_then(|o| doc.resolve(o).as_string().map(|s| s.bytes.clone())),
    ) else {
        return true;
    };
    key >= low.as_slice() && key <= high.as_slice()
}

/// Finds one entry of a number tree, descending by `/Limits` (7.9.7), as
/// [`name_tree_lookup`] finds one of a name tree: a page's `/StructParents`
/// entry of a `/ParentTree` (14.7.4.4) is read without reading every other
/// page's.
#[must_use]
pub fn number_tree_lookup(doc: &CosDocument, root: ObjRef, key: i64) -> Option<Object> {
    number_tree_lookup_of(doc, &Object::Ref(root), key)
}

/// [`number_tree_lookup`] for the value that stands where the tree belongs, as
/// [`name_tree_of`] takes it, through a [`Resolve`] view.
#[must_use]
pub fn number_tree_lookup_of<R: Resolve + ?Sized>(
    doc: &R,
    root: &Object,
    key: i64,
) -> Option<Object> {
    let mut visited = HashSet::new();
    let keys = NumberKeys {
        nums: doc.intern(b"Nums"),
        limits: doc.intern(b"Limits"),
    };
    match root {
        Object::Ref(root) => descend_numbers(doc, *root, key, &keys, 0, &mut visited),
        root => number_under(doc, root.as_dict()?, key, &keys, 0, &mut visited),
    }
}

/// The names [`number_tree_lookup`] reads at every node, interned once.
struct NumberKeys {
    nums: Name,
    limits: Name,
}

fn descend_numbers<R: Resolve + ?Sized>(
    doc: &R,
    node: ObjRef,
    key: i64,
    keys: &NumberKeys,
    depth: u32,
    visited: &mut HashSet<u32>,
) -> Option<Object> {
    if depth > limits::MAX_NEST_DEPTH || !visited.insert(node.num) {
        return None;
    }

    let object = doc.get(node).ok()?;
    number_under(doc, object.as_dict()?, key, keys, depth, visited)
}

/// [`descend_numbers`] from a node in hand.
fn number_under<R: Resolve + ?Sized>(
    doc: &R,
    dict: &Dict,
    key: i64,
    keys: &NumberKeys,
    depth: u32,
    visited: &mut HashSet<u32>,
) -> Option<Object> {
    // A leaf: /Nums is a flat [key value key value] array. A root that is a
    // one-level tree may carry /Kids as well, so a miss here looks there.
    let mut held = None;
    if let Some(nums) = array_in(doc, dict, keys.nums, &mut held) {
        for pair in nums.chunks_exact(2).take(limits::MAX_ARRAY_LEN) {
            if integer(doc, &pair[0]) == Some(key) {
                return Some(doc.resolve(&pair[1]).as_ref().clone());
            }
        }
    }

    let mut held = None;
    let kids = array_in(doc, dict, Name::KIDS, &mut held)?;
    for kid in kids.iter().take(limits::MAX_ARRAY_LEN) {
        let Some(reference) = kid.as_objref() else {
            continue;
        };
        if !within_number_limits(doc, reference, key, keys) {
            continue;
        }
        if let Some(found) = descend_numbers(doc, reference, key, keys, depth + 1, visited) {
            return Some(found);
        }
    }
    None
}

/// Whether a number tree node's `/Limits` admit a key; absent or malformed
/// limits admit everything, as [`within_limits`]'s do.
fn within_number_limits<R: Resolve + ?Sized>(
    doc: &R,
    node: ObjRef,
    key: i64,
    keys: &NumberKeys,
) -> bool {
    let Ok(object) = doc.get(node) else {
        return true;
    };
    let Some(dict) = object.as_dict() else {
        return true;
    };
    let mut held = None;
    let Some(pair) = array_in(doc, dict, keys.limits, &mut held) else {
        return true;
    };
    let (Some(low), Some(high)) = (
        pair.first().and_then(|o| integer(doc, o)),
        pair.get(1).and_then(|o| integer(doc, o)),
    ) else {
        return true;
    };
    key >= low && key <= high
}

/// `dict`'s `key` as an array: a direct one read where it stands, and an
/// indirect one resolved into `held`, so a node's `/Kids`, `/Nums` and
/// `/Limits` are not copied to be read.
fn array_in<'a, R: Resolve + ?Sized>(
    doc: &R,
    dict: &'a Dict,
    key: Name,
    held: &'a mut Option<Arc<Object>>,
) -> Option<&'a [Object]> {
    match dict.get(key)? {
        Object::Array(items) => Some(items),
        other => {
            let held: &'a Arc<Object> = held.insert(doc.resolve(other));
            held.as_array()
        }
    }
}

/// An integer, direct or behind a reference.
fn integer<R: Resolve + ?Sized>(doc: &R, object: &Object) -> Option<i64> {
    match object {
        Object::Int(n) => Some(*n),
        Object::Ref(_) => doc.resolve(object).as_int(),
        _ => None,
    }
}

/// Collects every entry of a number tree rooted at `root` (7.9.7).
#[must_use]
pub fn number_tree(doc: &CosDocument, root: ObjRef) -> Vec<(i64, Object)> {
    number_tree_in(doc, root)
}

/// [`number_tree`] through a [`Resolve`] view.
#[must_use]
pub fn number_tree_in<R: Resolve + ?Sized>(doc: &R, root: ObjRef) -> Vec<(i64, Object)> {
    number_tree_of(doc, &Object::Ref(root))
}

/// [`number_tree_in`] for the value that stands where the tree belongs, as
/// [`name_tree_of`] takes it.
#[must_use]
pub fn number_tree_of<R: Resolve + ?Sized>(doc: &R, root: &Object) -> Vec<(i64, Object)> {
    let mut entries: Vec<(i64, Object)> = read_whole(doc, root, Key::Nums)
        .into_iter()
        .filter_map(|(k, v)| match k {
            KeyValue::Number(n) => Some((n, v)),
            KeyValue::Bytes(_) => None,
        })
        .collect();
    // 7.9.7: the keys ascend. Sorting here means a producer that emits them
    // out of order still gets correct lookups.
    crate::sort::by_key(&mut entries, |(n, _)| *n);
    entries
}

#[derive(Clone, Copy)]
enum Key {
    Names,
    Nums,
}

enum KeyValue {
    Bytes(Vec<u8>),
    Number(i64),
}

/// Every entry of the tree `root` is, or refers to, in the order its nodes
/// have them.
fn read_whole<R: Resolve + ?Sized>(doc: &R, root: &Object, kind: Key) -> Vec<(KeyValue, Object)> {
    let mut walk = Walk {
        doc,
        kind,
        leaf: match kind {
            Key::Names => doc.intern(b"Names"),
            Key::Nums => doc.intern(b"Nums"),
        },
        met: HashMap::new(),
        out: Vec::new(),
    };
    match root {
        Object::Ref(root) => walk.follow(*root, 0),
        root => {
            if let Some(dict) = root.as_dict() {
                walk.take(dict, 0);
            }
        }
    }
    walk.out
}

/// A tree being read whole, each of its nodes once: one that several name has
/// given its entries the first time, and reading it for each of them would cost
/// the product of the ways to it.
struct Walk<'d, R: ?Sized> {
    doc: &'d R,
    kind: Key,
    /// What a leaf keeps its entries under.
    leaf: Name,
    /// The nodes come to, each with whether the walk is still below it.
    met: HashMap<u32, bool>,
    out: Vec<(KeyValue, Object)>,
}

impl<R: Resolve + ?Sized> Walk<'_, R> {
    /// Reads the node at `node`.
    fn follow(&mut self, node: ObjRef, depth: u32) {
        if depth > limits::MAX_NEST_DEPTH || self.out.len() >= limits::MAX_TREE_ENTRIES {
            self.doc.warn(WarningKind::TreeTruncated);
            return;
        }
        match self.met.get(&node.num) {
            Some(true) => return self.doc.warn(WarningKind::TreeCycle),
            Some(false) => return,
            None => {}
        }
        let Ok(object) = self.doc.get(node) else {
            return;
        };
        if let Some(dict) = object.as_dict() {
            self.met.insert(node.num, true);
            self.take(dict, depth);
        }
        self.met.insert(node.num, false);
    }

    /// Takes a node's entries and those of its `/Kids`.
    ///
    /// 7.9.6: an intermediate node has /Kids, a leaf has /Names or /Nums. A
    /// node may legally have both when it is the root of a one-level tree.
    fn take(&mut self, dict: &Dict, depth: u32) {
        let mut held = None;
        let pairs = array_in(self.doc, dict, self.leaf, &mut held).unwrap_or_default();
        for pair in pairs.chunks(2) {
            let (Some(key), Some(value)) = (pair.first(), pair.get(1)) else {
                // An odd-length array: the last key has no value.
                self.doc.warn(WarningKind::TreeOddEntries);
                break;
            };
            let key = match self.kind {
                Key::Names => match key {
                    Object::String(name) => Some(name.bytes.clone()),
                    Object::Ref(_) => (self.doc.resolve(key).as_string()).map(|s| s.bytes.clone()),
                    _ => None,
                }
                .map(KeyValue::Bytes),
                Key::Nums => integer(self.doc, key).map(KeyValue::Number),
            };
            self.out.extend(key.map(|key| (key, value.clone())));
        }

        let mut held = None;
        let kids = array_in(self.doc, dict, Name::KIDS, &mut held).unwrap_or_default();
        for kid in kids.iter().filter_map(Object::as_objref) {
            self.follow(kid, depth + 1);
        }
    }
}

/// Looks one key up in the name tree `root` is, or refers to.
///
/// Linear over the collected entries: a document has tens of destinations, not
/// thousands, and building an index for one lookup costs more than it saves.
#[must_use]
pub fn lookup_name(doc: &CosDocument, root: &Object, key: &[u8]) -> Option<Object> {
    name_tree_of(doc, root)
        .into_iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v)
}

/// The number-tree value governing `index`: the entry with the greatest key
/// not exceeding it (7.9.7, and how `/PageLabels` is defined to work).
#[must_use]
pub fn lookup_number_range(entries: &[(i64, Object)], index: i64) -> Option<&Object> {
    entries
        .iter()
        .rev()
        .find(|(k, _)| *k <= index)
        .map(|(_, v)| v)
}

/// Entries in one leaf of a tree this module writes, and kids in one of its
/// intermediate nodes.
///
/// 7.9.6 leaves the shape to the writer. Sixty-four keeps a leaf a few
/// kilobytes for ordinary keys, and puts the reader's whole budget of
/// [`limits::MAX_TREE_ENTRIES`] three levels below the root: 4 096 leaves
/// under 64 intermediate nodes. A layout choice, not a limit on input, so it
/// is not public.
const TREE_FANOUT: usize = 64;

/// Why a name or number tree was not written.
///
/// Every variant means **nothing was added**: the entries are checked before
/// the first node is handed to the caller's sink, so a refusal leaves no
/// orphaned leaves behind.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TreeWriteError {
    /// Two entries carry this name. 7.9.6 maps each key to one value, and a
    /// reader given two finds whichever its search happens to reach first, so
    /// which one the caller meant is a decision for the caller, not a policy
    /// to hide here.
    DuplicateName(Vec<u8>),
    /// Two entries carry this number (7.9.7), for the same reason.
    DuplicateNumber(i64),
    /// More entries than [`limits::MAX_TREE_ENTRIES`], past which this
    /// repository's own reader stops and warns. Writing a tree that reads back
    /// truncated would be a file that looks complete and is not.
    TooManyEntries(usize),
}

impl core::fmt::Display for TreeWriteError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            TreeWriteError::DuplicateName(key) => {
                write!(
                    f,
                    "the name ({}) appears twice",
                    String::from_utf8_lossy(key)
                )
            }
            TreeWriteError::DuplicateNumber(key) => write!(f, "the number {key} appears twice"),
            TreeWriteError::TooManyEntries(count) => write!(
                f,
                "{count} entries, more than the {} a reader walks",
                limits::MAX_TREE_ENTRIES
            ),
        }
    }
}

impl std::error::Error for TreeWriteError {}

/// Writes a name tree (7.9.6) holding `entries`, and returns its root.
///
/// Keys are byte strings and are sorted by their bytes, which is the order
/// 7.9.6 requires and the one [`name_tree_lookup`] compares `/Limits` in.
///
/// Every node is handed to `add`, which stores it as an indirect object and
/// returns the reference: the way both writers in this crate hold objects, so
/// `DocumentEditor::add_name_tree` passes its `allocate` and `put`, and a
/// caller assembling an [`crate::write::ObjectSet`] passes a counter and
/// `insert`. Children are added before the nodes that list them.
///
/// The shape (Table 36): up to 64 entries are one root node with `/Names`.
/// More are leaves of 64 with `/Names` and `/Limits`, gathered under
/// intermediate nodes of up to 64 `/Kids` with `/Limits`, as many levels as
/// it takes, under a root with `/Kids` alone — the root is the one node Table
/// 36 gives no `/Limits`. The root is indirect as well, because the readers
/// here take a tree by reference.
///
/// # Errors
///
/// [`TreeWriteError`], before anything is added: a key given twice, or more
/// entries than [`limits::MAX_TREE_ENTRIES`], past which the reader stops.
pub fn write_name_tree(
    entries: Vec<(Vec<u8>, Object)>,
    names: &NameTable,
    add: impl FnMut(Object) -> ObjRef,
) -> Result<ObjRef, TreeWriteError> {
    if entries.len() > limits::MAX_TREE_ENTRIES {
        return Err(TreeWriteError::TooManyEntries(entries.len()));
    }
    let mut entries = entries;
    crate::sort::by(&mut entries, |a, b| a.0.cmp(&b.0));
    if let Some(key) = entries.windows(2).find_map(|pair| match pair {
        [a, b] if a.0 == b.0 => Some(a.0.clone()),
        _ => None,
    }) {
        return Err(TreeWriteError::DuplicateName(key));
    }
    let keyed = entries
        .into_iter()
        .map(|(key, value)| (Object::String(PdfString::literal(key)), value))
        .collect();
    Ok(write_tree(keyed, names.intern(b"Names"), names, add))
}

/// Writes a number tree (7.9.7) holding `entries`, and returns its root.
///
/// The same shape and the same `add` as [`write_name_tree`], with integer
/// keys in ascending numeric order under `/Nums`.
///
/// # Errors
///
/// As [`write_name_tree`].
pub fn write_number_tree(
    entries: Vec<(i64, Object)>,
    names: &NameTable,
    add: impl FnMut(Object) -> ObjRef,
) -> Result<ObjRef, TreeWriteError> {
    if entries.len() > limits::MAX_TREE_ENTRIES {
        return Err(TreeWriteError::TooManyEntries(entries.len()));
    }
    let mut entries = entries;
    crate::sort::by_key(&mut entries, |entry| entry.0);
    if let Some(key) = entries.windows(2).find_map(|pair| match pair {
        [a, b] if a.0 == b.0 => Some(a.0),
        _ => None,
    }) {
        return Err(TreeWriteError::DuplicateNumber(key));
    }
    let keyed = entries
        .into_iter()
        .map(|(key, value)| (Object::Int(key), value))
        .collect();
    Ok(write_tree(keyed, names.intern(b"Nums"), names, add))
}

/// One node already added, with the least and greatest key beneath it.
struct Placed {
    reference: ObjRef,
    least: Object,
    greatest: Object,
}

/// The shape both trees share, over keys already sorted and unique.
fn write_tree(
    entries: Vec<(Object, Object)>,
    leaf_key: Name,
    names: &NameTable,
    mut add: impl FnMut(Object) -> ObjRef,
) -> ObjRef {
    let pairs = |chunk: Vec<(Object, Object)>| -> Vec<Object> {
        chunk.into_iter().flat_map(|(k, v)| [k, v]).collect()
    };
    if entries.len() <= TREE_FANOUT {
        let mut root = Dict::new();
        root.insert(leaf_key, Object::Array(pairs(entries)));
        return add(Object::Dict(root));
    }

    let limits_key = names.intern(b"Limits");
    let node = |kind: Name, body: Vec<Object>, least: &Object, greatest: &Object| -> Object {
        let mut dict = Dict::new();
        dict.insert(kind, Object::Array(body));
        dict.insert(
            limits_key,
            Object::Array(vec![least.clone(), greatest.clone()]),
        );
        Object::Dict(dict)
    };

    let mut level: Vec<Placed> = Vec::new();
    let mut rest = entries.into_iter();
    loop {
        let chunk: Vec<(Object, Object)> = rest.by_ref().take(TREE_FANOUT).collect();
        let (Some(first), Some(last)) = (chunk.first(), chunk.last()) else {
            break;
        };
        let (least, greatest) = (first.0.clone(), last.0.clone());
        let leaf = node(leaf_key, pairs(chunk), &least, &greatest);
        level.push(Placed {
            reference: add(leaf),
            least,
            greatest,
        });
    }

    while level.len() > TREE_FANOUT {
        let mut above = Vec::with_capacity(level.len().div_ceil(TREE_FANOUT));
        for group in level.chunks(TREE_FANOUT) {
            let (Some(first), Some(last)) = (group.first(), group.last()) else {
                continue;
            };
            let kids = group.iter().map(|w| Object::Ref(w.reference)).collect();
            let interior = node(Name::KIDS, kids, &first.least, &last.greatest);
            above.push(Placed {
                reference: add(interior),
                least: first.least.clone(),
                greatest: last.greatest.clone(),
            });
        }
        level = above;
    }

    let mut root = Dict::new();
    root.insert(
        Name::KIDS,
        Object::Array(level.iter().map(|w| Object::Ref(w.reference)).collect()),
    );
    add(Object::Dict(root))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn range_lookup_takes_the_greatest_key_not_over() {
        let entries = vec![
            (0i64, Object::Int(10)),
            (5, Object::Int(20)),
            (10, Object::Int(30)),
        ];
        assert_eq!(lookup_number_range(&entries, 0), Some(&Object::Int(10)));
        assert_eq!(lookup_number_range(&entries, 4), Some(&Object::Int(10)));
        assert_eq!(lookup_number_range(&entries, 5), Some(&Object::Int(20)));
        assert_eq!(lookup_number_range(&entries, 999), Some(&Object::Int(30)));
        assert_eq!(
            lookup_number_range(&entries, -1),
            None,
            "before the first range there is nothing"
        );
        assert_eq!(lookup_number_range(&[], 0), None);
    }

    /// A number is found by descending the `/Limits`: in a root's own
    /// `/Nums` beside its `/Kids`, through two levels, into a node with no
    /// limits, and behind references to the array, the key and the value. A
    /// kid whose limits exclude the key is not read, so what it holds past
    /// them is not found, and a kid naming the root ends the descent there.
    #[test]
    fn a_number_is_found_by_descending_the_limits() {
        let bytes: &[u8] = b"%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\n\
10 0 obj\n<< /Nums [0 (root)] /Kids [11 0 R 12 0 R 13 0 R] >>\nendobj\n\
11 0 obj\n<< /Limits [1 4] /Nums [1 (one) 4 (four)] >>\nendobj\n\
12 0 obj\n<< /Limits [10 20] /Kids [10 0 R 14 0 R] >>\nendobj\n\
13 0 obj\n<< /Nums 15 0 R >>\nendobj\n\
14 0 obj\n<< /Limits [10 20] /Nums [15 (fifteen) 30 (past its limits)] >>\nendobj\n\
15 0 obj\n[16 0 R 17 0 R]\nendobj\n\
16 0 obj\n40\nendobj\n\
17 0 obj\n(forty)\nendobj\n\
trailer\n<< /Size 18 /Root 1 0 R >>\n%%EOF\n";
        let doc = CosDocument::open(bytes).expect("it opens");
        let found = |key| {
            number_tree_lookup(&doc, ObjRef::new(10, 0), key)
                .and_then(|value| value.as_string().map(|s| s.bytes.clone()))
        };
        assert_eq!(found(0), Some(b"root".to_vec()));
        assert_eq!(found(4), Some(b"four".to_vec()));
        assert_eq!(found(15), Some(b"fifteen".to_vec()));
        assert_eq!(found(40), Some(b"forty".to_vec()));
        assert_eq!(found(30), None, "held only past its node's limits");
        assert_eq!(found(5), None);
        // The root in hand, as it stands where a producer wrote it in place.
        let root = doc.get(ObjRef::new(10, 0)).expect("the root");
        for key in [0, 4, 15, 40] {
            assert!(number_tree_lookup_of(&doc, &root, key).is_some(), "{key}");
        }
    }

    /// `objects`, numbered from three, after a catalog and an empty page tree.
    fn opened(objects: &[String]) -> CosDocument {
        let mut bytes = String::from(
            "%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
             2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\n",
        );
        for (number, object) in (3..).zip(objects) {
            bytes.push_str(&format!("{number} 0 obj\n{object}\nendobj\n"));
        }
        let size = objects.len() + 3;
        bytes.push_str(&format!("trailer\n<< /Size {size} /Root 1 0 R >>\n%%EOF\n"));
        CosDocument::open(bytes.as_bytes()).expect("it opens")
    }

    /// What is wrong with the trees read of `doc`.
    fn told(doc: &CosDocument) -> Vec<WarningKind> {
        let of_a_tree = [
            WarningKind::TreeCycle,
            WarningKind::TreeTruncated,
            WarningKind::TreeOddEntries,
        ];
        let warnings = doc.warnings();
        let kinds = warnings.iter().map(|warning| warning.kind);
        kinds.filter(|kind| of_a_tree.contains(kind)).collect()
    }

    /// Every entry of a tree is read whatever of it stands behind a reference —
    /// a node's array of entries, of kids, a key — and whether its root does.
    #[test]
    fn a_tree_is_read_wherever_its_parts_stand() {
        let doc = opened(
            &[
                "<< /Kids 4 0 R >>",
                "[5 0 R 6 0 R]",
                "<< /Names 7 0 R >>",
                "<< /Names [8 0 R 2 (c) 3] >>",
                "[(a) 1]",
                "(b)",
                "<< /Kids 10 0 R >>",
                "[11 0 R 12 0 R]",
                "<< /Nums 13 0 R >>",
                "<< /Nums [14 0 R 2 7 3] >>",
                "[-1 1]",
                "4",
            ]
            .map(String::from),
        );
        for (root, names) in [(3, true), (9, false)] {
            let root = ObjRef::new(root, 0);
            let written = doc.get(root).expect("the root");
            for at in [&Object::Ref(root), &*written] {
                if names {
                    let entries = [(b"a", 1), (b"b", 2), (b"c", 3)];
                    let entries = entries.map(|(key, value)| (key.to_vec(), Object::Int(value)));
                    assert_eq!(name_tree_of(&doc, at), entries);
                    assert_eq!(lookup_name(&doc, at, b"b"), Some(Object::Int(2)));
                } else {
                    let entries = [(-1, 1), (4, 2), (7, 3)];
                    let entries = entries.map(|(key, value)| (key, Object::Int(value)));
                    assert_eq!(number_tree_of(&doc, at), entries);
                }
            }
        }
        assert!(name_tree_of(&doc, &Object::Null).is_empty());
        assert_eq!(told(&doc), []);
    }

    /// A node that several name is read once, and its entries are the tree's
    /// once: sixty nodes that name the next one twice hold one entry at the end
    /// of 2^60 ways to it. One that names a node above it ends there, and is
    /// told of.
    #[test]
    fn a_node_that_several_name_is_read_once() {
        let mut nodes: Vec<String> = (4..64)
            .map(|next| format!("<< /Kids [{next} 0 R {next} 0 R] >>"))
            .collect();
        nodes.push("<< /Names [(only) 1] >>".to_string());
        let doc = opened(&nodes);
        let entry = [(b"only".to_vec(), Object::Int(1))];
        assert_eq!(name_tree(&doc, ObjRef::new(3, 0)), entry);
        assert_eq!(told(&doc), []);

        nodes.push("<< /Kids [3 0 R 65 0 R 63 0 R] >>".to_string());
        nodes.push("<< /Kids [64 0 R] >>".to_string());
        let doc = opened(&nodes);
        assert_eq!(name_tree(&doc, ObjRef::new(64, 0)), entry);
        assert_eq!(told(&doc), [WarningKind::TreeCycle]);
    }
}
