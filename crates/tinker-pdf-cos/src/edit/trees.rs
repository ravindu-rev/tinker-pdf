//! Writing name and number trees (7.9.6, 7.9.7) into the editor's overlay, and changing
//! what one says under some of its keys.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use super::DocumentEditor;
use crate::limits;
use crate::name::{Name, NameTable};
use crate::object::{Dict, ObjRef, Object};
use crate::resolve::Resolve;
use crate::trees::{self, TreeWriteError};

/// A key of a tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum TreeKey<'k> {
    /// A name tree's (7.9.6).
    Name(&'k [u8]),
    /// A number tree's (7.9.7).
    Number(i64),
}

impl<'k> TreeKey<'k> {
    /// The key that `key` is, in a tree's pairs or its `/Limits`.
    fn of(key: &'k Object) -> Option<TreeKey<'k>> {
        match key {
            Object::String(key) => Some(TreeKey::Name(&key.bytes)),
            Object::Int(key) => Some(TreeKey::Number(*key)),
            _ => None,
        }
    }

    /// The entry of a node that has the pairs.
    fn leaf(self) -> &'static [u8] {
        match self {
            TreeKey::Name(_) => b"Names",
            TreeKey::Number(_) => b"Nums",
        }
    }
}

/// What becomes of the entries of a tree under some keys: the value one is given, or none
/// where it goes.
pub(super) type TreeChanges<'k> = BTreeMap<TreeKey<'k>, Option<Object>>;

/// How two keys of one tree stand to each other.
fn ordered(one: &Object, other: &Object) -> Ordering {
    match (one, other) {
        (Object::String(one), Object::String(other)) => one.bytes.cmp(&other.bytes),
        (Object::Int(one), Object::Int(other)) => one.cmp(other),
        _ => Ordering::Equal,
    }
}

/// A change of a tree on its way through it.
struct TreeWalk<'c, 'k> {
    changes: &'c TreeChanges<'k>,
    /// The entry of a node that has the pairs.
    leaf: Name,
    /// The nodes met below the root, and whether each is left with nothing.
    met: HashMap<u32, bool>,
    /// How many of them are others now.
    written: usize,
}

