//! Logical structure (14.7): a source's elements in the document's tree, each
//! saying here what it said there.
//!
//! What a source's elements say by names, and where they go, is settled before
//! any of its objects is copied, and the elements are added after its pages,
//! whose content they are. The document's tree is read when the first source
//! that has one comes, and is written when the merge ends; one that no source
//! adds to is left as it is.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};

use tinker_pdf_cos::{
    decode_text_string, limits, trees, CosDocument, Dict, DocumentEditor, Name, ObjRef, Object,
    PdfString, Resolve,
};

use super::alike::Alike;
use super::copying::Copying;
use super::elements::{each_element, uri_of, Elements, Heading, Keys, Kid, Kind, Span};
use super::names::{each_said, Call, Entries, NameKind, Names, Renaming, Sayings, Spelled, Table};
use super::place::{hang, list, make_objects, write_lists, Place};
use super::report::{MergeWarning, MergeWarningKind, Merged, Report};
use super::rest::Rest;
use super::room::Room;
use super::trees::{change_in, keyed, Replaced};
use super::types::Types;
use crate::copies::decodes_to_nothing;

/// The entries of a tree's root that are joined each in its own way (Table 322,
/// ISO 32000-2 Table 354).
const JOINED: [&[u8]; 10] = [
    b"AF",
    b"ClassMap",
    b"IDTree",
    b"K",
    NAMESPACES,
    b"ParentTree",
    b"ParentTreeNextKey",
    b"PronunciationLexicon",
    b"RoleMap",
    b"Type",
];

/// Those that are lists of files, a source's after the document's.
const FILES: [&[u8]; 2] = [b"AF", b"PronunciationLexicon"];

const NAMESPACES: &[u8] = b"Namespaces";

/// The last number something is filed under here: the one after it, which a tree
/// says is its next, is the greatest integer a reader need know (Table C.1).
const MAX_NUMBER: i64 = i32::MAX as i64 - 1;

/// The root of the tree `catalog` names, with the references that lead to it.
fn root_of(view: &dyn Resolve, catalog: &Dict) -> (Vec<ObjRef>, Option<Dict>) {
    let mut at = Vec::new();
    let mut held = catalog.get(view.intern(b"StructTreeRoot")).cloned();
    while let Some(Object::Ref(r)) = held {
        if at.len() >= limits::MAX_RESOLVE_DEPTH as usize {
            return (at, None);
        }
        at.push(r);
        held = view.get(r).ok().map(|object| (*object).clone());
    }
    match held {
        Some(Object::Dict(root)) => (at, Some(root)),
        _ => (at, None),
    }
}

/// What the parent tree (14.7.4.4) of the tree that has `root` files, each under
/// its number.
fn filed_in(view: &dyn Resolve, root: &Dict) -> Vec<(i64, Object)> {
    let tree = root.get(view.intern(b"ParentTree"));
    tree.map_or(Vec::new(), |tree| trees::number_tree_of(view, tree))
}

/// The entries of the tree of identifiers (14.7.2) that `root` has.
fn ids_in(view: &dyn Resolve, root: &Dict) -> Entries {
    let tree = root.get(view.intern(b"IDTree"));
    tree.map_or(Vec::new(), |tree| trees::name_tree_of(view, tree))
}

/// Its classes (14.7.6.2).
fn classes_in(view: &dyn Resolve, root: &Dict) -> Entries {
    let map = view.resolve_key(root, view.intern(b"ClassMap"));
    keyed(view, map.as_dict()).collect()
}

/// What `key` of `dict` lists.
pub(super) fn listed(view: &dyn Resolve, dict: &Dict, key: &[u8]) -> Vec<Object> {
    let Some(value) = dict.get(view.intern(key)) else {
        return Vec::new();
    };
    match &*view.resolve(value) {
        Object::Array(items) => items.clone(),
        Object::Null => Vec::new(),
        _ => vec![value.clone()],
    }
}

/// What a document says of its tags as a whole (14.7.1, Table 321).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Marks {
    /// It is tagged as 14.8 has it.
    marked: bool,
    /// Its tags may be wrong.
    suspects: bool,
    /// Its elements have properties of somebody's own.
    user_properties: bool,
}

impl Marks {
    fn of(view: &dyn Resolve, catalog: &Dict) -> Marks {
        let marks = view.resolve_key(catalog, view.intern(b"MarkInfo"));
        let says = |key: &[u8]| {
            let says = |marks| view.resolve_key(marks, view.intern(key)).as_bool();
            marks.as_dict().and_then(says) == Some(true)
        };
        Marks {
            marked: says(b"Marked"),
            suspects: says(b"Suspects"),
            user_properties: says(b"UserProperties"),
        }
    }

