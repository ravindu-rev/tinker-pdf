//! The structure tree of a document that is edited (14.7): an object that leaves its page
//! leaves the tree, and what is drawn in its place is in its place there too.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use super::trees::{TreeChanges, TreeKey};
use super::{without, DocumentEditor};
use crate::appearance::{corners, normal_form};
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};
use crate::pages::Rect;
use crate::resolve::Resolve;
use crate::text_string::encode_text_string;

/// How many types a `/RoleMap` is followed through (14.8.4).
const MAX_ROLES: usize = 32;

/// How many items an element's `/A` has at most for it to be given one more: they are
/// written again for every element that has them.
const MOST_ATTRIBUTES: usize = 256;

/// An annotation that is no more.
pub(super) struct Gone {
    pub(super) annotation: ObjRef,
    /// What its `/StructParent` was.
    key: i64,
    now: Now,
    /// The form it looked like and that one's `/StructParents`, where it has that: some
    /// of the marked content in it may be in an element by itself.
    form: Option<(ObjRef, i64)>,
}

/// What the content of its page has in the place of such an annotation.
pub(super) enum Now {
    Nothing,
    /// A drawing: what the annotation said in words, and the rectangle it is in.
    Drawing(String, Option<Rect>),
    Text,
    /// What a field of a form showed, or nothing where that was a box without a tick, and
    /// the attributes that say what it was (14.8.5.6).
    Field(Dict),
}

/// The elements of the structure tree that have some annotations, as those leave them.
#[derive(Default)]
pub(super) struct Elements {
    /// The tree's root.
    root: Option<(ObjRef, Dict)>,
    nodes: BTreeMap<ObjRef, Node>,
    /// The element of each annotation, by that one's number, and its key in the parent
    /// tree.
    of: HashMap<u32, (ObjRef, i64)>,
    /// What is in the place of each, in its element.
    drawn: HashMap<u32, Vec<Object>>,
    /// Those of whose form some marked content is in an element by itself, and that form
    /// with its key, where the parent tree has a list under that.
    own: HashMap<u32, (ObjRef, Option<i64>)>,
    /// The form that each is painted by.
    painted: HashMap<u32, ObjRef>,
    /// What becomes of the entries of the parent tree.
    keys: TreeChanges<'static>,
    known: Known,
}

/// An element, or the root.
struct Node {
    dict: Dict,
    /// What its `/K` has.
    kids: Vec<Object>,
    /// Which of those do not stay as they are.
    leaving: BTreeMap<usize, Leaving>,
    role: Option<Role>,
    /// The attributes that it is given of a field of a form, which it stays for with
    /// nothing in it too.
    field: Option<Dict>,
    is_changed: bool,
}

/// What a kid of an element is, by the number of the annotation it is of.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Leaving {
    /// The object reference to it (14.7.4.3).
    Reference(u32),
    /// One more reference to it, in that element or in another.
    Again,
    /// Marked content of the form it looked like (14.7.4.2).
    Sequence(u32),
}

/// The types whose elements are there for the objects in them (14.8.4.4, 14.8.4.5).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Annot,
    Link,
    Form,
}

/// Text strings that a number of dictionaries say, each an object by itself, by the object
/// and the entry it was said in.
#[derive(Default)]
pub(super) struct Words(HashMap<(u32, Name), Object>);

/// Where references lead, each followed once.
#[derive(Default)]
struct Known {
    /// The object that the reference to each number ends at.
    ends: HashMap<u32, Option<ObjRef>>,
    /// The object that each number is an object reference to.
    named: HashMap<u32, Option<ObjRef>>,
}

impl Known {
    /// The object that `object` refers to, where it does.
    fn end(&mut self, editor: &DocumentEditor, object: &Object) -> Option<ObjRef> {
        let r = object.as_objref()?;
        let end = || editor.object_behind(r).map(|(end, _)| end);
        *self.ends.entry(r.num).or_insert_with(end)
    }

    /// The object that `kid` is an object reference to (14.7.4.3), where it is one.
    fn named(&mut self, editor: &DocumentEditor, kid: &Object) -> Option<ObjRef> {
        let own = kid.as_objref().map(|r| r.num);
        if let Some(known) = own.and_then(|own| self.named.get(&own)) {
            return *known;
        }
        let held = Resolve::resolve(editor, kid);
        let kid = held.as_dict().filter(|kid| editor.is_of_type(kid, b"OBJR"));
        let named = kid.and_then(|kid| self.end(editor, kid.get(editor.intern(b"Obj"))?));
        self.named.extend(own.map(|own| (own, named)));
        named
    }
}

impl Node {
    /// Whether it has nothing in it that it was there for.
    fn is_hollow(&self) -> bool {
        self.kids.is_empty() && self.role.is_some() && self.field.is_none()
    }
}

impl Elements {
    /// Whether the document has a structure tree.
    pub(super) fn are_there(&self) -> bool {
        self.root.is_some()
    }

    /// The type of the element that has `annotation`, by which the content in its place is
    /// marked (14.7.4.2). `None` where none has it, and where marked content of its own is
    /// in one, since no such content is in other such content.
    pub(super) fn type_of(&self, editor: &DocumentEditor, annotation: ObjRef) -> Option<Vec<u8>> {
        if self.own.contains_key(&annotation.num) {
            return None;
        }
        let (element, _) = self.of.get(&annotation.num)?;
        let dict = &self.nodes.get(element)?.dict;
        let kind = Resolve::resolve_key(editor, dict, editor.intern(b"S")).as_name()?;
        Some(editor.doc.name_bytes(kind)?.to_vec())
    }

    /// The key that the parent tree has `annotation` under, for a form to have in its
    /// place, where none has.
    pub(super) fn key_of(&self, annotation: ObjRef) -> Option<i64> {
        let (_, key) = self.of.get(&annotation.num)?;
        let is_free = self.keys.get(&TreeKey::Number(*key)) == Some(&None);
        is_free.then_some(*key)
    }

