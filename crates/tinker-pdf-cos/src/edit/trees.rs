//! Writing name and number trees (7.9.6, 7.9.7) into the editor's overlay, and taking
//! an entry out of one.

use std::cmp::Ordering;
use std::collections::HashSet;
use std::sync::Arc;

use super::DocumentEditor;
use crate::limits;
use crate::name::{Name, NameTable};
use crate::object::{Dict, ObjRef, Object};
use crate::resolve::Resolve;
use crate::trees::{self, TreeWriteError};

/// A key of a tree.
#[derive(Clone, Copy, Debug)]
pub(super) enum TreeKey<'k> {
    /// A name tree's (7.9.6).
    Name(&'k [u8]),
    /// A number tree's (7.9.7).
    Number(i64),
}

impl TreeKey<'_> {
    /// The entry of a node that has the pairs.
    fn leaf(self) -> &'static [u8] {
        match self {
            TreeKey::Name(_) => b"Names",
            TreeKey::Number(_) => b"Nums",
        }
    }

    /// How `other`, a key of the same tree, stands to this one.
    fn ordered(self, other: &Object) -> Option<Ordering> {
        match (self, other) {
            (TreeKey::Name(key), Object::String(other)) => Some(other.bytes.as_slice().cmp(key)),
            (TreeKey::Number(key), Object::Int(other)) => Some(other.cmp(&key)),
            _ => None,
        }
    }
}

/// How two keys of one tree stand to each other.
fn ordered(one: &Object, other: &Object) -> Ordering {
    match (one, other) {
        (Object::String(one), Object::String(other)) => one.bytes.cmp(&other.bytes),
        (Object::Int(one), Object::Int(other)) => one.cmp(other),
        _ => Ordering::Equal,
    }
}

/// An entry of a tree, with where it is.
pub(super) struct TreeEntry {
    /// The entry's value.
    pub(super) value: Object,
    /// The nodes on the way to it, the root first and the one that has it last, each
    /// with the object it is: a root can be a value of whatever has the tree.
    nodes: Vec<(Option<ObjRef>, Dict)>,
}

impl DocumentEditor {
    /// The entry under `key` of the tree whose root is `root`, a reference to it or the
    /// dictionary itself.
    pub(super) fn tree_entry(&self, root: &Object, key: TreeKey<'_>) -> Option<TreeEntry> {
        let (r, root) = match root {
            Object::Dict(root) => (None, root.clone()),
            other => self
                .dictionary_at(other.as_objref()?)
                .map(|(r, root)| (Some(r), root))?,
        };
        let mut nodes = Vec::new();
        let value = self.descend(r, root, key, &mut HashSet::new(), &mut nodes)?;
        Some(TreeEntry { value, nodes })
    }

    /// [`DocumentEditor::tree_entry`] from the node that is `r` down, whose way is left
    /// in `nodes`.
    fn descend(
        &self,
        r: Option<ObjRef>,
        node: Dict,
        key: TreeKey<'_>,
        visited: &mut HashSet<u32>,
        nodes: &mut Vec<(Option<ObjRef>, Dict)>,
    ) -> Option<Object> {
        if nodes.len() > limits::MAX_NEST_DEPTH as usize {
            return None;
        }
        let pairs = Resolve::resolve_key(self, &node, self.intern(key.leaf()));
        let held = pairs.as_array().unwrap_or_default().chunks_exact(2);
        let found = held.filter_map(|pair| match pair {
            [own, value] if self.is_key(own, key) => Some(value.clone()),
            _ => None,
        });
        let found = found.take(1).next();
        let kids = Resolve::resolve_key(self, &node, Name::KIDS);
        nodes.push((r, node));
        if found.is_some() {
            return found;
        }
        for kid in kids.as_array().unwrap_or_default() {
            let Some((kid, node)) = kid.as_objref().and_then(|kid| self.dictionary_at(kid)) else {
                continue;
            };
            // Limits that are damaged keep nothing out ([`trees::name_tree_lookup`]).
            let outside = self.limits_of(&node).is_some_and(|(least, greatest)| {
                key.ordered(&least) == Some(Ordering::Greater)
                    || key.ordered(&greatest) == Some(Ordering::Less)
            });
            if outside || !visited.insert(kid.num) {
                continue;
            }
            let found = self.descend(Some(kid), node, key, visited, nodes);
            if found.is_some() {
                return found;
            }
        }
        nodes.pop();
        None
    }