    fn entries(self) -> [(&'static [u8], bool); 3] {
        [
            (b"Marked", self.marked),
            (b"Suspects", self.suspects),
            (b"UserProperties", self.user_properties),
        ]
    }
}

/// The language a document says it is in (14.9.2), where it says one.
fn language(view: &dyn Resolve, catalog: &Dict) -> Option<PdfString> {
    let lang = view.resolve_key(catalog, view.intern(b"Lang"));
    let lang = lang.as_string().cloned();
    lang.filter(|lang| !decodes_to_nothing(&lang.bytes))
}

/// Whether `one` and `two` are one language, whose letters have no case (RFC
/// 3066, 2.1).
fn is_language(one: &PdfString, two: &PdfString) -> bool {
    let [one, two] = [one, two].map(|lang| decode_text_string(&lang.bytes));
    one.eq_ignore_ascii_case(&two)
}

/// A source's structure, where it has one, and what it says of its tags.
pub(super) struct Source<'s> {
    doc: &'s CosDocument,
    root: Option<Dict>,
    /// The references that lead to the root.
    at: Vec<ObjRef>,
    elements: Elements,
    filed: Vec<(i64, Object)>,
    marks: Marks,
    lang: Option<PdfString>,
    has_pages: bool,
}

impl<'s> Source<'s> {
    /// That of `doc`, whose pages are `pages`, read as far as there is `room`.
    pub(super) fn of(doc: &'s CosDocument, pages: &[ObjRef], room: &Room) -> Source<'s> {
        let catalog = doc.catalog().unwrap_or_default();
        let (at, root) = root_of(doc, &catalog);
        let (mut filed, mut elements) = (Vec::new(), Elements::default());
        if let Some(root) = &root {
            filed = filed_in(doc, root);
            elements = Elements::of(doc, root, &filed, pages, room);
        }
        Source {
            doc,
            root,
            at,
            elements,
            filed,
            marks: Marks::of(doc, &catalog),
            lang: language(doc, &catalog),
            has_pages: !pages.is_empty(),
        }
    }

    /// Whether there is one.
    pub(super) fn is_there(&self) -> bool {
        self.root.is_some()
    }
}

/// What a document's structure is called in the joined one.
#[derive(Debug, Default)]
pub(super) struct Called {
    keys: Option<Keys>,
    /// The objects that are elements, or lists of what one holds.
    objects: HashSet<u32>,
    /// Those of the types that are called something else.
    types: HashMap<Vec<u8>, Vec<u8>>,
    classes: Sayings,
    ids: Sayings,
    /// What each number that something is filed under is here.
    numbers: HashMap<i64, i64>,
    /// The numbers the document's own objects say, as they are read.
    stated: Mutex<HashSet<i64>>,
}

impl Called {
    /// Notes that an object of the document's own says it is filed under
    /// `number`.
    pub(super) fn state(&self, number: i64) {
        let mut stated = self.stated.lock().unwrap_or_else(PoisonError::into_inner);
        stated.insert(number);
    }

    /// The number that what a source files under `number` is filed under here;
    /// `None` where it files nothing under it.
    pub(super) fn number(&self, number: i64) -> Option<i64> {
        self.numbers.get(&number).copied()
    }

    /// `id`, an element's, where it is called something else here.
    pub(super) fn id(&self, id: &Object) -> Option<Object> {
        let id = id.as_string()?;
        let bytes = self.ids.called(&id.bytes)?;
        let hex = id.hex;
        Some(Object::String(PdfString { bytes, hex }))
    }

    /// `object`, which is `r` of a source, where it is an element or a list of
    /// what one holds, as [`Called::elements`] has it.
    pub(super) fn told(
        &self,
        view: &dyn Resolve,
        r: ObjRef,
        object: &Object,
        room: &Room,
    ) -> Option<Object> {
        let is_one = self.objects.contains(&r.num);
        is_one.then(|| self.elements(view, object, room)).flatten()
    }