    /// Has the elements of `annotations` have what is in their place: the marked content
    /// that the form `form` has on `page`, numbered as they are given. The parent tree has
    /// the elements in that order under `key`, the form's `/StructParents` (14.7.4.4).
    pub(super) fn draw(
        &mut self,
        editor: &DocumentEditor,
        annotations: &[ObjRef],
        (page, form): (ObjRef, ObjRef),
        key: i64,
    ) {
        let mut elements = Vec::with_capacity(annotations.len());
        for (annotation, mcid) in annotations.iter().zip(0..) {
            let element = self.of.get(&annotation.num);
            elements.push(element.map_or(Object::Null, |(element, _)| Object::Ref(*element)));
            let content = Dict::from_iter([
                (Name::TYPE, Object::Name(editor.intern(b"MCR"))),
                (editor.intern(b"Pg"), Object::Ref(page)),
                (editor.intern(b"Stm"), Object::Ref(form)),
                (editor.intern(b"MCID"), Object::Int(mcid)),
            ]);
            let drawn = self.drawn.entry(annotation.num).or_default();
            drawn.push(Object::Dict(content));
        }
        let elements = Object::Array(elements);
        self.keys.insert(TreeKey::Number(key), Some(elements));
    }

    /// Says which form `annotation` is painted by.
    pub(super) fn paint(&mut self, annotation: ObjRef, form: ObjRef) {
        self.painted.insert(annotation.num, form);
    }
}

impl DocumentEditor {
    /// `annotation`, which is `dict`, as one that is no more and that `now` is in the
    /// place of. `None` for one that no element can have, having no `/StructParent`.
    pub(super) fn as_gone(&self, annotation: ObjRef, dict: &Dict, now: Now) -> Option<Gone> {
        let number = |dict: &Dict, key: &[u8]| {
            let number = Resolve::resolve_key(self, dict, self.intern(key));
            number.as_int()
        };
        let form = normal_form(self, dict).and_then(|form| {
            let dict = Resolve::get(self, form).ok()?;
            Some((form, number(dict.as_dict()?, b"StructParents")?))
        });
        Some(Gone {
            annotation,
            key: number(dict, b"StructParent")?,
            now,
            form,
        })
    }

    /// The elements that have the annotations `gone`, by the parent tree (14.7.4.4) and
    /// by what is in them, each made what it is without them:
    ///
    /// - A `Form` that a field was in says what that was (14.8.5.6), and stays with nothing
    ///   in it too.
    /// - An `Annot` with no annotation left is a `Figure` where drawings are all it has
    ///   now, described by what the annotations said where it is not already, and else a
    ///   `Span`.
    ///
    /// Any other is of the type it was. However many there are of them, each is read once.
    pub(super) fn elements_of(&self, gone: &[Gone]) -> Elements {
        let mut elements = Elements {
            root: self
                .catalog()
                .and_then(|catalog| catalog.get_ref(self.intern(b"StructTreeRoot")))
                .and_then(|root| self.dictionary_at(root)),
            ..Elements::default()
        };
        let Some((_, tree)) = elements.root.clone().filter(|_| !gone.is_empty()) else {
            return elements;
        };
        let Some(parent_tree) = tree.get(self.intern(b"ParentTree")) else {
            return elements;
        };
        let own = gone.iter().map(|gone| TreeKey::Number(gone.key));
        let of_forms = gone.iter().filter_map(|gone| gone.form);
        let of_forms: BTreeSet<_> = of_forms.map(|(_, key)| TreeKey::Number(key)).collect();
        let keys = own.chain(of_forms.iter().copied()).collect();
        let (mut having, mut lists) = (BTreeSet::new(), HashSet::new());
        // The keys that one element each is under: an annotation's.
        let mut single = BTreeSet::new();
        for (key, value) in self.tree_values(parent_tree, &keys) {
            let end = elements.known.end(self, &value);
            let list = Resolve::resolve(self, &value);
            match list.as_array() {
                // The elements of the marked content of a form, or of a page, whose list
                // no annotation has.
                Some(list) => {
                    let is_new = end.is_none_or(|end| lists.insert(end));
                    let list = list.iter().filter(|_| is_new && of_forms.contains(&key));
                    having.extend(list.filter_map(|one| elements.known.end(self, one)));
                }
                None => {
                    single.insert(key);
                    having.extend(end);
                }
            }
        }

        let forms = gone
            .iter()
            .filter_map(|gone| Some((gone.form?.0.num, gone)));
        let forms: HashMap<u32, &Gone> = forms.collect();
        let gone: HashMap<u32, &Gone> = gone
            .iter()
            .map(|gone| (gone.annotation.num, gone))
            .collect();
        let version = self.text_version();
        for element in having {
            let Some(mut node) = self.node_at(&tree, element) else {
                continue;
            };
            for (at, kid) in node.kids.iter().enumerate() {
                let named = elements.known.named(self, kid);
                if let Some(gone) = named.and_then(|named| gone.get(&named.num)) {
                    let num = gone.annotation.num;
                    let leaving = match elements.of.contains_key(&num) {
                        true => Leaving::Again,
                        false => Leaving::Reference(num),
                    };
                    node.leaving.insert(at, leaving);
                    elements.of.entry(num).or_insert((element, gone.key));
                    let key = TreeKey::Number(gone.key);
                    elements
                        .keys
                        .extend(single.contains(&key).then_some((key, None)));
                } else if let Some((num, (form, key))) =
                    self.own_content(&mut elements.known, kid, (&gone, &forms))
                {
                    let key = Some(key).filter(|key| !single.contains(&TreeKey::Number(*key)));
                    node.leaving.insert(at, Leaving::Sequence(num));
                    elements.own.insert(num, (form, key));
                }
            }
            self.become_of(&mut elements.known, &mut node, &gone, version);
            elements.nodes.insert(element, node);
        }
        elements
    }

    /// The number of the one of `gone` that `kid` is marked content of the form of, by its
    /// `/Stm` and its `/StmOwn` (14.7.4.2), and that form with its key. `forms` has them by
    /// their forms.
    fn own_content(
        &self,
        known: &mut Known,
        kid: &Object,
        (gone, forms): (&HashMap<u32, &Gone>, &HashMap<u32, &Gone>),
    ) -> Option<(u32, (ObjRef, i64))> {
        let (stream, owner) = self.stream_of(known, kid)?;
        let owner = match owner {
            Some(owner) => gone.get(&known.end(self, &owner)?.num)?,
            None => forms.get(&stream.num)?,
        };
        let form = owner.form.filter(|(form, _)| *form == stream)?;
        Some((owner.annotation.num, form))
    }

    /// The stream that `kid` is marked content of, where it says so (14.7.4.2), and what it
    /// says whose that is.
    fn stream_of(&self, known: &mut Known, kid: &Object) -> Option<(ObjRef, Option<Object>)> {
        let held = Resolve::resolve(self, kid);
        let held = held
            .as_dict()
            .filter(|held| self.is_of_type(held, b"MCR"))?;
        let stream = known.end(self, held.get(self.intern(b"Stm"))?)?;
        Some((stream, held.get(self.intern(b"StmOwn")).cloned()))
    }