    fn is_key(&self, own: &Object, key: TreeKey<'_>) -> bool {
        key.ordered(&Resolve::resolve(self, own)) == Some(Ordering::Equal)
    }

    /// The `/Limits` of a node.
    fn limits_of(&self, node: &Dict) -> Option<(Object, Object)> {
        let limits = Resolve::resolve_key(self, node, self.intern(b"Limits"));
        match limits.as_array()? {
            [least, greatest] => {
                let [least, greatest] = [least, greatest].map(|end| Resolve::resolve(self, end));
                Some((least.as_ref().clone(), greatest.as_ref().clone()))
            }
            _ => None,
        }
    }

    /// The least and the greatest key that `node` has, or that its kids say they have.
    fn ends_of(&self, node: &Dict, key: TreeKey<'_>) -> Option<(Object, Object)> {
        let pairs = Resolve::resolve_key(self, node, self.intern(key.leaf()));
        let kids = Resolve::resolve_key(self, node, Name::KIDS);
        let own = pairs.as_array().unwrap_or_default().chunks_exact(2);
        let own = own.filter_map(|pair| {
            let own = Resolve::resolve(self, pair.first()?).as_ref().clone();
            Some((own.clone(), own))
        });
        let below = kids
            .as_array()
            .unwrap_or_default()
            .iter()
            .filter_map(|kid| {
                let (_, node) = self.dictionary_at(kid.as_objref()?)?;
                self.limits_of(&node)
            });
        own.chain(below).reduce(|(least, greatest), (low, high)| {
            let least = std::cmp::min_by(least, low, ordered);
            let greatest = std::cmp::max_by(greatest, high, ordered);
            (least, greatest)
        })
    }

    /// Takes `entry`, which [`DocumentEditor::tree_entry`] has just found under `key`,
    /// out of its tree.
    ///
    /// Written are the node that has it and, above that, those whose `/Limits` it was an
    /// end of; one that is left with nothing goes, and its parent is written without it.
    /// The root stays, with no entry in it where there is no other.
    ///
    /// Returns the root where that is no object of its own and is changed, for whatever
    /// has it.
    pub(super) fn remove_tree_entry(
        &mut self,
        entry: TreeEntry,
        key: TreeKey<'_>,
    ) -> Option<Object> {
        let (leaf, limits) = (self.intern(key.leaf()), self.intern(b"Limits"));
        let mut nodes = entry.nodes;
        let (mut r, mut node) = nodes.pop()?;
        let pairs = Resolve::resolve_key(self, &node, leaf);
        let mut kept = Vec::new();
        for pair in pairs.as_array().unwrap_or_default().chunks(2) {
            if !pair.first().is_some_and(|own| self.is_key(own, key)) {
                kept.extend_from_slice(pair);
            }
        }
        node.insert(leaf, Object::Array(kept));
        loop {
            let empty = [leaf, Name::KIDS].into_iter().all(|key| {
                let list = Resolve::resolve_key(self, &node, key);
                list.as_array().is_none_or(<[Object]>::is_empty)
            });
            let above = if empty { nodes.pop() } else { None };
            if let (Some(gone), Some((above, parent))) = (r, above) {
                self.delete(gone);
                let kids = Resolve::resolve_key(self, &parent, Name::KIDS);
                let kids = kids.as_array().unwrap_or_default().iter();
                let others = kids.filter(|kid| self.number_of(kid) != Some(gone.num));
                let others = Object::Array(others.cloned().collect());
                (r, node) = (above, parent);
                node.insert(Name::KIDS, others);
                continue;
            }
            let was = self.limits_of(&node);
            let ends = was.as_ref().and_then(|_| self.ends_of(&node, key));
            if let Some((least, greatest)) = ends.clone() {
                node.insert(limits, Object::Array(vec![least, greatest]));
            }
            match r {
                Some(r) => self.put_stated(r, Object::Dict(node)),
                None => return Some(Object::Dict(node)),
            }
            // What is above says no more of it than its ends.
            if was == ends {
                return None;
            }
            (r, node) = nodes.pop()?;
        }
    }

    /// The number of the object that `object` refers to, where it does.
    pub(super) fn number_of(&self, object: &Object) -> Option<u32> {
        self.object_behind(object.as_objref()?).map(|(r, _)| r.num)
    }

