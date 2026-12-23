//! The structure tree of a document that is edited (14.7): an object that leaves its page
//! leaves the tree.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use super::trees::{TreeChanges, TreeKey};
use super::{without, DocumentEditor};
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};
use crate::resolve::Resolve;

/// How many types a `/RoleMap` is followed through (14.8.4).
const MAX_ROLES: usize = 32;

/// An element of the structure tree, or its root, as annotations leave the tree.
struct Node {
    dict: Dict,
    /// What its `/K` has.
    kids: Vec<Object>,
    is_changed: bool,
}

/// Where references lead, each followed once.
#[derive(Default)]
struct Known {
    /// The object that the reference to each number ends at.
    ends: HashMap<u32, Option<ObjRef>>,
    /// The number of the object that each number is an object reference to.
    named: HashMap<u32, Option<u32>>,
}

impl Known {
    /// The object that `object` refers to, where it does.
    fn end(&mut self, editor: &DocumentEditor, object: &Object) -> Option<ObjRef> {
        let r = object.as_objref()?;
        let end = || editor.object_behind(r).map(|(end, _)| end);
        *self.ends.entry(r.num).or_insert_with(end)
    }

    /// The number of the object that `kid` is an object reference to (14.7.4.3), where it
    /// is one.
    fn named(&mut self, editor: &DocumentEditor, kid: &Object) -> Option<u32> {
        let own = kid.as_objref().map(|r| r.num);
        if let Some(known) = own.and_then(|own| self.named.get(&own)) {
            return *known;
        }
        let held = Resolve::resolve(editor, kid);
        let is_one = |kid: &&Dict| {
            let kind = Resolve::resolve_key(editor, kid, Name::TYPE).as_name();
            kind == Some(editor.intern(b"OBJR"))
        };
        let kid = held.as_dict().filter(is_one);
        let named = kid.and_then(|kid| self.end(editor, kid.get(editor.intern(b"Obj"))?));
        let named = named.map(|r| r.num);
        self.named.extend(own.map(|own| (own, named)));
        named
    }
}

impl DocumentEditor {
    /// Takes annotations that are no more out of the structure tree, `gone` having each
    /// with what its `/StructParent` was: the object references that elements have them by
    /// (14.7.4.3), and what the parent tree says of them (14.7.4.4). However many they
    /// are, an element and a node of a tree are written once.
    ///
    /// An `Annot`, a `Link` or a `Form` that is left with nothing in it stood for them
    /// alone, and goes too, with what it said of them. An element of any other type is a
    /// place of the document's — a cell of a table, an item of a list — and stays, empty
    /// or not.
    ///
    /// Nothing is changed for one that no element says it has.
    pub(super) fn leave_structure(&mut self, gone: &[(ObjRef, i64)]) {
        let parents = self.intern(b"ParentTree");
        let root = self
            .catalog()
            .and_then(|catalog| catalog.get_ref(self.intern(b"StructTreeRoot")))
            .and_then(|root| self.dictionary_at(root));
        let Some((root, tree)) = root.filter(|_| !gone.is_empty()) else {
            return;
        };
        let Some(parent_tree) = tree.get(parents) else {
            return;
        };
        let keys = gone.iter().map(|(_, key)| TreeKey::Number(*key)).collect();
        let values = self.tree_values(parent_tree, &keys);

        let mut known = Known::default();
        let elements = values.values();
        let elements: BTreeSet<ObjRef> = elements
            .filter_map(|element| known.end(self, element))
            .collect();
        let gone: HashMap<u32, i64> = gone.iter().map(|(gone, key)| (gone.num, *key)).collect();
        let mut nodes: BTreeMap<ObjRef, Node> = BTreeMap::new();
        let mut changes = TreeChanges::new();
        let mut hollow = Vec::new();
        for element in elements {
            let Some(mut node) = self.node_at(element) else {
                continue;
            };
            let mut references = Vec::new();
            node.kids.retain(|kid| {
                let key = known.named(self, kid).and_then(|named| gone.get(&named));
                if let Some(key) = key {
                    changes.insert(TreeKey::Number(*key), None);
                    references.extend(kid.as_objref());
                    node.is_changed = true;
                }
                key.is_none()
            });
            for reference in references {
                self.delete(reference);
            }
            if node.is_changed && self.is_hollow(&tree, &node) {
                hollow.push(element);
            }
            nodes.insert(element, node);
        }
        if changes.is_empty() {
            return;
        }
        let removed = self.remove_elements(&tree, &mut nodes, hollow, &mut known);
        let mut ids = Vec::new();
        for (r, node) in nodes {
            if removed.contains(&r.num) {
                self.delete(r);
                let id = Resolve::resolve_key(self, &node.dict, self.intern(b"ID"));
                ids.extend(id.as_string().map(|id| id.bytes.to_vec()));
            } else if node.is_changed {
                self.put_kids(r, &node.dict, node.kids);
            }
        }

        if let Some(tree) = tree.get(self.intern(b"IDTree")).filter(|_| !ids.is_empty()) {
            let keys = ids.iter().map(|id| TreeKey::Name(id)).collect();
            let values = self.tree_values(tree, &keys);
            let its = values.into_iter().filter(|(_, element)| {
                let element = element.as_objref();
                element.is_some_and(|element| removed.contains(&element.num))
            });
            let changes = its.map(|(key, _)| (key, None)).collect();
            if let Some(tree) = self.change_tree(tree, &changes) {
                self.put_entry(root, self.intern(b"IDTree"), tree);
            }
        }
        if let Some(parent_tree) = self.change_tree(parent_tree, &changes) {
            self.put_entry(root, parents, parent_tree);
        }
    }