    /// Makes the element `node` what it is without those of `gone` that are in it
    /// ([`DocumentEditor::elements_of`]), in a document of `version`.
    fn become_of(
        &self,
        known: &mut Known,
        node: &mut Node,
        gone: &HashMap<u32, &Gone>,
        version: (u8, u8),
    ) {
        let references = node.leaving.values().filter_map(|leaving| match leaving {
            Leaving::Reference(num) => gone.get(num),
            Leaving::Again | Leaving::Sequence(_) => None,
        });
        let now: Vec<&Now> = references.map(|gone| &gone.now).collect();
        match node.role {
            Some(Role::Form) => {
                node.field = now.iter().find_map(|now| match now {
                    Now::Field(attributes) => Some(attributes.clone()),
                    _ => None,
                });
            }
            Some(Role::Annot) if now.iter().any(|now| !matches!(now, Now::Nothing)) => {
                let kids = node.kids.iter().enumerate();
                let mut others = kids.filter(|(at, _)| !node.leaving.contains_key(at));
                let is_annotation = |kid: &Object| {
                    let named = known.named(self, kid);
                    named.is_some_and(|named| !self.is_stream(named))
                };
                if others.clone().map(|(_, kid)| kid).any(is_annotation) {
                    return;
                }
                let of_forms = node.leaving.values();
                let mut of_forms = of_forms.filter(|kid| matches!(kid, Leaving::Sequence(_)));
                let drawings = now.iter().filter_map(|now| match now {
                    Now::Drawing(words, within) => Some((words.as_str(), *within)),
                    _ => None,
                });
                let drawings: Vec<(&str, Option<Rect>)> = drawings.collect();
                let is_figure = !drawings.is_empty()
                    && !now
                        .iter()
                        .any(|now| matches!(now, Now::Text | Now::Field(_)))
                    && others.next().is_none()
                    && of_forms.next().is_none();
                // The standard's own namespace is the one a type is in that says none.
                let mut dict = without(&node.dict, self.intern(b"NS"));
                let kind = if is_figure { &b"Figure"[..] } else { b"Span" };
                dict.insert(self.intern(b"S"), Object::Name(self.intern(kind)));
                if is_figure {
                    self.describe(&mut dict, &drawings, version);
                }
                node.dict = dict;
            }
            _ => {}
        }
    }

    /// Has the `Figure` that `element` is say what `drawings` do in words, where it says
    /// nothing in its content's stead (14.9.3, 14.9.4), and where one is that is all of it
    /// (14.8.5.4.3).
    fn describe(&self, element: &mut Dict, drawings: &[(&str, Option<Rect>)], version: (u8, u8)) {
        let [alternate, actual] = [&b"Alt"[..], b"ActualText"].map(|key| self.intern(key));
        let words = drawings.iter().map(|(words, _)| *words);
        let words: Vec<&str> = words.filter(|words| !words.is_empty()).collect();
        let is_said = element.contains_key(alternate) || element.contains_key(actual);
        if !is_said && !words.is_empty() {
            let words = encode_text_string(&words.join("\n"), version);
            element.insert(alternate, Object::String(words));
        }
        if let [(_, Some(within))] = drawings {
            let [owner, bbox] = [&b"O"[..], b"BBox"].map(|key| self.intern(key));
            let layout = self.intern(b"Layout");
            let given = Dict::from_iter([(owner, Object::Name(layout)), (bbox, corners(*within))]);
            let Some(attributes) = self.attributes_of(element) else {
                return;
            };
            let mut own = attributes.iter().filter_map(|(object, _)| object.as_dict());
            if !own.any(|own| self.is_owned_by(own, layout) && own.contains_key(bbox)) {
                let attributes = attributes.into_iter().map(|(_, items)| items);
                self.put_attributes(element, attributes.collect(), given);
            }
        }
    }

    /// Gives `element` the attributes `given` of a field that is content (14.8.5.6), in
    /// the place of any such it has, whose words for it stay where `given` has none.
    fn put_print_field(&mut self, element: &mut Dict, mut given: Dict, words: &mut Words) {
        let (field, said) = (self.intern(b"PrintField"), self.intern(b"Desc"));
        let mut others = Vec::new();
        let Some(attributes) = self.attributes_of(element) else {
            return;
        };
        for (object, items) in attributes {
            let own = object.as_dict().filter(|own| self.is_owned_by(own, field));
            let Some(own) = own else {
                others.push(items);
                continue;
            };
            let own = match items.first().and_then(Object::as_objref) {
                _ if given.contains_key(said) => None,
                Some(object) => self.words_of(object, said, words),
                None => own.get(said).cloned(),
            };
            if let Some(words) = own {
                given.insert(said, words);
            }
        }
        self.put_attributes(element, others, given);
    }

    /// The attribute objects of `element` (14.7.5), each with what its `/A` has for it: the
    /// object, and the number after it, where there is one, of the revision it is of.
    /// `None` for one that has more than any is given.
    fn attributes_of(&self, element: &Dict) -> Option<Vec<(Arc<Object>, Vec<Object>)>> {
        let mut attributes: Vec<(Arc<Object>, Vec<Object>)> = Vec::new();
        let Some(own) = element.get(self.intern(b"A")) else {
            return Some(attributes);
        };
        let held = Resolve::resolve(self, own);
        let held = held.as_array().unwrap_or(std::slice::from_ref(own));
        if held.len() > MOST_ATTRIBUTES {
            return None;
        }
        for item in held {
            let object = Resolve::resolve(self, item);
            match attributes.last_mut() {
                Some((_, items)) if object.as_int().is_some() => items.push(item.clone()),
                _ if object.is_null() => {}
                _ => attributes.push((object, vec![item.clone()])),
            }
        }
        Some(attributes)
    }

    fn is_owned_by(&self, attributes: &Dict, owner: Name) -> bool {
        Resolve::resolve_key(self, attributes, self.intern(b"O")).as_name() == Some(owner)
    }

    /// Has `element` have the attribute objects `others`, and after them `given`, of the
    /// revision the element is of (14.7.5.3).
    fn put_attributes(&self, element: &mut Dict, others: Vec<Vec<Object>>, given: Dict) {
        let mut attributes = others.concat();
        attributes.push(Object::Dict(given));
        let revision = Resolve::resolve_key(self, element, self.intern(b"R")).as_int();
        attributes.extend(revision.map(Object::Int));
        element.insert(self.intern(b"A"), Object::Array(attributes));
    }

