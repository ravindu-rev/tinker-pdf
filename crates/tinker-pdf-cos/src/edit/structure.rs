//! The structure tree of a document that is edited (14.7): an object that leaves its page
//! leaves the tree.

use super::trees::TreeKey;
use super::{without, DocumentEditor};
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};
use crate::resolve::Resolve;

/// How many types a `/RoleMap` is followed through (14.8.4).
const MAX_ROLES: usize = 32;

impl DocumentEditor {
    /// Takes `gone`, an annotation that is no more and whose `/StructParent` was `key`,
    /// out of the structure tree: the object reference an element has it by (14.7.4.3),
    /// and what the parent tree says of it (14.7.4.4).
    ///
    /// An `Annot`, a `Link` or a `Form` that had nothing else in it stood for it alone,
    /// and goes too, with what it said of it. An element of any other type is a place of
    /// the document's — a cell of a table, an item of a list — and stays, empty or not.
    ///
    /// Nothing is changed where no element says it has it.
    pub(super) fn leave_structure(&mut self, gone: ObjRef, key: i64) {
        let Some((root, tree)) = self
            .catalog()
            .and_then(|catalog| catalog.get_ref(self.intern(b"StructTreeRoot")))
            .and_then(|root| self.dictionary_at(root))
        else {
            return;
        };
        let (parents, key) = (self.intern(b"ParentTree"), TreeKey::Number(key));
        let Some(entry) = tree
            .get(parents)
            .and_then(|parents| self.tree_entry(parents, key))
        else {
            return;
        };
        let Some((element, dict)) = entry
            .value
            .as_objref()
            .and_then(|element| self.dictionary_at(element))
        else {
            return;
        };
        let kids = self.kids_of(&dict);
        let (its, others): (Vec<Object>, Vec<Object>) = kids
            .into_iter()
            .partition(|kid| self.is_reference_to(kid, gone));
        if its.is_empty() {
            return;
        }
        for reference in its.iter().filter_map(Object::as_objref) {
            self.delete(reference);
        }
        let hollow = others.is_empty() && self.stands_for_objects(&tree, &dict);
        if !(hollow && self.remove_element(root, element, &dict)) {
            self.put_kids(element, &dict, others);
        }
        if let Some(parent_tree) = self.remove_tree_entry(entry, key) {
            self.put_entry(root, parents, parent_tree);
        }
    }

    /// The kids of an element or of the root: what its `/K` is, or what that array has.
    fn kids_of(&self, element: &Dict) -> Vec<Object> {
        let Some(kids) = element.get(self.intern(b"K")) else {
            return Vec::new();
        };
        match Resolve::resolve(self, kids).as_ref() {
            Object::Null => Vec::new(),
            Object::Array(kids) => kids.clone(),
            _ => vec![kids.clone()],
        }
    }

    fn put_kids(&mut self, r: ObjRef, element: &Dict, kids: Vec<Object>) {
        let key = self.intern(b"K");
        let mut element = without(element, key);
        if !kids.is_empty() {
            element.insert(key, Object::Array(kids));
        }
        self.put_stated(r, Object::Dict(element));
    }

    /// Whether `kid` is an object reference to `object`.
    fn is_reference_to(&self, kid: &Object, object: ObjRef) -> bool {
        let kid = Resolve::resolve(self, kid);
        let Some(kid) = kid.as_dict() else {
            return false;
        };
        let kind = Resolve::resolve_key(self, kid, Name::TYPE).as_name();
        let named = kid.get(self.intern(b"Obj"));
        kind == Some(self.intern(b"OBJR"))
            && named.and_then(|named| self.number_of(named)) == Some(object.num)
    }

    /// Whether `element` is of a type that is there for the objects in it, by its own
    /// name or by what the `/RoleMap` of `tree` makes of it (14.8.4.4).
    fn stands_for_objects(&self, tree: &Dict, element: &Dict) -> bool {
        let roles = Resolve::resolve_key(self, tree, self.intern(b"RoleMap"));
        let standing = [&b"Annot"[..], b"Link", b"Form"].map(|name| self.intern(name));
        let role = |key: Name, of: &Dict| Resolve::resolve_key(self, of, key).as_name();
        let mut kind = role(self.intern(b"S"), element);
        for _ in 0..MAX_ROLES {
            let Some(name) = kind else {
                return false;
            };
            if standing.contains(&name) {
                return true;
            }
            kind = roles.as_dict().and_then(|roles| role(name, roles));
        }
        false
    }