    /// Writes a name tree holding `entries` as new objects, and returns its
    /// root for the caller to hang where it belongs — `/Names /Dests`,
    /// `/Names /EmbeddedFiles`, anything 7.7.4 lists.
    ///
    /// Every node is allocated and put here; nothing already in the document
    /// is touched. See [`trees::write_name_tree`] for the shape.
    ///
    /// # Errors
    ///
    /// [`TreeWriteError`] for a key given twice or more entries than the
    /// reader walks, and then **nothing was written**: no number allocated,
    /// no node put, so the editor is exactly as it was.
    pub fn add_name_tree(
        &mut self,
        entries: Vec<(Vec<u8>, Object)>,
    ) -> Result<ObjRef, TreeWriteError> {
        self.add_tree(Self::put, |names, add| {
            trees::write_name_tree(entries, names, add)
        })
    }

    /// [`DocumentEditor::add_name_tree`] for entries whose numbers the file or
    /// a caller states, as [`DocumentEditor::put_stated`] is
    /// [`DocumentEditor::put`]: a tree that takes the place of another has the
    /// other's.
    #[doc(hidden)]
    pub fn add_name_tree_stated(
        &mut self,
        entries: Vec<(Vec<u8>, Object)>,
    ) -> Result<ObjRef, TreeWriteError> {
        self.add_tree(Self::put_stated, |names, add| {
            trees::write_name_tree(entries, names, add)
        })
    }

    /// [`DocumentEditor::add_name_tree_stated`] for a tree the document has, with an entry
    /// more or one changed: two that it has under one name both stay
    /// ([`trees::rewrite_name_tree`]).
    pub(super) fn rewrite_name_tree(
        &mut self,
        entries: Vec<(Vec<u8>, Object)>,
    ) -> Result<ObjRef, TreeWriteError> {
        self.add_tree(Self::put_stated, |names, add| {
            trees::rewrite_name_tree(entries, names, add)
        })
    }

    /// Writes a number tree holding `entries` as new objects, and returns its
    /// root — for `/PageLabels`, a structure tree's `/ParentTree`, or any
    /// other 7.9.7 tree.
    ///
    /// # Errors
    ///
    /// As [`DocumentEditor::add_name_tree`], and with the same guarantee that
    /// a refusal writes nothing.
    pub fn add_number_tree(
        &mut self,
        entries: Vec<(i64, Object)>,
    ) -> Result<ObjRef, TreeWriteError> {
        self.add_tree(Self::put, |names, add| {
            trees::write_number_tree(entries, names, add)
        })
    }

    /// [`DocumentEditor::add_number_tree`], as
    /// [`DocumentEditor::add_name_tree_stated`] is
    /// [`DocumentEditor::add_name_tree`].
    #[doc(hidden)]
    pub fn add_number_tree_stated(
        &mut self,
        entries: Vec<(i64, Object)>,
    ) -> Result<ObjRef, TreeWriteError> {
        self.add_tree(Self::put_stated, |names, add| {
            trees::write_number_tree(entries, names, add)
        })
    }