    /// What the entry `key` of the object `r` says, a text string, for other dictionaries to
    /// say: an object, which `known` has of one that is asked for again.
    pub(super) fn words_of(&mut self, r: ObjRef, key: Name, known: &mut Words) -> Option<Object> {
        if let Some(words) = known.0.get(&(r.num, key)) {
            return Some(words.clone());
        }
        let (_, held) = self.object_behind(r)?;
        let words = match held.as_dict()?.get(key)? {
            Object::String(words) => {
                let at = self.allocate();
                self.put(at, Object::String(words.clone()));
                Object::Ref(at)
            }
            words => words.clone(),
        };
        known.0.insert((r.num, key), words.clone());
        Some(words)
    }

    /// Has the structure tree have `elements`, whose annotations are no more: each has
    /// what is in their place where the object references to them were, and the parent
    /// tree says of them no more. However many they are, an element and a node of a tree
    /// are written once.
    ///
    /// An `Annot`, a `Link` or a `Form` that is left with nothing in it stood for them
    /// alone, and goes too, with what it said of them. An element of any other type is a
    /// place of the document's — a cell of a table, an item of a list — and stays, empty
    /// or not.
    pub(super) fn leave_structure(&mut self, mut elements: Elements) {
        let Some((root, tree)) = elements.root.take() else {
            return;
        };
        let (mut hollow, mut references) = (Vec::new(), Vec::new());
        let mut words = Words::default();
        for (r, node) in &mut elements.nodes {
            let leaving = std::mem::take(&mut node.leaving);
            if leaving.is_empty() {
                continue;
            }
            node.is_changed = true;
            for (at, kid) in std::mem::take(&mut node.kids).into_iter().enumerate() {
                let now = match leaving.get(&at) {
                    None => {
                        node.kids.push(kid);
                        continue;
                    }
                    Some(Leaving::Reference(num)) => elements.drawn.remove(num),
                    Some(Leaving::Again) => None,
                    Some(Leaving::Sequence(num)) => {
                        let form = elements.painted.get(num);
                        form.map(|form| vec![self.content_of(&kid, *form)])
                    }
                };
                node.kids.extend(now.into_iter().flatten());
                references.extend(kid.as_objref());
            }
            if let Some(attributes) = node.field.clone() {
                self.put_print_field(&mut node.dict, attributes, &mut words);
            }
            if node.is_hollow() {
                hollow.push(*r);
            }
        }
        for reference in references {
            self.delete(reference);
        }
        // The list of a form goes with the last content of it that is in these elements.
        let mut own = std::mem::take(&mut elements.own);
        own.retain(|num, _| !elements.painted.contains_key(num));
        if !own.is_empty() {
            let known = &mut elements.known;
            let kids = elements.nodes.values().flat_map(|node| &node.kids);
            let left: HashSet<ObjRef> = kids
                .filter_map(|kid| self.stream_of(known, kid))
                .map(|(stream, _)| stream)
                .collect();
            let own = own.into_values().filter(|(form, _)| !left.contains(form));
            let keys = own.filter_map(|(_, key)| Some((TreeKey::Number(key?), None)));
            elements.keys.extend(keys);
        }

        let removed = self.remove_elements(&tree, &mut elements, hollow);
        let mut ids = Vec::new();
        for (r, node) in elements.nodes {
            if removed.contains(&r.num) {
                self.delete(r);
                let id = Resolve::resolve_key(self, &node.dict, self.intern(b"ID"));
                ids.extend(id.as_string().map(|id| id.bytes.to_vec()));
            } else if node.is_changed {
                self.put_kids(r, &node.dict, node.kids);
            }
        }
        self.forget_ids((root, &tree), &removed, ids);
        let parents = self.intern(b"ParentTree");
        let changed = tree
            .get(parents)
            .and_then(|parents| self.change_tree(parents, &elements.keys));
        if let Some(parent_tree) = changed {
            self.put_entry(root, parents, parent_tree);
        }
    }

    /// Has the parent tree (14.7.4.4) say that each item of `content` is `element`'s: marked
    /// content by the key of what has it in its stream, `/StructParents`, and its identifier, and
    /// an object by its own key, `/StructParent`. What the tree does not have is not put there.
    #[doc(hidden)]
    pub fn claim_content(&mut self, content: &BTreeSet<(i64, Option<u32>)>, element: ObjRef) {
        let _entry = self.enter("claim_content");
        let Some((root, tree)) = self.structure_root().filter(|_| !content.is_empty()) else {
            return;
        };
        let parents = self.intern(b"ParentTree");
        let Some(parent_tree) = tree.get(parents).cloned() else {
            return;
        };
        let keys = content.iter().map(|(key, _)| TreeKey::Number(*key));
        let mut changes = TreeChanges::new();
        for (key, value) in self.tree_values(&parent_tree, &keys.collect()) {
            let TreeKey::Number(number) = key else {
                continue;
            };
            let held = Resolve::resolve(self, &value);
            let Some(list) = held.as_array() else {
                if content.contains(&(number, None)) {
                    changes.insert(key, Some(Object::Ref(element)));
                }
                continue;
            };
            let mut list = list.to_vec();
            for (_, mcid) in content.range((number, Some(0))..=(number, Some(u32::MAX))) {
                let slot = mcid.and_then(|mcid| list.get_mut(usize::try_from(mcid).ok()?));
                if let Some(slot) = slot {
                    *slot = Object::Ref(element);
                }
            }
            // The list stays where it is.
            match self.object_named(&value) {
                Some(at) => self.put_stated(at, Object::Array(list)),
                None => {
                    changes.insert(key, Some(Object::Array(list)));
                }
            }
        }
        if let Some(tree) = self.change_tree(&parent_tree, &changes) {
            self.put_entry(root, parents, tree);
        }
    }

    /// Has the tree of the elements by their identifiers (14.7.2) have none of `gone` under
    /// `ids`, which are theirs.
    #[doc(hidden)]
    pub fn forget_identifiers(&mut self, gone: &[ObjRef], ids: &HashSet<Vec<u8>>) {
        let _entry = self.enter("forget_identifiers");
        let Some((root, tree)) = self.structure_root() else {
            return;
        };
        let gone = gone.iter().map(|element| element.num).collect();
        self.forget_ids((root, &tree), &gone, ids.iter().cloned().collect());
    }