    /// Takes the element `r`, which is `dict`, out of the tree whose root is `root`: out
    /// of its parent's kids, and its `/ID` out of the tree's `/IDTree`. False, changing
    /// nothing, where its parent does not have it.
    fn remove_element(&mut self, root: ObjRef, r: ObjRef, dict: &Dict) -> bool {
        let Some((parent, above)) = dict
            .get_ref(self.intern(b"P"))
            .and_then(|parent| self.dictionary_at(parent))
        else {
            return false;
        };
        let kids = self.kids_of(&above);
        let count = kids.len();
        let others = kids.into_iter();
        let others: Vec<Object> = others
            .filter(|kid| self.number_of(kid) != Some(r.num))
            .collect();
        if others.len() == count {
            return false;
        }
        self.put_kids(parent, &above, others);
        self.delete(r);

        let id = Resolve::resolve_key(self, dict, self.intern(b"ID"));
        let ids = self.intern(b"IDTree");
        let tree = self.dictionary_at(root).map(|(_, tree)| tree);
        if let (Some(id), Some(tree)) = (id.as_string(), tree) {
            let key = TreeKey::Name(&id.bytes);
            let entry = tree.get(ids).and_then(|ids| self.tree_entry(ids, key));
            let entry = entry.filter(|entry| entry.value.as_objref() == Some(r));
            if let Some(changed) = entry.and_then(|entry| self.remove_tree_entry(entry, key)) {
                self.put_entry(root, ids, changed);
            }
        }
        true
    }

    /// Writes `value` as the entry `key` of the dictionary `r` is.
    pub(super) fn put_entry(&mut self, r: ObjRef, key: Name, value: Object) {
        if let Some((r, mut dict)) = self.dictionary_at(r) {
            dict.insert(key, value);
            self.put_stated(r, Object::Dict(dict));
        }
    }