    /// `value`, an element of a source or a list of what one holds, with each
    /// element written in it saying its type, its classes and its identifier as
    /// they are called here, as far as there is `room`; `None` where every one
    /// says that.
    pub(super) fn elements(
        &self,
        view: &dyn Resolve,
        value: &Object,
        room: &Room,
    ) -> Option<Object> {
        let keys = self.keys.as_ref()?;
        each_element(view, keys, value, &mut |dict| {
            let kind = view.resolve_key(dict, keys.s).as_name();
            let kind = kind.and_then(|kind| self.types.get(&*view.name_bytes(kind)?));
            // A type that is in a namespace is what that calls it.
            let kind = kind.filter(|_| !keys.is_in_namespace(view, dict));
            let class = |class: &Object| {
                let class = self.classes.called(&view.name_bytes(class.as_name()?)?)?;
                Some(Object::Name(view.intern(&class)))
            };
            let classes = room.read(view, dict.get(keys.c));
            let entries = [
                (keys.s, kind.map(|kind| Object::Name(view.intern(kind)))),
                (
                    keys.c,
                    each_said(&classes, &|class| view.resolve(class), &class),
                ),
                (keys.id, self.id(&room.read(view, dict.get(keys.id)))),
            ];
            let mut new = None;
            for (key, value) in entries {
                if let Some(value) = value.filter(|value| room.take(value)) {
                    let new: &mut Dict = new.get_or_insert_with(|| dict.clone());
                    new.insert(key, value);
                }
            }
            new
        })
    }
}

/// A namespace of a source's (ISO 32000-2 14.7.4).
struct Namespace {
    uri: String,
    theirs: ObjRef,
    /// The one here that is the same.
    ours: Option<ObjRef>,
    /// Whether the source's root lists it.
    is_listed: bool,
}

/// What a source adds to the joined structure, each name settled and nothing
/// copied.
#[derive(Default)]
pub(super) struct Brought {
    is_there: bool,
    place: Place,
    /// The references that lead to its root.
    at: Vec<ObjRef>,
    kids: Vec<Kid>,
    span: Span,
    headings: BTreeMap<ObjRef, Vec<Heading>>,
    is_numbered: bool,
    /// Its language, where that is not the document's.
    lang: Option<PdfString>,
    filed: Vec<(i64, Object)>,
    classes: Entries,
    ids: Entries,
    namespaces: Vec<Namespace>,
    lists: Vec<(&'static [u8], Vec<Object>)>,
    rest: Entries,
}

/// The numbers something is filed under, or says it is.
#[derive(Default)]
struct Numbers {
    used: HashSet<i64>,
    next: i64,
}

impl Numbers {
    /// One that nothing is filed under and nothing says: past them all, or,
    /// where a file cannot state one so great, the first of those left out.
    fn take(&mut self) -> i64 {
        loop {
            if self.next > MAX_NUMBER {
                self.next = 0;
            }
            let number = self.next;
            self.next += 1;
            if self.used.insert(number) {
                return number;
            }
        }
    }
}

/// The headings of one document that say no level.
struct Headings {
    document: usize,
    /// Whether it has others that do.
    is_numbered: bool,
    /// By the objects they are written in.
    at: BTreeMap<ObjRef, Vec<Heading>>,
}

/// The joined document's tree.
struct Tree {
    root: ObjRef,
    /// What the root holds.
    kids: Vec<Kid>,
    types: Types,
    /// The objects that are the document's own elements, or lists of what one
    /// holds.
    own: HashSet<u32>,
    classes: Names,
    class_map: Table,
    id_tree: Table,
    numbers: Numbers,
    /// What is filed under each, the document's before each source's.
    filed: Vec<(i64, Object)>,
    /// How many of those are the document's.
    own_filed: usize,
    /// Whether the document has more than is read, so that nothing can be added.
    is_cut: bool,
    /// The first and the last namespace of each name.
    namespaces: HashMap<String, (ObjRef, ObjRef)>,
    /// Those the root lists.
    listed: HashSet<u32>,
    /// What is added to each list of the root's.
    lists: BTreeMap<&'static [u8], Vec<Object>>,
    rest: Rest,
    /// Those of each document that say no level.
    headings: Vec<Headings>,
    /// Whether the root is to hold something else than it says.
    is_put: bool,
}

/// What it takes to settle what everything of a source's tree is called here.
struct Settling<'t> {
    doc: &'t CosDocument,
    root: &'t Dict,
    elements: &'t Elements,
    renaming: Renaming,
    label: &'t Arc<str>,
    alike: &'t Alike<'t>,
    room: &'t Room,
}

impl Settling<'_> {
    fn call(&self, spelled: Spelled) -> Call {
        Call {
            renaming: self.renaming,
            label: Arc::clone(self.label),
            spelled,
        }
    }
}

impl Tree {
    /// The document's own, whose `root` it is, with the numbers its objects say
    /// they are filed under. It is not known yet where the root is.
    fn of(
        editor: &DocumentEditor,
        (root, elements): (&Dict, Elements),
        filed: Vec<(i64, Object)>,
        stated: &HashSet<i64>,
        room: &Room,
    ) -> Tree {
        let class_map = Table::of(classes_in(editor, root), limits::MAX_DICT_ENTRIES);
        let mut classes = Names::default();
        class_map.name(&mut classes);
        for class in &elements.classes {
            classes.say(class);
        }

        let is_cut = filed.len() >= limits::MAX_TREE_ENTRIES;
        let mut used = HashSet::with_capacity(filed.len());
        let mut own = filed;
        // Of two under one number, the first is what a reader finds.
        own.retain(|(number, _)| used.insert(*number));
        used.extend(stated);
        let key = editor.intern(b"ParentTreeNextKey");
        let next = editor.resolve_key(root, key).as_int().unwrap_or(0);
        let past = used.iter().max().map_or(0, |last| last.saturating_add(1));
        let numbers = Numbers {
            next: next.max(past).max(0),
            used,
        };

        let mut tree = Tree {
            root: ObjRef::new(0, 0),
            kids: elements.kids,
            types: Types::of(elements.roles, elements.types),
            own: elements.objects,
            classes,
            class_map,
            id_tree: Table::of(ids_in(editor, root), limits::MAX_TREE_ENTRIES),
            numbers,
            own_filed: own.len(),
            filed: own,
            is_cut,
            namespaces: HashMap::new(),
            listed: HashSet::new(),
            lists: BTreeMap::new(),
            rest: Rest::of(editor, root, &JOINED),
            headings: vec![Headings {
                document: 0,
                is_numbered: elements.is_numbered,
                at: elements.headings,
            }],
            is_put: false,
        };
        let listed = listed(editor, root, NAMESPACES);
        let listed = listed.iter().filter_map(Object::as_objref);
        tree.listed = listed.clone().map(|r| r.num).collect();
        for r in listed.chain(elements.namespaces) {
            if let Some(uri) = uri_of(editor, r, room) {
                tree.has_namespace(uri, r);
            }
        }
        tree
    }