    /// Has the tree of the elements by their identifiers (14.7.2), one of `tree` whose root is
    /// `root`, have none of `removed` under `ids`, which are theirs.
    pub(super) fn forget_ids(
        &mut self,
        (root, tree): (ObjRef, &Dict),
        removed: &HashSet<u32>,
        ids: Vec<Vec<u8>>,
    ) {
        let key = self.intern(b"IDTree");
        let Some(tree) = tree.get(key).filter(|_| !ids.is_empty()) else {
            return;
        };
        let keys = ids.iter().map(|id| TreeKey::Name(id)).collect();
        let values = self.tree_values(tree, &keys);
        let its = values.into_iter().filter(|(_, element)| {
            let element = element.as_objref();
            element.is_some_and(|element| removed.contains(&element.num))
        });
        let changes = its.map(|(key, _)| (key, None)).collect();
        if let Some(tree) = self.change_tree(tree, &changes) {
            self.put_entry(root, key, tree);
        }
    }

    /// The marked content that `kid` refers to, as what content draws by `form` has it: it
    /// is no annotation's any more.
    fn content_of(&self, kid: &Object, form: ObjRef) -> Object {
        let held = Resolve::resolve(self, kid);
        let held = held.as_dict();
        let said = [Name::TYPE, self.intern(b"Pg"), self.intern(b"MCID")];
        let said = said.into_iter().filter_map(|key| {
            let value = held.and_then(|held| held.get(key))?;
            Some((key, value.clone()))
        });
        let form = (self.intern(b"Stm"), Object::Ref(form));
        Object::Dict(said.chain([form]).collect())
    }

    /// The element of `tree`, or its root, that `r` is.
    fn node_at(&self, tree: &Dict, r: ObjRef) -> Option<Node> {
        let (_, dict) = self.dictionary_at(r)?;
        Some(Node {
            kids: self.kids_of(&dict),
            leaving: BTreeMap::new(),
            role: self.role_of(tree, &dict),
            field: None,
            is_changed: false,
            dict,
        })
    }