    /// The element or the root that `r` is.
    fn node_at(&self, r: ObjRef) -> Option<Node> {
        let (_, dict) = self.dictionary_at(r)?;
        Some(Node {
            kids: self.kids_of(&dict),
            dict,
            is_changed: false,
        })
    }

    /// Whether `node` has nothing in it and is of a type that is there for objects.
    fn is_hollow(&self, tree: &Dict, node: &Node) -> bool {
        node.kids.is_empty() && self.stands_for_objects(tree, &node.dict)
    }

    /// Takes the elements `hollow`, which are among `nodes`, out of their parents' kids,
    /// and those of the parents that are then hollow out of theirs. Returns the numbers of
    /// all that are out: one stays that its parent does not have.
    fn remove_elements(
        &self,
        tree: &Dict,
        nodes: &mut BTreeMap<ObjRef, Node>,
        mut hollow: Vec<ObjRef>,
        known: &mut Known,
    ) -> HashSet<u32> {
        let above = self.intern(b"P");
        let mut removed = HashSet::new();
        while !hollow.is_empty() {
            // The parents once each, for all of theirs.
            let mut leaving: BTreeMap<ObjRef, HashSet<u32>> = BTreeMap::new();
            for element in hollow.drain(..) {
                let parent = nodes.get(&element).and_then(|node| node.dict.get(above));
                if let Some(parent) = parent.and_then(|parent| known.end(self, parent)) {
                    leaving.entry(parent).or_default().insert(element.num);
                }
            }
            for (parent, its) in leaving {
                let read = nodes.remove(&parent).or_else(|| self.node_at(parent));
                let Some(mut node) = read else {
                    continue;
                };
                let before = node.kids.len();
                node.kids.retain(|kid| {
                    let element = known.end(self, kid).map(|element| element.num);
                    let element = element.filter(|element| its.contains(element));
                    removed.extend(element);
                    element.is_none()
                });
                if node.kids.len() < before {
                    node.is_changed = true;
                    if self.is_hollow(tree, &node) {
                        hollow.push(parent);
                    }
                }
                nodes.insert(parent, node);
            }
        }
        removed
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
        of(&TAGGED)
    }

