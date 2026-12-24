//! The keys of a document's name trees said otherwise (7.9.6): the names of its
//! destinations, of its files and of its scripts, and the identifiers of its structure.

use super::DocumentEditor;
use crate::name::Name;
use crate::object::{ObjRef, Object};
use crate::resolve::Resolve;
use crate::trees;

/// What a key of a tree is called from now on, given what that tree is for and the key: none
/// for one that stays what it is.
type Renaming<'a> = dyn FnMut(&[u8], &[u8]) -> Option<Vec<u8>> + 'a;

impl DocumentEditor {
    /// Has every key of the name trees that the catalog's `/Names` has (7.7.4), and of the
    /// structure tree's `/IDTree` (14.7.2), be what `renamed` says of it, given what the
    /// tree is for and the key; the ones it says nothing of stay what they are. A tree that
    /// has another key is written anew, in the order of the keys as they are now (7.9.6),
    /// and what is not read of one, which goes on past where a reader stops, is not in the
    /// new one. Returns how many keys changed.
    ///
    /// What names an entry by its key elsewhere is the caller's to change along with it.
    ///
    /// Plumbing, hidden as [`DocumentEditor::record_copy`] is and for its reason: a
    /// redaction has a key say no more what went.
    #[doc(hidden)]
    pub fn rename_keys(&mut self, renamed: &mut Renaming<'_>) -> usize {
        let _entry = self.enter("rename_keys");
        let mut count = 0;
        let (mut names, holder) = self.names_dictionary();
        let of_names: Vec<(Name, Object)> = names.iter().cloned().collect();
        let mut old = Vec::new();
        for (key, tree) in of_names {
            if let Some((root, changed)) = self.tree_renamed((key, &tree), renamed) {
                names.insert(key, Object::Ref(root));
                old.push(tree);
                count += changed;
            }
        }
        if !old.is_empty() {
            match holder {
                Some(holder) => self.put_stated(holder, Object::Dict(names)),
                None => {
                    let key = self.intern(b"Names");
                    self.update_catalog(|catalog| {
                        catalog.insert(key, Object::Dict(names));
                    });
                }
            }
        }
        let ids = self.intern(b"IDTree");
        if let Some((root, tree)) = self.structure_root() {
            let its = tree.get(ids).cloned();
            let its = its.and_then(|its| Some((self.tree_renamed((ids, &its), renamed)?, its)));
            if let Some(((new, changed), its)) = its {
                self.put_entry(root, ids, Object::Ref(new));
                old.push(its);
                count += changed;
            }
        }
        for tree in old {
            self.retire(&tree, &[Name::KIDS]);
        }
        count
    }

    /// The root of a tree that is `tree`, which `key` has, with its keys as `renamed` says
    /// them, and how many are others. `None` where none is.
    fn tree_renamed(
        &mut self,
        (key, tree): (Name, &Object),
        renamed: &mut Renaming<'_>,
    ) -> Option<(ObjRef, usize)> {
        let of = Resolve::name_bytes(self, key)?;
        let mut changed = 0;
        let mut entries = trees::name_tree_of(self, tree);
        for (key, _) in &mut entries {
            if let Some(new) = renamed(&of, key) {
                *key = new;
                changed += 1;
            }
        }
        if changed == 0 {
            return None;
        }
        let root = self.rewrite_name_tree(entries).ok()?;
        Some((root, changed))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::doc::CosDocument;
    use crate::write::WriteOptions;
    use crate::written_support::rewritten;

    /// The keys of each name tree are what the caller says of them, which is told what the
    /// tree is for, and stand in their order again with what each of them had. The nodes of a
    /// tree that is written anew are gone, and one that keeps its keys is the one it was.
    #[test]
    fn the_keys_of_every_name_tree_can_be_others() {
        const OBJECTS: [&str; 9] = [
            "<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 8 0 R \
             /Names << /Dests 4 0 R /JavaScript << /Names [(z) 7 0 R] >> >> >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] /Resources << >> >>",
            "<< /Kids [5 0 R 6 0 R] >>",
            "<< /Limits [(a) (d)] /Names [(a) [3 0 R /FitH 1] (d) [3 0 R /FitH 2]] >>",
            "<< /Limits [(m) (z)] /Names [(m) [3 0 R /FitH 3] (z) [3 0 R /FitH 4]] >>",
            "<< /S /JavaScript /JS (one) >>",
            "<< /Type /StructTreeRoot /K 9 0 R /IDTree << /Names [(z) 9 0 R] >> >>",
            "<< /Type /StructElem /S /P /P 8 0 R /ID (z) >>",
        ];
        let objects = OBJECTS.iter().zip(1..);
        let objects = objects.map(|(object, number)| format!("{number} 0 obj {object}\nendobj\n"));
        let file = format!(
            "%PDF-1.7\n{}trailer << /Size 10 /Root 1 0 R >>\n",
            objects.collect::<String>()
        );
        let document = CosDocument::open(file.into_bytes()).expect("it opens");
        let mut editor = DocumentEditor::new(Arc::new(document));

        let mut asked = Vec::new();
        let none = editor.rename_keys(&mut |tree, key| {
            asked.push([tree, b": ", key].concat());
            None
        });
        assert_eq!((none, editor.is_dirty()), (0, false));
        let asked: Vec<&[u8]> = asked.iter().map(Vec::as_slice).collect();
        let every: [&[u8]; 6] = [
            b"Dests: a",
            b"Dests: d",
            b"Dests: m",
            b"Dests: z",
            b"JavaScript: z",
            b"IDTree: z",
        ];
        assert_eq!(asked, every);

        let count = editor.rename_keys(&mut |tree, key| match (tree, key) {
            (b"Dests", b"z") => Some(b"c".to_vec()),
            (b"Dests", b"a") => Some(b"n".to_vec()),
            (b"IDTree", b"z") => Some(b"y".to_vec()),
            _ => None,
        });
        assert_eq!(count, 3);
        let bytes = editor.save(&WriteOptions::default());
        let made = rewritten("other keys", editor.doc.bytes(), &bytes);

        let entry = |of: &Object, key: &[u8]| {
            let of = made.resolve(of);
            let of = of.as_dict().expect("a dictionary");
            of.get(made.intern(key)).cloned().expect("the entry")
        };
        let catalog = Object::Dict(made.catalog().expect("a catalog").as_ref().clone());
        let names = entry(&catalog, b"Names");
        let places = trees::name_tree_of(&made, &entry(&names, b"Dests"));
        let places = places.iter().map(|(key, place)| {
            let place = place.as_array().expect("a place");
            (key.as_slice(), place[2].as_int().expect("a height"))
        });
        let expected: [(&[u8], i64); 4] = [(b"c", 4), (b"d", 2), (b"m", 3), (b"n", 1)];
        assert_eq!(places.collect::<Vec<_>>(), expected);
        let scripts = trees::name_tree_of(&made, &entry(&names, b"JavaScript"));
        assert_eq!(scripts.len(), 1);
        assert_eq!(scripts[0].0, b"z");
        let root = entry(&catalog, b"StructTreeRoot");
        let ids = trees::name_tree_of(&made, &entry(&root, b"IDTree"));
        assert_eq!(ids.len(), 1);
        assert_eq!(ids[0].0, b"y");
        for node in [4, 5, 6] {
            let node = made.get(ObjRef::new(node, 0)).expect("it is read");
            assert!(node.is_null(), "{node:?}");
        }
    }
}