    /// Takes the elements `hollow` out of their parents' kids, and those of the parents
    /// that are then hollow out of theirs. Returns the numbers of all that are out: one
    /// stays that its parent does not have.
    fn remove_elements(
        &self,
        tree: &Dict,
        elements: &mut Elements,
        mut hollow: Vec<ObjRef>,
    ) -> HashSet<u32> {
        let above = self.intern(b"P");
        let (nodes, known) = (&mut elements.nodes, &mut elements.known);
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
                let read = nodes.remove(&parent).or_else(|| self.node_at(tree, parent));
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
                    if node.is_hollow() {
                        hollow.push(parent);
                    }
                }
                nodes.insert(parent, node);
            }
        }
        removed
    }

    /// The kids of an element or of the root: what its `/K` is, or what that array has.
    pub(super) fn kids_of(&self, element: &Dict) -> Vec<Object> {
        let Some(kids) = element.get(self.intern(b"K")) else {
            return Vec::new();
        };
        match Resolve::resolve(self, kids).as_ref() {
            Object::Null => Vec::new(),
            Object::Array(kids) => kids.clone(),
            _ => vec![kids.clone()],
        }
    }

    pub(super) fn put_kids(&mut self, r: ObjRef, element: &Dict, kids: Vec<Object>) {
        let key = self.intern(b"K");
        let mut element = without(element, key);
        if !kids.is_empty() {
            element.insert(key, Object::Array(kids));
        }
        self.put_stated(r, Object::Dict(element));
    }

    /// Whether the `/Type` of `dict` is `kind`.
    pub(super) fn is_of_type(&self, dict: &Dict, kind: &[u8]) -> bool {
        let own = Resolve::resolve_key(self, dict, Name::TYPE).as_name();
        own == Some(self.intern(kind))
    }

    /// The type of `element`, where that is one that is there for the objects in it, by its
    /// own name or by what the `/RoleMap` of `tree` makes of it (14.8.4.4).
    fn role_of(&self, tree: &Dict, element: &Dict) -> Option<Role> {
        let roles = Resolve::resolve_key(self, tree, self.intern(b"RoleMap"));
        let standing = [
            (&b"Annot"[..], Role::Annot),
            (b"Link", Role::Link),
            (b"Form", Role::Form),
        ]
        .map(|(name, role)| (self.intern(name), role));
        self.type_among(&roles, element, &standing)
    }

    /// What `types` has for the type of `element`, by its own name or by what `roles`, a
    /// `/RoleMap`, makes of it; `None` where that is none of them.
    pub(super) fn type_among<T: Copy>(
        &self,
        roles: &Object,
        element: &Dict,
        types: &[(Name, T)],
    ) -> Option<T> {
        let kind = |key: Name, of: &Dict| Resolve::resolve_key(self, of, key).as_name();
        let mut name = kind(self.intern(b"S"), element)?;
        for _ in 0..MAX_ROLES {
            if let Some((_, one)) = types.iter().find(|(own, _)| *own == name) {
                return Some(*one);
            }
            name = kind(name, roles.as_dict()?)?;
        }
        None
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
    use crate::edit::{FlattenPolicy, FlattenUsage};
    use crate::write::write_object;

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

    /// A tagged document with the element 6 that has `element` in it and the annotations 9
    /// on, a page each. `@n` stands for an object reference to the object n. The form 7 is
    /// what an annotation looks like that says nothing of that, and 8 is `other`.
    fn marked(element: &str, annotations: &[&str], other: &str) -> DocumentEditor {
        const RECT: &str = "/Rect [10 10 19 19]";
        let mut element = format!("<< /P 5 0 R {element} >>");
        let (mut pages, mut keys) = (String::new(), String::new());
        let count = annotations.len();
        let mut objects = Vec::new();
        for (at, annotation) in annotations.iter().enumerate() {
            let (own, page, key) = (at + 9, at + 9 + count, at + 1);
            let reference = format!("<< /Type /OBJR /Obj {own} 0 R >>");
            element = element.replace(&format!("@{own}"), &reference);
            pages.push_str(&format!("{page} 0 R "));
            keys.push_str(&format!("{key} 6 0 R "));
            let flags = if annotation.contains("/F ") {
                ""
            } else {
                "/F 4"
            };
            let look = "/AP << /N 7 0 R >>";
            let look = if annotation.contains("/AP") { "" } else { look };
            objects.push(format!(
                "<< {annotation} {RECT} {flags} {look} /StructParent {key} >>"
            ));
        }
        for at in 0..count {
            objects.push(format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 99 99] /Annots [{} 0 R] >>",
                at + 9
            ));
        }
        let first = [
            "<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 4 0 R >>".to_owned(),
            format!("<< /Type /Pages /Kids [{pages}] /Count {count} >>"),
            "null".to_owned(),
            format!(
                "<< /Type /StructTreeRoot /K 5 0 R /ParentTree << /Nums [{keys}] >> \
                 /RoleMap << /Remark /Annot >> >>"
            ),
            "<< /S /Document /P 4 0 R /K [6 0 R] >>".to_owned(),
            element,
            "<< /Subtype /Form /BBox [0 0 9 9] /Resources << >> /Length 13 >>\n\
             stream\n0 0 9 9 re f\n\nendstream"
                .to_owned(),
            other.to_owned(),
        ];
        let objects: Vec<String> = first.into_iter().chain(objects).collect();
        of(&objects.iter().map(String::as_str).collect::<Vec<_>>())
    }

    /// `value` as a file would have it.
    fn written(editor: &DocumentEditor, value: &Object) -> String {
        let mut out = Vec::new();
        write_object(&mut out, value, editor.doc.names_table());
        String::from_utf8_lossy(&out).into_owned()
    }

    /// The element `num` in short: what it says but of its parent, and its kids — marked
    /// content of the page, `#n`; that of the form that paints what was flattened, `+n`; of
    /// another form, `form:n`; an object reference, `@object`; an element, its number.
    /// `None` where it is not there.
    fn element(editor: &DocumentEditor, num: u32) -> Option<String> {
        let (_, dict) = editor.dictionary_at(r(num))?;
        let mut said = Vec::new();
        for (key, value) in dict.iter() {
            let name = editor.doc.name_bytes(*key).expect("a name");
            let name = String::from_utf8_lossy(&name).into_owned();
            if !["P", "K"].contains(&name.as_str()) {
                said.push(format!("/{name} {}", written(editor, value)));
            }
        }
        for kid in editor.kids_of(&dict) {
            let held = kid.as_dict();
            let refers = |key: &[u8]| held.and_then(|kid| kid.get_ref(editor.intern(key)));
            let mcid = held.and_then(|kid| kid.get_int(editor.intern(b"MCID")));
            assert_eq!(refers(b"StmOwn"), None, "nothing is an annotation's");
            said.push(match (&kid, refers(b"Obj"), refers(b"Stm"), mcid) {
                (Object::Ref(element), ..) => element.num.to_string(),
                (Object::Int(mcid), ..) => format!("#{mcid}"),
                (_, Some(object), ..) => format!("@{}", object.num),
                (_, _, Some(form), Some(mcid)) if paints(editor, form) => format!("+{mcid}"),
                (_, _, Some(form), Some(mcid)) => format!("{}:{mcid}", form.num),
                (other, ..) => format!("{other:?}"),
            });
        }
        Some(said.join(" "))
    }

    /// Whether `form` is one that paints what was flattened, by the names it has for that.
    fn paints(editor: &DocumentEditor, form: ObjRef) -> bool {
        let content = editor.stream_bytes(form).unwrap_or_default();
        String::from_utf8_lossy(&content).contains("/TpdfFlat")
    }

    /// **What is drawn is in the element that the annotation was in, where that was**, and an
    /// element that was there for its annotations says what it has now: a figure, with the
    /// words of the annotation and its place, or a run of text (14.8.4.4, 14.8.4.5). One of
    /// any other kind is what it was, and one that has nothing goes as it does where an
    /// annotation is removed.
    #[test]
    fn what_is_drawn_is_in_the_place_of_its_annotation() {
        const FRAME: &str = "/Subtype /Square /Contents (A frame)";
        const BLANK: &str = "/Subtype /Stamp /AS /Off /AP << /N << /On 7 0 R >> >>";
        const BOX: &str = "<</O /Layout/BBox [10 10 19 19]>>";
        let figure = |words: &str| format!("/S /Figure{words} /A [{BOX}] +0");
        let many = format!("/S /Annot /A [{}] /K @9", "null ".repeat(257));
        for (own, annotations, expected) in [
            (
                "/S /Annot /K @9",
                &[FRAME][..],
                Some(figure(" /Alt (A frame)")),
            ),
            ("/S /Annot /K [@9]", &["/Subtype /Square"], Some(figure(""))),
            // What it says already stands, and so does where.
            (
                "/S /Annot /Alt (Mine) /K @9",
                &[FRAME],
                Some(figure(" /Alt (Mine)")),
            ),
            (
                "/S /Annot /ActualText (Mine) /K @9",
                &[FRAME],
                Some(figure(" /ActualText (Mine)")),
            ),
            (
                "/S /Annot /A << /O /Layout /BBox [1 2 3 4] >> /K @9",
                &[FRAME],
                Some("/S /Figure /A <</O /Layout/BBox [1 2 3 4]>> /Alt (A frame) +0".into()),
            ),
            (
                "/S /Annot /A [<< /O /Layout /Width 9 >> 1 << /O /List >>] /R 3 /K @9",
                &["/Subtype /Square"],
                Some(format!(
                    "/S /Figure /A [<</O /Layout/Width 9>> 1 <</O /List>> {BOX} 3] /R 3 +0"
                )),
            ),
            // By its role, whichever namespace its own type was in.
            (
                "/S /Remark /NS 8 0 R /K @9",
                &["/Subtype /Square"],
                Some(figure("")),
            ),
            // Two drawings are nowhere in one place.
            (
                "/S /Annot /K [@9 @10]",
                &[FRAME, "/Subtype /Circle /Contents (A ring)"],
                Some("/S /Figure /Alt (A frame\nA ring) +0 +0".into()),
            ),
            // Text is no figure, by itself or beside a drawing.
            (
                "/S /Annot /K @9",
                &["/Subtype /FreeText /Contents (Said)"],
                Some("/S /Span +0".into()),
            ),
            (
                "/S /Annot /K [0 @9 1]",
                &["/Subtype /Highlight /Contents (Look)"],
                Some("/S /Span #0 +0 #1".into()),
            ),
            (
                "/S /Annot /K [5 0 R @9]",
                &["/Subtype /Highlight"],
                Some("/S /Span 5 +0".into()),
            ),
            // An annotation is in it still.
            (
                "/S /Annot /K [@9 @10]",
                &[FRAME, "/Subtype /Text /F 2"],
                Some("/S /Annot +0 @10".into()),
            ),
            ("/S /TD /K @9", &[FRAME], Some("/S /TD +0".into())),
            (
                "/S /Link /K [0 @9]",
                &[FRAME],
                Some("/S /Link #0 +0".into()),
            ),
            (
                "/S /Remark /K [@9 @9 0]",
                &[FRAME],
                Some("/S /Span +0 #0".into()),
            ),
            ("/S /Annot /K @9", &[BLANK], None),
            ("/S /Annot /K [@9 0]", &[BLANK], Some("/S /Annot #0".into())),
            ("/S /TD /K @9", &[BLANK], Some("/S /TD".into())),
            (
                "/S /Annot /K [@9 @10]",
                &[BLANK, "/Subtype /Square"],
                Some(figure("")),
            ),
        ] {
            let mut editor = marked(own, annotations, "null");
            let pages: Vec<u32> = (0..).take(annotations.len()).collect();
            let done = editor.flatten(&pages, FlattenPolicy::default());
            assert!(done.is_some(), "{own}");
            assert_eq!(element(&editor, 6), expected, "{own} {annotations:?}");
        }
        // One of so many attributes is given no more.
        let mut editor = marked(&many, &[FRAME], "null");
        editor
            .flatten(&[0], FlattenPolicy::default())
            .expect("a page");
        let said = element(&editor, 6).expect("the element");
        assert!(!said.contains("BBox") && said.ends_with(" +0"), "{said}");
    }

    /// **A field's element says what the field was** (14.8.5.6) in the place of what it said
    /// of that before, beside its other attributes, and is there for a box without a tick
    /// too.
    #[test]
    fn a_field_s_element_says_what_it_was() {
        const TEXT: &str = "/Subtype /Widget /FT /Tx";
        for (own, annotation, other, expected) in [
            (
                "/S /Form /K @9",
                "/Subtype /Widget /FT /Tx /TU (A name)",
                "null",
                "/S /Form /A [<</O /PrintField/Role /tv/Desc (A name)>>] +0",
            ),
            (
                "/S /Form /R 2 /A [<< /O /Layout /Placement /Block >> 2 \
                 << /O /PrintField /Role /rb /Desc (Old) >> 1] /K [0 @9]",
                TEXT,
                "null",
                "/S /Form /R 2 /A [<</O /Layout/Placement /Block>> 2 \
                 <</O /PrintField/Role /tv/Desc (Old)>> 2] #0 +0",
            ),
            (
                "/S /Form /A 8 0 R /K @9",
                "/Subtype /Widget /FT /Tx /TU (New)",
                "<< /O /PrintField /Role /rb /Desc (Old) >>",
                "/S /Form /A [<</O /PrintField/Role /tv/Desc (New)>>] +0",
            ),
            (
                "/S /Form /K @9",
                "/Subtype /Widget /FT /Btn /AS /Off /AP << /N << /On 7 0 R >> >>",
                "null",
                "/S /Form /A [<</O /PrintField/Role /cb/checked /off>>]",
            ),
            // One that is another annotation's, and an element that is no field's.
            ("/S /Form /K @9", "/Subtype /Square", "null", "/S /Form +0"),
            ("/S /P /K @9", TEXT, "null", "/S /P +0"),
            ("/S /Annot /K @9", TEXT, "null", "/S /Span +0"),
        ] {
            let mut editor = marked(own, &[annotation], other);
            editor
                .flatten(&[0], FlattenPolicy::default())
                .expect("a page");
            assert_eq!(element(&editor, 6).as_deref(), Some(expected), "{own}");
        }
        // What an attribute object that others may have too says is said once.
        let old = "<< /O /PrintField /Desc (Old) >>";
        let mut editor = marked("/S /Form /A 8 0 R /K @9", &[TEXT], old);
        editor
            .flatten(&[0], FlattenPolicy::default())
            .expect("a page");
        let (_, own) = editor.dictionary_at(r(6)).expect("the element");
        let attributes = own.get_array(editor.intern(b"A")).expect("an array");
        let attributes = attributes[0].as_dict().expect("one of a field");
        let words = attributes.get(editor.intern(b"Desc")).expect("its words");
        assert!(words.as_objref().is_some(), "{words:?}");
        assert_eq!(written(&editor, &Resolve::resolve(&editor, words)), "(Old)");
    }

    /// **The form that paints a page's annotations is known to the parent tree** by a key
    /// that one of them had, with the element of each of its sequences (14.7.4.4); the
    /// others' keys are gone, and what no element has is not marked as any's.
    #[test]
    fn the_parent_tree_has_what_is_painted() {
        const LOOK: &str = "/Rect [0 0 9 9] /F 4 /AP << /N 5 0 R >>";
        let own = |entries: &str| format!("<< {entries} {LOOK} >>");
        let annotations = [
            own("/Subtype /Square"),
            own("/Subtype /Square /StructParent 3"),
            own("/Subtype /PrinterMark"),
            own("/Subtype /Circle /StructParent 7"),
            // The element that the tree names does not have it.
            own("/Subtype /Square /StructParent 9"),
            // Seen by nobody.
            own("/Subtype /Stamp /StructParent 1").replace("/F 4", "/F 2"),
            // Under the key of the page.
            own("/Subtype /Square /StructParent 0"),
        ];
        let first = [
            "<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 4 0 R >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 99 99] /StructParents 0 \
             /Annots [8 0 R 9 0 R 10 0 R 11 0 R 12 0 R 13 0 R 14 0 R] >>",
            "<< /Type /StructTreeRoot /K [6 0 R 7 0 R] /ParentTree << /Nums [0 [6 0 R] \
             1 7 0 R 3 6 0 R 7 7 0 R 9 7 0 R] >> >>",
            "<< /Subtype /Form /BBox [0 0 9 9] /Resources << >> /Length 13 >>\n\
             stream\n0 0 9 9 re f\n\nendstream",
            "<< /S /Annot /P 4 0 R /K [<< /Type /OBJR /Obj 9 0 R >> 0              << /Type /OBJR /Obj 14 0 R >>] >>",
            "<< /S /P /P 4 0 R /K [<< /Type /OBJR /Obj 13 0 R >> << /Type /OBJR /Obj 11 0 R >>] >>",
        ];
        let objects: Vec<&str> = first
            .into_iter()
            .chain(annotations.iter().map(String::as_str))
            .collect();
        let mut editor = of(&objects);
        let done = editor.flatten(&[0], FlattenPolicy::default());
        assert_eq!(done.map(|done| done.painted), Some(6));
        assert_eq!(element(&editor, 6).as_deref(), Some("/S /Span +0 #0 +2"));
        assert_eq!(element(&editor, 7).as_deref(), Some("/S /P @13 +1"));

        let (_, tree) = editor.dictionary_at(r(4)).expect("the root");
        let tree = tree
            .get(editor.intern(b"ParentTree"))
            .expect("its parent tree");
        let tree = written(&editor, tree);
        let expected = "<</Nums [0 [6 0 R] 1 7 0 R 3 [6 0 R 7 0 R 6 0 R] 9 7 0 R]>>";
        assert_eq!(tree, expected);
        let (_, page) = editor.dictionary_at(r(3)).expect("the page");
        let resources = page.get_dict(Name::RESOURCES).expect("its resources");
        let forms = resources
            .get_dict(editor.intern(b"XObject"))
            .expect("forms");
        let (_, form) = forms.iter().next().expect("one");
        let form = form.as_objref().expect("an object");
        let held = Resolve::get(&editor, form).expect("the form");
        let dict = held.as_dict().expect("a form");
        let key = dict.get_int(editor.intern(b"StructParents"));
        assert_eq!(key, Some(3), "the first that an element had");
        let content = editor.stream_bytes(form).expect("its content");
        let content = String::from_utf8_lossy(&content);
        let marks = content.lines().filter(|line| line.ends_with(" BDC"));
        let marks: Vec<&str> = marks.collect();
        let expected = [
            "/Span << /MCID 0 >> BDC",
            "/Artifact << /Type /Page >> BDC",
            "/P << /MCID 1 >> BDC",
            "/Span << /MCID 2 >> BDC",
        ];
        assert_eq!(marks, expected, "{content}");
    }

    /// **What the look of an annotation had marked itself stays that element's**, as content
    /// of the form it is painted by (14.7.4.2), and the look is in no other content; where
    /// it is not painted, that content is no more.
    #[test]
    fn marked_content_of_a_look_is_painted_with_it() {
        let own = |blend: &str, flags: u32, elements: [&'static str; 2]| {
            let annotation = format!(
                "<< /Subtype /Stamp /Rect [0 0 9 9] /F {flags} {blend} /AP << /N 8 0 R >> \
                 /StructParent 1 >>"
            );
            let objects = [
                "<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 4 0 R >>",
                "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 99 99] /Annots [9 0 R 10 0 R] >>",
                "<< /Type /StructTreeRoot /K 5 0 R /ParentTree << /Nums [1 5 0 R 2 [6 0 R] \
                 3 7 0 R] >> >>",
                elements[0],
                elements[1],
                "<< /S /Annot /P 5 0 R /K << /Type /OBJR /Obj 10 0 R >> >>",
                "<< /Subtype /Form /BBox [0 0 9 9] /Resources << >> /StructParents 2 \
                 /Length 36 >>\nstream\n/P << /MCID 0 >> BDC 0 0 9 9 re f EMC \nendstream",
                annotation.as_str(),
                "<< /Subtype /Square /Rect [0 0 9 9] /IRT 9 0 R /F 2 /StructParent 3 >>",
            ];
            of(&objects)
        };
        const STAMP: &str =
            "<< /S /Annot /P 4 0 R /K [<< /Type /OBJR /Obj 9 0 R >> 6 0 R 7 0 R] >>";
        const BY_OWNER: &str = "<< /S /P /P 5 0 R /K << /Type /MCR /Pg 3 0 R /Stm 8 0 R \
                                /StmOwn 9 0 R /MCID 0 >> >>";
        const BY_FORM: &str =
            "<< /S /P /P 5 0 R /K [<< /Type /MCR /Pg 3 0 R /Stm 8 0 R /MCID 0 >> 4] >>";
        let keys = |editor: &DocumentEditor| {
            let (_, tree) = editor.dictionary_at(r(4)).expect("the root");
            let tree = tree.get(editor.intern(b"ParentTree")).expect("the tree");
            written(editor, tree)
        };
        for (has, kids) in [(BY_OWNER, "/S /P 8:0"), (BY_FORM, "/S /P 8:0 #4")] {
            let mut editor = own("", 4, [STAMP, has]);
            editor
                .flatten(&[0], FlattenPolicy::default())
                .expect("a page");
            // The square's element goes, which answered what is gone.
            assert_eq!(element(&editor, 5).as_deref(), Some("/S /Span 6"));
            assert_eq!(element(&editor, 6).as_deref(), Some(kids));
            assert_eq!(element(&editor, 7), None);
            assert_eq!(keys(&editor), "<</Nums [2 [6 0 R]]>>");
        }
        // By a copy that is painted in its mode.
        let mut editor = own("/BM /Multiply", 4, [STAMP, BY_OWNER]);
        editor
            .flatten(&[0], FlattenPolicy::default())
            .expect("a page");
        let copy = element(&editor, 6).expect("the element");
        assert!(copy != "/S /P 8:0" && copy.ends_with(":0"), "{copy}");
        // One that is taken off with what it answers, which nobody sees.
        let mut editor = own("", 4, [STAMP, BY_OWNER]);
        assert_eq!(editor.remove_annotation(r(9)), Some(vec![r(9), r(10)]));
        assert_eq!(element(&editor, 5).as_deref(), Some("/S /Annot 6"));
        assert_eq!(element(&editor, 6).as_deref(), Some("/S /P"));
        assert_eq!(keys(&editor), "<</Nums []>>");
    }

    /// One that two pages have, which 12.5.2 does not allow, is in its element as the first
    /// that is flattened paints it, and once.
    #[test]
    fn an_annotation_of_two_pages_is_in_its_element_once() {
        let mut objects = vec![
            "<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 4 0 R >>",
            "<< /Type /Pages /Kids [3 0 R 8 0 R] /Count 2 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 99 99] /Annots [7 0 R] >>",
            "<< /Type /StructTreeRoot /K 6 0 R /ParentTree << /Nums [1 6 0 R] >> >>",
            "<< /Subtype /Form /BBox [0 0 9 9] /Resources << >> /Length 13 >>\n\
             stream\n0 0 9 9 re f\n\nendstream",
            "<< /S /Annot /P 4 0 R /K << /Type /OBJR /Obj 7 0 R >> >>",
            "<< /Subtype /Square /Rect [0 0 9 9] /F 4 /AP << /N 5 0 R >> /StructParent 1 >>",
        ];
        objects.push(objects[2]);
        let mut editor = of(&objects);
        let policy = FlattenPolicy {
            usage: FlattenUsage::Print,
            ..FlattenPolicy::default()
        };
        editor.flatten(&[0], policy).expect("a page");
        let said = element(&editor, 6).expect("the element");
        assert!(
            said.starts_with("/S /Figure ") && said.ends_with(" +0"),
            "{said}"
        );
        editor.flatten(&[1], policy).expect("a page");
        assert_eq!(element(&editor, 6), Some(said.clone()));

        let mut editor = of(&objects);
        editor.flatten(&[0, 1], policy).expect("the pages");
        assert_eq!(element(&editor, 6), Some(said));
    }
}