    /// An editor of the document that has `objects`, the catalog first.
    fn of(objects: &[&str]) -> DocumentEditor {
        let mut file = String::from("%PDF-1.7\n");
        for (i, object) in objects.iter().enumerate() {
            file.push_str(&format!("{} 0 obj\n{object}\nendobj\n", i + 1));
        }
        let size = objects.len() + 1;
        file.push_str(&format!("trailer\n<< /Size {size} /Root 1 0 R >>\n%%EOF\n"));
        let doc = CosDocument::open(file.into_bytes()).expect("it opens");
        DocumentEditor::new(Arc::new(doc))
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

    /// All of them, one after the other and at once.
    #[test]
    fn a_tree_is_left_with_what_is_not_an_annotation() {
        let left = "5: 6 8 16; 6: #0 #1; 8: ; 16: ; 0 5; b";
        let mut one_by_one = editor();
        for gone in 10..16 {
            assert!(one_by_one.remove_annotation(r(gone)).is_some());
        }
        assert_eq!(tree(&one_by_one), left);
        let mut at_once = editor();
        let all = BTreeMap::from([(0, (0..6).collect())]);
        assert_eq!(at_once.remove_annotations(&all), Some(all));
        assert_eq!(tree(&at_once), left);
    }

    /// An element that stood for objects goes with the last that is in it, be that an
    /// annotation or another such element, up to one that is a place in the document;
    /// and elements that go round are gone round once.
    #[test]
    fn an_element_goes_with_the_last_that_was_in_it() {
        let tagged = |k: &str, elements: [&'static str; 4]| {
            let page = "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] \
                        /Annots [9 0 R 10 0 R] >>";
            let root = format!(
                "<< /Type /StructTreeRoot /K {k} /ParentTree << /Nums [1 7 0 R 2 8 0 R] >> \
                 /IDTree << /Names [] >> >>"
            );
            let mut objects: Vec<&str> = TAGGED[..2].to_vec();
            objects.extend([page, root.as_str()]);
            objects.extend(elements);
            objects.extend([
                "<< /Subtype /Text /StructParent 1 >>",
                "<< /Subtype /Text /StructParent 2 >>",
            ]);
            of(&objects)
        };
        let (one, other) = (
            "<< /S /Annot /P 6 0 R /K << /Type /OBJR /Obj 9 0 R >> >>",
            "<< /S /Annot /P 6 0 R /K [<< /Type /OBJR /Obj 10 0 R >>] >>",
        );
        let nested = |tr: &'static str| {
            (
                "[5 0 R]",
                [tr, "<< /S /Link /P 5 0 R /K [7 0 R 8 0 R] >>", one, other],
            )
        };
        for ((k, elements), gone, left) in [
            (
                nested("<< /S /TR /P 4 0 R /K 6 0 R >>"),
                1,
                "5: 6; 6: 8; 8: (10); 2; ",
            ),
            (nested("<< /S /TR /P 4 0 R /K 6 0 R >>"), 2, "5: ; ; "),
            // Every one of them is there for objects.
            (nested("<< /S /Form /P 4 0 R /K 6 0 R >>"), 2, "; "),
            // Two that have each other are never left with nothing.
            (
                (
                    "[7 0 R]",
                    [
                        "<< /S /P /P 4 0 R >>",
                        "<< /S /P /P 4 0 R >>",
                        "<< /S /Annot /P 8 0 R /K [8 0 R << /Type /OBJR /Obj 9 0 R >>] >>",
                        "<< /S /Annot /P 7 0 R /K [7 0 R << /Type /OBJR /Obj 10 0 R >>] >>",
                    ],
                ),
                2,
                "5: ; 6: ; 7: 8; 8: 7; ; ",
            ),
        ] {
            let mut editor = tagged(k, elements);
            let all = BTreeMap::from([(0, (0..gone).collect())]);
            assert_eq!(editor.remove_annotations(&all), Some(all));
            assert_eq!(tree(&editor), left, "{elements:?} without {gone}");
        }
    }
}