impl DocumentEditor {
    /// What the tree whose root is `root` has under those of `keys` it has at all, each
    /// node read once however many they are.
    pub(super) fn tree_values<'k>(
        &self,
        root: &Object,
        keys: &BTreeSet<TreeKey<'k>>,
    ) -> BTreeMap<TreeKey<'k>, Object> {
        let mut values = BTreeMap::new();
        let (Some(key), Some((_, root))) = (keys.first(), self.dictionary_of(root)) else {
            return values;
        };
        let leaf = self.intern(key.leaf());
        let asked: Vec<TreeKey<'k>> = keys.iter().copied().collect();
        let mut visited = HashSet::new();
        let mut next = vec![(root, 0)];
        while let Some((node, depth)) = next.pop() {
            let pairs = Resolve::resolve_key(self, &node, leaf);
            for pair in pairs.as_array().unwrap_or_default().chunks_exact(2) {
                let [own, value] = pair else {
                    continue;
                };
                let own = Resolve::resolve(self, own);
                let at = TreeKey::of(&own).and_then(|own| asked.binary_search(&own).ok());
                if let Some(key) = at.and_then(|at| asked.get(at)) {
                    values.entry(*key).or_insert_with(|| value.clone());
                }
            }
            if depth >= limits::MAX_NEST_DEPTH {
                continue;
            }
            let kids = Resolve::resolve_key(self, &node, Name::KIDS);
            // The first of them is looked at first, whose entries come before others'.
            for kid in kids.as_array().unwrap_or_default().iter().rev() {
                let kid = kid.as_objref().filter(|kid| visited.insert(kid.num));
                let Some((r, node)) = kid.and_then(|kid| self.dictionary_at(kid)) else {
                    continue;
                };
                let is_new = kid == Some(r) || visited.insert(r.num);
                let within = self.is_within(&node, |least, greatest| {
                    keys.range(least..=greatest).next().is_some()
                });
                if is_new && within {
                    next.push((node, depth.saturating_add(1)));
                }
            }
        }
        values
    }

    /// Whether `is_there` has something between the ends of `node`, which are its
    /// `/Limits`. Limits that are damaged keep nothing out ([`trees::name_tree_lookup`]).
    fn is_within(
        &self,
        node: &Dict,
        is_there: impl FnOnce(TreeKey<'_>, TreeKey<'_>) -> bool,
    ) -> bool {
        let Some((least, greatest)) = self.limits_of(node) else {
            return true;
        };
        match (TreeKey::of(&least), TreeKey::of(&greatest)) {
            (Some(least), Some(greatest)) if least <= greatest => is_there(least, greatest),
            _ => true,
        }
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

    /// The least and the greatest key that `node` has in its entry `leaf`, or that its
    /// kids say they have.
    fn ends_of(&self, node: &Dict, leaf: Name) -> Option<(Object, Object)> {
        let pairs = Resolve::resolve_key(self, node, leaf);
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

    /// Has the tree whose root is `root` say what `changes` does under its keys, those of
    /// them it has.
    ///
    /// Written are the nodes that have them and, above those, the ones that are then
    /// others in their `/Kids` or `/Limits`, each once; one that is left with nothing goes.
    /// The root stays, with no entry in it where there is no other.
    ///
    /// Returns the root where that is no object of its own and is changed, for whatever
    /// has it.
    pub(super) fn change_tree(
        &mut self,
        root: &Object,
        changes: &TreeChanges<'_>,
    ) -> Option<Object> {
        let (key, _) = changes.first_key_value()?;
        let (r, root) = self.dictionary_of(root)?;
        let mut walk = TreeWalk {
            changes,
            leaf: self.intern(key.leaf()),
            met: HashMap::new(),
            written: 0,
        };
        walk.met.extend(r.map(|r| (r.num, false)));
        let root = Object::Dict(self.change_node(root, &mut walk, 0)?);
        match r {
            Some(r) => {
                self.put_stated(r, root);
                None
            }
            None => Some(root),
        }
    }

    /// The node `node`, `depth` below its tree's root, as `walk` leaves it, what is below it
    /// being written; `None` where it stays as it is.
    fn change_node(
        &mut self,
        mut node: Dict,
        walk: &mut TreeWalk<'_, '_>,
        depth: u32,
    ) -> Option<Dict> {
        let pairs = Resolve::resolve_key(self, &node, walk.leaf);
        let pairs = pairs.as_array().unwrap_or_default();
        let mut own = Vec::with_capacity(pairs.len());
        let mut changed = false;
        for pair in pairs.chunks(2) {
            let key = pair.first().map(|key| (key, Resolve::resolve(self, key)));
            let change = key.as_ref().and_then(|(key, named)| {
                let change = walk.changes.get(&TreeKey::of(named)?)?;
                Some((*key, change))
            });
            match change {
                Some((key, change)) => {
                    changed = true;
                    let value = change.iter();
                    own.extend(value.flat_map(|value| [key.clone(), value.clone()]));
                }
                None => own.extend_from_slice(pair),
            }
        }
        if changed {
            node.insert(walk.leaf, Object::Array(own));
        }

        let kids = Resolve::resolve_key(self, &node, Name::KIDS);
        let kids = kids.as_array().unwrap_or_default();
        let before = walk.written;
        let mut left = Vec::with_capacity(kids.len());
        for entry in kids {
            let is_empty = entry.as_objref().is_some_and(|kid| {
                let known = walk.met.get(&kid.num).copied();
                known.unwrap_or_else(|| self.change_kid(kid, walk, depth))
            });
            if !is_empty {
                left.push(entry.clone());
            }
        }
        if left.len() < kids.len() {
            changed = true;
            node.insert(Name::KIDS, Object::Array(left));
        }
        if changed || walk.written > before {
            // What is above says no more of it than its ends.
            let was = self.limits_of(&node);
            let ends = was.as_ref().and_then(|_| self.ends_of(&node, walk.leaf));
            if let Some((least, greatest)) = ends.filter(|ends| was.as_ref() != Some(ends)) {
                changed = true;
                let ends = Object::Array(vec![least, greatest]);
                node.insert(self.intern(b"Limits"), ends);
            }
        }
        changed.then_some(node)
    }

    /// Writes the node that `kid`, in a node `depth` below its tree's root, refers to as
    /// `walk` leaves it, or deletes it where that is with nothing: returns whether it is.
    fn change_kid(&mut self, kid: ObjRef, walk: &mut TreeWalk<'_, '_>, depth: u32) -> bool {
        let Some((r, node)) = self.dictionary_at(kid) else {
            return false;
        };
        // What is met again on the way down from it is not gone round again.
        let mut is_empty = walk.met.get(&r.num).copied();
        if is_empty.is_none() {
            walk.met.insert(r.num, false);
            let changes = walk.changes;
            let within = self.is_within(&node, |least, greatest| {
                changes.range(least..=greatest).next().is_some()
            });
            let within = within && depth < limits::MAX_NEST_DEPTH;
            let now = within.then(|| self.change_node(node, walk, depth.saturating_add(1)));
            if let Some(now) = now.flatten() {
                walk.written = walk.written.saturating_add(1);
                let bare = [walk.leaf, Name::KIDS].into_iter().all(|key| {
                    let list = Resolve::resolve_key(self, &now, key);
                    list.as_array().is_none_or(<[Object]>::is_empty)
                });
                if bare {
                    self.delete(r);
                } else {
                    self.put_stated(r, Object::Dict(now));
                }
                is_empty = Some(bare);
            }
        }
        let is_empty = is_empty.unwrap_or(false);
        walk.met.extend([kid.num, r.num].map(|num| (num, is_empty)));
        is_empty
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
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     trees, CosDocument, Dict, DocumentBuilder, DocumentEditor, Object,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let document = Arc::new(CosDocument::open(builder.finish())?);
    /// let mut editor = DocumentEditor::new(document);
    /// // Pages that a form refers to by names (7.7.4 Table 31).
    /// let pages = editor.page_refs();
    /// let named = [(b"cover", pages[0]), (b"terms", pages[1])];
    /// let named = named.map(|(name, page)| (name.to_vec(), Object::Ref(page)));
    /// let tree = editor.add_name_tree(named.to_vec())?;
    /// let names = Dict::from_entries([(editor.intern(b"Pages"), Object::Ref(tree))]);
    /// editor.set_entry("/Root/Names", Object::Dict(names))?;
    ///
    /// assert_eq!(trees::name_tree_in(&editor, tree), named);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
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
        let _entry = self.enter("add_name_tree");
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
        let _entry = self.enter("add_name_tree_stated");
        self.add_tree(Self::put_stated, |names, add| {
            trees::write_name_tree(entries, names, add)
        })
    }

    /// [`DocumentEditor::add_name_tree_stated`] for a tree the document has, with an entry
    /// more, one changed or some gone: two that it has under one name both stay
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
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     page_labels, CosDocument, Dict, DocumentBuilder, DocumentEditor, Object, PdfString,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # for _ in 0..3 {
    /// #     builder.add_page(200.0, 100.0, |_| {});
    /// # }
    /// # let document = Arc::new(CosDocument::open(builder.finish())?);
    /// let mut editor = DocumentEditor::new(document);
    /// // The labels of the pages (12.4.2), by the page that each run of them starts at.
    /// let label = |text: &[u8]| {
    ///     let prefix = Object::String(PdfString::literal(text.to_vec()));
    ///     Object::Dict(Dict::from_entries([(editor.intern(b"P"), prefix)]))
    /// };
    /// let runs = vec![(0, label(b"Cover")), (1, label(b"Plate"))];
    /// let tree = editor.add_number_tree(runs)?;
    /// editor.set_entry("/Root/PageLabels", Object::Ref(tree))?;
    /// assert_eq!(page_labels(&*editor.view()?, 3), ["Cover", "Plate", "Plate"]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// As [`DocumentEditor::add_name_tree`], and with the same guarantee that
    /// a refusal writes nothing.
    pub fn add_number_tree(
        &mut self,
        entries: Vec<(i64, Object)>,
    ) -> Result<ObjRef, TreeWriteError> {
        let _entry = self.enter("add_number_tree");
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
        let _entry = self.enter("add_number_tree_stated");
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
    fn nodes(editor: &DocumentEditor, root: ObjRef) -> usize {
        let (_, dict) = editor.dictionary_at(root).expect("a node");
        let kids = dict.get_array(Name::KIDS).unwrap_or_default().to_vec();
        kids.iter().fold(0, |count, kid| {
            let kid = kid.as_objref().expect("a reference");
            let (_, node) = editor.dictionary_at(kid).expect("a node");
            let ends = editor.ends_of(&node, editor.intern(b"Nums"));
            assert!(ends.is_some(), "a node with nothing in it");
            assert_eq!(editor.limits_of(&node), ends);
            count + 1 + nodes(editor, kid)
        })
    }

    /// What a number tree has under `key`.
    fn find(editor: &DocumentEditor, root: ObjRef, key: i64) -> Option<i64> {
        let key = TreeKey::Number(key);
        let found = editor.tree_values(&Object::Ref(root), &BTreeSet::from([key]));
        found.get(&key).and_then(Object::as_int)
    }

    /// Entries go with nothing said of them by any node, wherever in the tree they were,
    /// one gets the value it is given, and every other stays where a search finds it.
    #[test]
    fn a_tree_is_changed_under_some_of_its_keys() {
        let mut editor = editor();
        // Three levels under the root.
        let count = 64 * 64 + 10;
        let entries: Vec<_> = (0..count).map(|n| (n * 2, Object::Int(n))).collect();
        // The middle of a leaf, both ends of one, and of the whole tree; then all that is
        // left of the last leaf, which was all of the last node above it.
        let (some, last) = ([100, 128, 191, 0, count - 1], 64 * 64..count - 1);
        let one_by_one: Vec<Vec<i64>> = some.into_iter().chain(last).map(|n| vec![n]).collect();
        for together in [vec![one_by_one.concat()], one_by_one] {
            let root = editor.add_number_tree(entries.clone()).expect("a tree");
            let all = nodes(&editor, root);
            assert_eq!(all, 65 + 2);
            for some in &together {
                // One that the tree does not have changes nothing.
                let mut changes: TreeChanges = some
                    .iter()
                    .chain([&-7])
                    .map(|n| (TreeKey::Number(n * 2), None))
                    .collect();
                changes.insert(TreeKey::Number(600), Some(Object::Int(-1)));
                assert_eq!(editor.change_tree(&Object::Ref(root), &changes), None);
            }
            assert_eq!(nodes(&editor, root), all - 2);
            let gone = together.concat();
            for n in 0..count {
                let expected = match n {
                    300 => Some(-1),
                    n => (!gone.contains(&n)).then_some(n),
                };
                assert_eq!(find(&editor, root, n * 2), expected);
                assert_eq!(find(&editor, root, n * 2 + 1), None);
            }
            assert_eq!(
                trees::number_tree_in(&editor, root).len(),
                usize::try_from(count).expect("a count") - gone.len()
            );
        }
    }

    /// Only what is another then is written, and nothing where nothing is.
    #[test]
    fn a_tree_is_written_where_it_changes() {
        let mut editor = editor();
        let entries = (0..64 * 64 + 10).map(|n| (n, Object::Int(n))).collect();
        let root = editor.add_number_tree(entries).expect("a tree");
        let doc = editor.view().expect("it opens");
        for (key, value, count) in [
            // A leaf; with the one above it, whose least is another; and none of them.
            (70, None, 1),
            (70, Some(7), 1),
            (0, None, 2),
            (0, Some(7), 1),
            (-1, None, 0),
        ] {
            let mut editor = DocumentEditor::new(doc.clone());
            let changes = TreeChanges::from([(TreeKey::Number(key), value.map(Object::Int))]);
            assert_eq!(editor.change_tree(&Object::Ref(root), &changes), None);
            assert_eq!(editor.changed_numbers().len(), count, "{key}: {value:?}");
        }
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
            let changes = TreeChanges::from([(TreeKey::Name(key), None)]);
            tree = editor.change_tree(&tree, &changes).expect("changed");
            let dict = tree.as_dict().expect("a dictionary");
            assert_eq!(dict.get_array(names).map(<[Object]>::len), Some(left));
            assert_eq!(editor.change_tree(&tree, &changes), None);
        }
        assert!(!editor.is_dirty());
    }

    /// A tree that is its own kid is gone round once, and one that lists a node over and
    /// over loses it wherever it does.
    #[test]
    fn a_tree_in_a_circle_ends() {
        let mut editor = editor();
        let (one, other, leaf) = (editor.allocate(), editor.allocate(), editor.allocate());
        let numbers = editor.intern(b"Nums");
        let pairs = Object::Array(vec![Object::Int(3), Object::Int(9)]);
        editor.put(leaf, Object::Dict(Dict::from_iter([(numbers, pairs)])));
        for (r, kids) in [(one, [other, leaf, leaf]), (other, [one, leaf, one])] {
            let kids = Object::Array(kids.map(Object::Ref).to_vec());
            let node = Dict::from_iter([(Name::KIDS, kids)]);
            editor.put(r, Object::Dict(node));
        }
        assert_eq!(find(&editor, one, 4), None);
        assert_eq!(find(&editor, one, 3), Some(9));
        let changes = TreeChanges::from([(TreeKey::Number(3), None)]);
        assert_eq!(editor.change_tree(&Object::Ref(one), &changes), None);
        assert_eq!(find(&editor, one, 3), None);
        assert!(editor.dictionary_at(leaf).is_none());
        for (r, left) in [(one, vec![other]), (other, vec![one, one])] {
            let (_, node) = editor.dictionary_at(r).expect("a node");
            let kids = node.get_array(Name::KIDS).expect("its kids").iter();
            assert_eq!(kids.filter_map(Object::as_objref).collect::<Vec<_>>(), left);
        }
    }
}