    /// Takes the entry `key` out of the dictionary `r` is.
    pub(super) fn drop_entry(&mut self, r: ObjRef, key: Name) {
        if let Some((r, dict)) = self.dictionary_at(r) {
            self.put_stated(r, Object::Dict(without(&dict, key)));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::doc::CosDocument;

    /// A tagged page whose annotations, 10 to 15, are each in an element of the tree: a
    /// link in a `Link` that has its text too, three notes that are all their elements
    /// have, one in a cell, and one whose element is another's.
    const TAGGED: [&str; 17] = [
        "<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 4 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /StructParents 0 \
         /Annots [10 0 R 11 0 R 12 0 R 13 0 R 14 0 R 15 0 R] >>",
        "<< /Type /StructTreeRoot /K 5 0 R /ParentTree << /Nums [0 [6 0 R 6 0 R] 1 6 0 R \
         2 7 0 R 3 8 0 R 4 9 0 R 5 6 0 R 6 16 0 R] >> /RoleMap << /Remark /Aside /Aside /Annot >> \
         /IDTree << /Names [(a) 7 0 R (b) 5 0 R] >> >>",
        "<< /Type /StructElem /S /Document /P 4 0 R /ID (b) \
         /K [6 0 R 7 0 R 8 0 R 9 0 R 16 0 R] >>",
        "<< /Type /StructElem /S /Link /P 5 0 R /K [0 << /Type /OBJR /Obj 10 0 R >> 1] >>",
        "<< /Type /StructElem /S /Annot /P 5 0 R /ID (a) /Alt (By the way) \
         /K << /Type /OBJR /Obj 11 0 R >> >>",
        "<< /Type /StructElem /S /TD /P 5 0 R /K [17 0 R] >>",
        "<< /Type /StructElem /S /Remark /P 5 0 R /K << /Type /OBJR /Obj 13 0 R >> >>",
        "<< /Subtype /Link /StructParent 1 >>",
        "<< /Subtype /Text /StructParent 2 >>",
        "<< /Subtype /Text /StructParent 3 >>",
        "<< /Subtype /Text /StructParent 4 >>",
        "<< /Subtype /Text /StructParent 5 >>",
        "<< /Subtype /Text /StructParent 6 >>",
        // Its parent does not have it as an object of its own.
        "<< /Type /StructElem /S /Annot /P 6 0 R /K << /Type /OBJR /Obj 15 0 R >> >>",
        "<< /Type /OBJR /Obj 12 0 R >>",
    ];

    fn editor() -> DocumentEditor {
        let mut file = String::from("%PDF-1.7\n");
        for (i, object) in TAGGED.iter().enumerate() {
            file.push_str(&format!("{} 0 obj\n{object}\nendobj\n", i + 1));
        }
        file.push_str("trailer\n<< /Size 18 /Root 1 0 R >>\n%%EOF\n");
        DocumentEditor::new(Arc::new(
            CosDocument::open(file.into_bytes()).expect("it opens"),
        ))
    }

    fn r(num: u32) -> ObjRef {
        ObjRef::new(num, 0)
    }

    /// The tree in short: every element that is there, with its kids — the number of an
    /// element or of a sequence, and that of an object in brackets — then the keys of the
    /// parent tree, then those of the `/IDTree`.
    fn tree(editor: &DocumentEditor) -> String {
        let mut said = Vec::new();
        for num in [5, 6, 7, 8, 9, 16] {
            let Some((_, element)) = editor.dictionary_at(r(num)) else {
                continue;
            };
            let kids = editor.kids_of(&element);
            let kids = kids.iter().map(|kid| match kid {
                Object::Ref(r) => r.num.to_string(),
                Object::Int(mcid) => format!("#{mcid}"),
                other => {
                    let named = other
                        .as_dict()
                        .and_then(|d| d.get_ref(editor.intern(b"Obj")));
                    format!("({})", named.map_or(0, |r| r.num))
                }
            });
            said.push(format!("{num}: {}", kids.collect::<Vec<_>>().join(" ")));
        }
        let (_, root) = editor.dictionary_at(r(4)).expect("the root");
        for (tree, leaf) in [(&b"ParentTree"[..], &b"Nums"[..]), (b"IDTree", b"Names")] {
            let tree = root.get_dict(editor.intern(tree)).expect("a tree");
            let pairs = tree.get_array(editor.intern(leaf)).expect("a leaf");
            let keys = pairs.chunks(2).map(|pair| match &pair[0] {
                Object::Int(key) => key.to_string(),
                Object::String(key) => String::from_utf8_lossy(&key.bytes).into_owned(),
                other => format!("{other:?}"),
            });
            said.push(keys.collect::<Vec<_>>().join(" "));
        }
        said.join("; ")
    }

    /// An annotation leaves the element that had it and the parent tree; an element that
    /// stood for it alone goes with it, by its own type or by its role, and one that is a
    /// place in the document stays.
    #[test]
    fn an_annotation_leaves_the_tree() {
        let whole = "5: 6 7 8 9 16; 6: #0 (10) #1; 7: (11); 8: 17; 9: (13); 16: (15); \
                     0 1 2 3 4 5 6; a b";
        assert_eq!(tree(&editor()), whole);
        for (gone, left) in [
            (
                10,
                "5: 6 7 8 9 16; 6: #0 #1; 7: (11); 8: 17; 9: (13); 16: (15); 0 2 3 4 5 6; a b",
            ),
            (
                11,
                "5: 6 8 9 16; 6: #0 (10) #1; 8: 17; 9: (13); 16: (15); 0 1 3 4 5 6; b",
            ),
            (
                12,
                "5: 6 7 8 9 16; 6: #0 (10) #1; 7: (11); 8: ; 9: (13); 16: (15); 0 1 2 4 5 6; a b",
            ),
            (
                13,
                "5: 6 7 8 16; 6: #0 (10) #1; 7: (11); 8: 17; 16: (15); 0 1 2 3 5 6; a b",
            ),
            // The element its key names does not have it.
            (14, whole),
            // Nor its parent that one, which is left with nothing in it.
            (
                15,
                "5: 6 7 8 9 16; 6: #0 (10) #1; 7: (11); 8: 17; 9: (13); 16: ; 0 1 2 3 4 5; a b",
            ),
        ] {
            let mut editor = editor();
            assert_eq!(editor.remove_annotation(r(gone)), Some(vec![r(gone)]));
            assert_eq!(tree(&editor), left, "without {gone}");
            assert_eq!(editor.dictionary_at(r(17)).is_some(), gone != 12);
        }
    }

    /// All of them, one after the other.
    #[test]
    fn a_tree_is_left_with_what_is_not_an_annotation() {
        let mut editor = editor();
        for gone in 10..16 {
            assert!(editor.remove_annotation(r(gone)).is_some());
        }
        assert_eq!(tree(&editor), "5: 6 8 16; 6: #0 #1; 8: ; 16: ; 0 5; b");
    }
}