    fn has_namespace(&mut self, uri: String, r: ObjRef) {
        self.namespaces.entry(uri).or_insert((r, r)).1 = r;
    }

    /// Settles what the classes of a source are called here, and what of them is
    /// not here yet. One that no element is of comes under its own name or not
    /// at all.
    fn settle_classes(
        &mut self,
        theirs: &Settling<'_>,
        brought: &mut Brought,
        report: &mut Report<'_>,
    ) -> HashMap<Vec<u8>, Vec<u8>> {
        let entries = classes_in(theirs.doc, theirs.root);
        let said = &theirs.elements.classes;
        let names: HashSet<&[u8]> = entries.iter().map(|(name, _)| &name[..]).collect();
        let is_theirs = |name: &[u8]| names.contains(name) || said.contains(name);
        let call = theirs.call(Spelled::Name);
        let mut here = HashMap::new();
        for (name, value) in &entries {
            if !said.contains(name) && self.classes.is_used(name) {
                continue;
            }
            let ours = |name: &[u8]| self.class_map.get(name);
            let same = |name: &[u8]| ours(name).is_some_and(|ours| theirs.alike.are(ours, value));
            let (called, is_here) = self.classes.settle(name, &call, &is_theirs, &same);
            report.called(&NameKind::AttributeClass, name, &called);
            if !is_here {
                brought.classes.push((called.clone(), value.clone()));
            }
            here.insert(name.clone(), called);
        }
        here
    }

    /// Settles which namespaces of a source are the document's: those that one
    /// here has the name of and says the same of its types.
    fn settle_namespaces(&self, theirs: &Settling<'_>, brought: &mut Brought) {
        let mut met = HashSet::new();
        let mut in_place = Vec::new();
        let mut all = Vec::new();
        for value in listed(theirs.doc, theirs.root, NAMESPACES) {
            match value.as_objref() {
                Some(r) => all.push((r, true)),
                None => in_place.push(value),
            }
        }
        all.extend(theirs.elements.namespaces.iter().map(|r| (*r, false)));
        for (r, is_listed) in all {
            if !met.insert(r.num) {
                continue;
            }
            let Some(uri) = uri_of(theirs.doc, r, theirs.room) else {
                in_place.extend(is_listed.then_some(Object::Ref(r)));
                continue;
            };
            let ours = self.namespaces.get(&uri);
            let mut ours = ours.into_iter().flat_map(|(first, last)| [*first, *last]);
            let is_one = |ours: &ObjRef| theirs.alike.are(&Object::Ref(*ours), &Object::Ref(r));
            brought.namespaces.push(Namespace {
                ours: ours.find(is_one),
                uri,
                theirs: r,
                is_listed,
            });
        }
        brought.lists.push((NAMESPACES, in_place));
    }

    /// Settles which number everything a source has `filed` is filed under here.
    fn settle_numbers(
        &mut self,
        filed: Vec<(i64, Object)>,
        brought: &mut Brought,
        report: &mut Report<'_>,
    ) -> HashMap<i64, i64> {
        let mut here = HashMap::with_capacity(filed.len());
        let mut dropped = 0;
        for (number, value) in filed {
            if here.contains_key(&number) {
                continue;
            }
            let count = self.filed.len() + brought.filed.len();
            if self.is_cut || count >= limits::MAX_TREE_ENTRIES {
                dropped += 1;
                continue;
            }
            let new = self.numbers.take();
            brought.filed.push((new, value));
            here.insert(number, new);
        }
        if dropped > 0 {
            let names = NameKind::Other("ParentTree".to_string());
            let count = dropped;
            report.warn(MergeWarningKind::EntriesDropped { names, count });
        }
        here
    }