    /// A tree `write` hands each node of to be put here by `put`.
    fn add_tree(
        &mut self,
        put: fn(&mut Self, ObjRef, Object),
        write: impl FnOnce(
            &NameTable,
            &mut dyn FnMut(Object) -> ObjRef,
        ) -> Result<ObjRef, TreeWriteError>,
    ) -> Result<ObjRef, TreeWriteError> {
        // The document behind its own handle, so the name table it lends is
        // not a borrow of the editor the sink needs mutably.
        let doc = Arc::clone(&self.doc);
        write(doc.names_table(), &mut |node| {
            let r = self.allocate();
            put(self, r, node);
            r
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::CosDocument;
    use crate::object::PdfString;

    fn editor() -> DocumentEditor {
        let file: &[u8] = b"%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
            2 0 obj\n<< /Type /Pages /Kids [] /Count 0 >>\nendobj\n\
            trailer\n<< /Size 3 /Root 1 0 R >>\n%%EOF\n";
        DocumentEditor::new(Arc::new(CosDocument::open(file).expect("it opens")))
    }

    /// Every node of the tree under `root` but the root: how many there are, each of them
    /// with something in it, and with the `/Limits` of what is.
    fn nodes(editor: &DocumentEditor, root: ObjRef, key: TreeKey<'_>) -> usize {
        let (_, dict) = editor.dictionary_at(root).expect("a node");
        let kids = dict.get_array(Name::KIDS).unwrap_or_default().to_vec();
        kids.iter().fold(0, |count, kid| {
            let kid = kid.as_objref().expect("a reference");
            let (_, node) = editor.dictionary_at(kid).expect("a node");
            let ends = editor.ends_of(&node, key);
            assert!(ends.is_some(), "a node with nothing in it");
            assert_eq!(editor.limits_of(&node), ends);
            count + 1 + nodes(editor, kid, key)
        })
    }

    /// An entry goes with nothing said of it by any node, wherever in the tree it was,
    /// and every other stays where a search finds it.
    #[test]
    fn an_entry_goes_out_of_a_tree_and_the_rest_are_found() {
        let mut editor = editor();
        // Three levels under the root.
        let count = 64 * 64 + 10;
        let entries = (0..count).map(|n| (n * 2, Object::Int(n))).collect();
        let root = editor.add_number_tree(entries).expect("a tree");
        let all = nodes(&editor, root, TreeKey::Number(0));
        assert_eq!(all, 65 + 2);

        let find = |editor: &DocumentEditor, key: i64| {
            let entry = editor.tree_entry(&Object::Ref(root), TreeKey::Number(key))?;
            entry.value.as_int()
        };
        let mut gone = Vec::new();
        let mut take = |editor: &mut DocumentEditor, n: i64| {
            let key = TreeKey::Number(n * 2);
            let entry = editor.tree_entry(&Object::Ref(root), key).expect("found");
            assert_eq!(entry.value, Object::Int(n));
            assert_eq!(editor.remove_tree_entry(entry, key), None);
            gone.push(n);
        };
        // The middle of a leaf, both ends of one, and of the whole tree.
        for n in [100, 128, 191, 0, count - 1] {
            take(&mut editor, n);
        }
        assert_eq!(nodes(&editor, root, TreeKey::Number(0)), all);
        // All that is left of the last leaf, which was all of the last node above it.
        for n in 64 * 64..count - 1 {
            take(&mut editor, n);
        }
        assert_eq!(nodes(&editor, root, TreeKey::Number(0)), all - 2);
        for n in 0..count {
            let expected = (!gone.contains(&n)).then_some(n);
            assert_eq!(find(&editor, n * 2), expected);
            assert_eq!(find(&editor, n * 2 + 1), None);
        }
        assert_eq!(
            trees::number_tree_in(&editor, root).len(),
            usize::try_from(count).expect("a count") - gone.len()
        );
    }

    /// A tree whose root is no object of its own is handed back for whatever has it, and
    /// one that is left with nothing is an empty tree.
    #[test]
    fn a_tree_held_in_place_is_given_back_without_the_entry() {
        let mut editor = editor();
        let names = editor.intern(b"Names");
        let name = |text: &[u8]| Object::String(PdfString::literal(text.to_vec()));
        let pairs = vec![name(b"a"), Object::Int(1), name(b"b"), Object::Int(2)];
        let mut tree = Object::Dict([(names, Object::Array(pairs))].into_iter().collect());
        for (key, left) in [(b"b", 2), (b"a", 0)] {
            let key = TreeKey::Name(key);
            let entry = editor.tree_entry(&tree, key).expect("found");
            tree = editor.remove_tree_entry(entry, key).expect("changed");
            let dict = tree.as_dict().expect("a dictionary");
            assert_eq!(dict.get_array(names).map(<[Object]>::len), Some(left));
            assert!(editor.tree_entry(&tree, key).is_none());
        }
        assert!(!editor.is_dirty());
    }

    /// A tree that is its own kid is gone round once.
    #[test]
    fn a_tree_in_a_circle_ends() {
        let mut editor = editor();
        let (one, other) = (editor.allocate(), editor.allocate());
        for (r, kid) in [(one, other), (other, one)] {
            let kids = Object::Array(vec![Object::Ref(kid)]);
            let node = Dict::from_iter([(Name::KIDS, kids)]);
            editor.put(r, Object::Dict(node));
        }
        assert!(editor
            .tree_entry(&Object::Ref(one), TreeKey::Number(3))
            .is_none());
    }
}