    /// Has the documents all of whose headings say no level, where another's say
    /// theirs, be ones whose headings do: `H1` to `H6`. Returns their headings.
    fn unnumbered(&mut self, merged: &mut Merged) -> Vec<Headings> {
        let mut headings = std::mem::take(&mut self.headings);
        let is_mixed = headings.iter().any(|of| of.is_numbered);
        headings.retain(|of| is_mixed && !of.is_numbered && !of.at.is_empty());
        let all = headings.iter().flat_map(|of| of.at.values().flatten());
        for level in crate::sort::set(all.map(|(_, level)| *level)) {
            let kind = heading_of(level);
            self.types.free(kind.as_bytes(), &|_| false, merged);
        }
        headings
    }

    /// Has the document's own elements say the types they are of now.
    fn rename_own(&self, editor: &mut DocumentEditor, keys: &Keys) {
        let renamed = self.types.renamed();
        if renamed.is_empty() {
            return;
        }
        // Each is an object of its own, whichever comes first.
        for num in &self.own {
            let r = ObjRef::new(*num, 0);
            let Ok(object) = Resolve::get(editor, r) else {
                continue;
            };
            let view = &*editor;
            let new = each_element(view, keys, &object, &mut |dict| {
                let kind = view.resolve_key(dict, keys.s).as_name()?;
                let kind = renamed.get(&*view.name_bytes(kind)?)?;
                let mut new = dict.clone();
                new.insert(keys.s, Object::Name(view.intern(kind)));
                (!keys.is_in_namespace(view, dict)).then_some(new)
            });
            if let Some(new) = new {
                editor.put_stated(r, new);
            }
        }
    }

    /// Writes the tree, and says what of the document's it is in place of.
    fn write(
        mut self,
        editor: &mut DocumentEditor,
        catalog: &mut Dict,
        replaced: &mut Vec<Replaced>,
        merged: &mut Merged,
    ) {
        let keys = Keys::of(editor);
        let headings = self.unnumbered(merged);
        self.rename_own(editor, &keys);
        for headings in headings {
            number(editor, &keys, headings, merged);
        }
        write_lists(editor, &keys, &self.kids);

        let Some(Object::Dict(mut root)) = editor.get(self.root) else {
            return;
        };
        let mut new: Entries = Vec::new();
        if self.is_put {
            new.push((b"K".to_vec(), list(&self.kids)));
        }
        let roles = editor.resolve_key(&root, editor.intern(b"RoleMap"));
        if let Some(roles) = self.types.write(editor, roles.as_dict()) {
            new.push((b"RoleMap".to_vec(), Object::Dict(roles)));
        }
        if let Some(classes) = self.class_map.changed() {
            let classes = classes.into_iter();
            let classes = classes.map(|(name, value)| (editor.intern(&name), value));
            let classes = Object::Dict(classes.collect());
            new.push((b"ClassMap".to_vec(), classes));
        }
        // No name and no number is there twice and no tree is over what is read,
        // which is all one is refused for.
        let ids = self.id_tree.changed();
        if let Some(Ok(ids)) = ids.map(|ids| editor.add_name_tree_stated(ids)) {
            new.push((b"IDTree".to_vec(), Object::Ref(ids)));
        }
        if self.filed.len() > self.own_filed {
            let last = self.filed.iter().map(|(number, _)| *number).max();
            if let Ok(filed) = editor.add_number_tree_stated(self.filed) {
                new.push((b"ParentTree".to_vec(), Object::Ref(filed)));
            }
            let key = b"ParentTreeNextKey";
            let said = editor.resolve_key(&root, editor.intern(key)).as_int();
            let last = last.filter(|last| *last <= MAX_NUMBER);
            if let Some(last) = last.filter(|last| said.is_none_or(|said| said <= *last)) {
                new.push((key.to_vec(), Object::Int(last + 1)));
            }
        }
        for (key, more) in self.lists {
            if !more.is_empty() {
                let mut all = listed(editor, &root, key);
                all.extend(more);
                new.push((key.to_vec(), Object::Array(all)));
            }
        }
        new.extend(self.rest.brought());
        for (key, value) in new {
            let links: &[Name] = match &key[..] {
                b"IDTree" | b"ParentTree" => &[Name::KIDS],
                _ => &[],
            };
            let key = editor.intern(&key);
            if let Some(old) = root.get(key) {
                replaced.push((old.clone(), links));
            }
            root.insert(key, value);
        }
        editor.put_stated(self.root, Object::Dict(root));
        if root_of(editor, catalog).0.last() != Some(&self.root) {
            let key = editor.intern(b"StructTreeRoot");
            catalog.insert(key, Object::Ref(self.root));
        }
    }
}

/// The type of a heading of `level`.
fn heading_of(level: u8) -> String {
    format!("H{level}")
}

/// Has each of `headings`, which say no level, be of the one it is of.
fn number(editor: &mut DocumentEditor, keys: &Keys, headings: Headings, merged: &mut Merged) {
    let mut count = 0;
    for (r, headings) in &headings.at {
        let Ok(object) = Resolve::get(editor, *r) else {
            continue;
        };
        let view = &*editor;
        let mut headings = headings.iter().peekable();
        let mut met = 0;
        let new = each_element(view, keys, &object, &mut |dict| {
            let nth = met;
            met += 1;
            let (_, level) = headings.next_if(|(at, _)| *at == nth)?;
            count += 1;
            // Whatever namespace its type was one of, this one is standard.
            let kept = dict.iter().filter(|(key, _)| *key != keys.ns);
            let mut new: Dict = kept.cloned().collect();
            let kind = view.intern(heading_of(*level).as_bytes());
            new.insert(keys.s, Object::Name(kind));
            Some(new)
        });
        if let Some(new) = new {
            editor.put_stated(*r, new);
        }
    }
    if count > 0 {
        merged.warnings.push(MergeWarning {
            document: headings.document,
            kind: MergeWarningKind::HeadingsNumbered { count },
        });
    }
}

/// The joined document's structure.
#[derive(Default)]
pub(super) struct Structure {
    /// The identifiers of the elements.
    ids: Names,
    /// The numbers the document's own objects say they are filed under.
    stated: HashSet<i64>,
    marks: Marks,
    lang: Option<PdfString>,
    /// Whether the document has no pages, so that it says nothing of any.
    is_blank: bool,
    /// The tree, from the first source that has one on.
    tree: Option<Tree>,
}

impl Structure {
    /// The document's own, as `editor` has it.
    pub(super) fn of(editor: &DocumentEditor) -> Structure {
        let catalog = editor.catalog().unwrap_or_default();
        Structure {
            marks: Marks::of(editor, &catalog),
            lang: language(editor, &catalog),
            is_blank: editor.page_count() == 0,
            ..Structure::default()
        }
    }

    /// The names something may say, to hear what the document itself does.
    /// [`Structure::heard`] has them back.
    pub(super) fn own(&mut self) -> Called {
        let classes = self.tree.as_mut().map(|tree| &mut tree.classes);
        Called {
            ids: Sayings::own(std::mem::take(&mut self.ids)),
            classes: Sayings::own(classes.map(std::mem::take).unwrap_or_default()),
            ..Called::default()
        }
    }

    /// Takes back the names that were lent to be said, with those that were and
    /// name nothing.
    pub(super) fn heard(&mut self, called: &Called) {
        self.ids = called.ids.end();
        let mut stated = called.stated.lock().unwrap_or_else(PoisonError::into_inner);
        self.stated.extend(stated.drain());
        if let Some(tree) = &mut self.tree {
            tree.classes = called.classes.end();
        }
    }

    /// Reads the document's own tree, once, for others to be joined to: one is
    /// made where it has none. `pages` are its own.
    pub(super) fn begin(
        &mut self,
        editor: &mut DocumentEditor,
        pages: &[ObjRef],
        merged: &mut Merged,
    ) {
        if self.tree.is_some() {
            return;
        }
        let catalog = editor.catalog().unwrap_or_default();
        let (at, root) = root_of(editor, &catalog);
        let at = at.last().filter(|_| root.is_some()).copied();
        let root = root.unwrap_or_else(|| {
            let kind = Object::Name(editor.intern(b"StructTreeRoot"));
            Dict::from_iter([(Name::TYPE, kind)])
        });
        let room = Room::of(editor.document().bytes().len() as u64);
        let filed = filed_in(editor, &root);
        let elements = Elements::of(editor, &root, &filed, pages, &room);
        for id in &elements.ids {
            self.ids.take(id);
        }
        let mut tree = Tree::of(editor, (&root, elements), filed, &self.stated, &room);
        tree.id_tree.name(&mut self.ids);
        if room.is_spent() {
            let kind = MergeWarningKind::NotAllRewritten;
            merged.warnings.push(MergeWarning { document: 0, kind });
        }

        tree.root = at.unwrap_or_else(|| {
            let at = editor.allocate();
            editor.put_stated(at, Object::Dict(root));
            at
        });
        let mut kids = std::mem::take(&mut tree.kids);
        for kid in &mut kids {
            kid.on(pages);
        }
        let keys = Keys::of(editor);
        let all = (tree.root, &mut kids[..]);
        tree.is_put = make_objects(editor, &keys, all, &mut |r, headings| {
            tree.own.insert(r.num);
            let own = tree.headings.first_mut().filter(|_| !headings.is_empty());
            if let Some(own) = own {
                own.at.insert(r, headings);
            }
        });
        tree.kids = kids;
        self.tree = Some(tree);
    }

    /// Settles what everything of `source`'s structure is called here, what of
    /// it is not here yet, and where it goes for pages put in at `index`.
    /// [`Structure::heard`] has the names back.
    pub(super) fn settle(
        &mut self,
        source: Source<'_>,
        (renaming, label): (Renaming, &Arc<str>),
        (alike, room, index): (&Alike<'_>, &Room, u32),
        report: &mut Report<'_>,
    ) -> (Called, Brought) {
        let mut brought = Brought {
            lang: self.settle_marks(&source, report),
            ..Brought::default()
        };
        let mut called = Called::default();
        let (doc, elements) = (source.doc, source.elements);
        let is_there = source.root.is_some();
        let theirs = Settling {
            doc,
            root: &source.root.unwrap_or_default(),
            elements: &elements,
            renaming,
            label,
            alike,
            room,
        };
        let (mut classes, mut ids) = (HashMap::new(), HashMap::new());
        if let Some(tree) = self.tree.as_mut().filter(|_| is_there) {
            let place = Place::of(alike.editor, index, &tree.kids, &elements);
            if place.makes_documents() {
                let theirs = |name: &[u8]| elements.has_type(name);
                tree.types.free(b"Document", &theirs, report.merged);
            }
            let call = theirs.call(Spelled::Name);
            called.keys = Some(Keys::of(doc));
            called.types = tree.types.settle(&elements, &call, report);
            called.numbers = tree.settle_numbers(source.filed, &mut brought, report);
            classes = tree.settle_classes(&theirs, &mut brought, report);
            ids = settle_ids(&mut self.ids, &theirs, &mut brought, report);
            tree.settle_namespaces(&theirs, &mut brought);
            let files = FILES.map(|key| (key, listed(doc, theirs.root, key)));
            brought.lists.extend(files);
            let joined = (&JOINED[..], "StructTreeRoot/");
            brought.rest = (tree.rest).settle((doc, theirs.root), joined, alike, report);
            brought.place = place;
            brought.is_there = true;
        }
        let names = self.tree.as_mut().map(|tree| &mut tree.classes);
        let names = names.map(std::mem::take).unwrap_or_default();
        called.classes = Sayings::of(classes, theirs.call(Spelled::Name), names);
        let names = std::mem::take(&mut self.ids);
        called.ids = Sayings::of(ids, theirs.call(Spelled::Text), names);
        brought.at = source.at;
        brought.span = elements.span();
        brought.kids = elements.kids;
        brought.headings = elements.headings;
        brought.is_numbered = elements.is_numbered;
        called.objects = elements.objects;
        (called, brought)
    }

    /// Settles what the joined document says of its tags and its language, and
    /// returns the language of `source` where that is another.
    fn settle_marks(&mut self, source: &Source<'_>, report: &mut Report<'_>) -> Option<PdfString> {
        self.marks.suspects |= source.marks.suspects;
        self.marks.user_properties |= source.marks.user_properties;
        if !source.has_pages {
            return None;
        }
        let marked = source.marks.marked;
        if self.is_blank {
            self.is_blank = false;
            self.marks.marked = marked;
            self.lang = source.lang.clone().or(self.lang.take());
        } else if marked != self.marks.marked {
            report.warn(MergeWarningKind::Tagging { marked });
        }
        let ours = self.lang.as_ref();
        let lang = source.lang.as_ref();
        lang.filter(|lang| !ours.is_some_and(|ours| is_language(ours, lang)))
            .cloned()
    }

    /// Makes what the source's elements go in, and has its copies name that for
    /// its own root, and each namespace that is here already itself.
    pub(super) fn prepare(&mut self, copying: &mut Copying<'_>, brought: &mut Brought) {
        let Some(tree) = self.tree.as_mut().filter(|_| brought.is_there) else {
            return;
        };
        let keys = Keys::of(copying.editor);
        let place = &mut brought.place;
        let holder = place.open(copying.editor, &keys, tree.root, &mut tree.kids);
        for at in &brought.at {
            copying.is_here(*at, holder);
        }
        for namespace in &brought.namespaces {
            if let Some(ours) = namespace.ours {
                copying.is_here(namespace.theirs, ours);
            }
        }
    }

    /// Adds what `brought` has, each value copied, `copies` being the source's
    /// pages.
    pub(super) fn add(
        &mut self,
        copying: &mut Copying<'_>,
        brought: Brought,
        copies: &[ObjRef],
        report: &mut Report<'_>,
    ) {
        if brought.lang.is_some() && brought.kids.is_empty() {
            let entry = "Lang".to_string();
            report.warn(MergeWarningKind::NotCarried { entry });
        }
        let Some(tree) = self.tree.as_mut().filter(|_| brought.is_there) else {
            return;
        };
        let mut kids = brought.kids;
        for kid in &mut kids {
            copy(copying, kid);
            kid.on(copies);
        }
        let mut headings = BTreeMap::new();
        for (r, said) in brought.headings {
            if let Some(r) = copying.value(&Object::Ref(r)).as_objref() {
                headings.insert(r, said);
            }
        }
        if let Some(holder) = brought.place.holder.filter(|_| !kids.is_empty()) {
            let (place, editor) = (&brought.place, &mut *copying.editor);
            let keys = Keys::of(editor);
            let within = place.own.unwrap_or(holder);
            make_objects(editor, &keys, (within, &mut kids), &mut |r, said| {
                headings.insert(r, said);
            });
            let span = brought.span.on(copies);
            // Their language is said once where they have one of their own.
            let lang = brought.lang.as_ref().filter(|_| place.own.is_none());
            for kid in &kids {
                hang(editor, &keys, kid, within, lang);
            }
            if let Some(own) = place.own {
                let document = place.document(editor, &keys, holder, brought.lang);
                editor.put_stated(own, Object::Dict(document));
                kids = vec![place.kid(own, kids, span)];
            }
            place.put(&mut tree.kids, kids, span);
            tree.is_put = true;
        }
        tree.headings.push(Headings {
            document: report.document,
            is_numbered: brought.is_numbered,
            at: headings,
        });

        for (number, value) in brought.filed {
            tree.filed.push((number, copying.value(&value)));
        }
        let tables = [
            (
                &mut tree.class_map,
                brought.classes,
                NameKind::AttributeClass,
            ),
            (&mut tree.id_tree, brought.ids, NameKind::ElementId),
        ];
        for (table, entries, names) in tables {
            let mut count = 0;
            for (name, value) in entries {
                if table.has_room(1) {
                    table.add(name, copying.value(&value));
                } else {
                    count += 1;
                }
            }
            if count > 0 {
                report.warn(MergeWarningKind::EntriesDropped { names, count });
            }
        }
        for namespace in brought.namespaces {
            let r = copying.value(&Object::Ref(namespace.theirs));
            let Some(r) = r.as_objref() else {
                continue;
            };
            if namespace.ours.is_none() {
                tree.has_namespace(namespace.uri, r);
            }
            if namespace.is_listed && tree.listed.insert(r.num) {
                let listed = tree.lists.entry(NAMESPACES).or_default();
                listed.push(Object::Ref(r));
            }
        }
        for (key, values) in brought.lists {
            let values = values.iter().map(|value| copying.value(value));
            tree.lists.entry(key).or_default().extend(values);
        }
        tree.rest.add(copying, brought.rest);
    }

    /// Writes what the document says of its tags and its language, and its tree,
    /// where a source added to it, and says what of the document's that is in
    /// place of.
    pub(super) fn write(
        self,
        editor: &mut DocumentEditor,
        catalog: &mut Dict,
        replaced: &mut Vec<Replaced>,
        merged: &mut Merged,
    ) {
        let was = Marks::of(editor, catalog).entries();
        let marks = self.marks.entries().into_iter();
        let marks = marks.filter(|mark| !was.contains(mark));
        let marks: Vec<(Name, Object)> = marks
            .map(|(key, says)| (editor.intern(key), Object::Bool(says)))
            .collect();
        if !marks.is_empty() {
            let key = editor.intern(b"MarkInfo");
            change_in(editor, catalog, key, |held| {
                for (key, says) in marks {
                    held.insert(key, says);
                }
            });
        }
        if self.lang != language(editor, catalog) {
            if let Some(lang) = self.lang {
                catalog.insert(editor.intern(b"Lang"), Object::String(lang));
            }
        }
        if let Some(tree) = self.tree {
            tree.write(editor, catalog, replaced, merged);
        }
    }
}

/// Settles what the identifiers of a source's elements are called here. One is
/// its own element's, however alike two elements are.
fn settle_ids(
    names: &mut Names,
    theirs: &Settling<'_>,
    brought: &mut Brought,
    report: &mut Report<'_>,
) -> HashMap<Vec<u8>, Vec<u8>> {
    let entries = ids_in(theirs.doc, theirs.root);
    let said = &theirs.elements.ids;
    let filed: HashSet<&[u8]> = entries.iter().map(|(id, _)| &id[..]).collect();
    let is_theirs = |id: &[u8]| filed.contains(id) || said.contains(id);
    let call = theirs.call(Spelled::Text);
    let mut here: HashMap<Vec<u8>, Vec<u8>> = HashMap::new();
    let mut placed = HashSet::new();
    let all = said.iter().map(|id| (id, None));
    let all = all.chain(entries.iter().map(|(id, element)| (id, Some(element))));
    for (id, element) in all {
        let called = here.entry(id.clone()).or_insert_with(|| {
            let (called, _) = names.settle(id, &call, &is_theirs, &|_| false);
            report.called(&NameKind::ElementId, id, &called);
            called
        });
        // Of two of one name, the first is what a reader finds.
        if let Some(element) = element.filter(|_| placed.insert(&id[..])) {
            brought.ids.push((called.clone(), element.clone()));
        }
    }
    here
}

/// Has `kid`, which a source's root holds, or a `Document` in it, be what it is
/// here.
fn copy(copying: &mut Copying<'_>, kid: &mut Kid) {
    kid.value = copying.element(&kid.value);
    if let Kind::Document(Some(namespace)) = kid.kind {
        let namespace = copying.value(&Object::Ref(namespace));
        kid.kind = Kind::Document(namespace.as_objref());
    }
    for kid in kid.within.iter_mut().flatten() {
        copy(copying, kid);
    }
}
