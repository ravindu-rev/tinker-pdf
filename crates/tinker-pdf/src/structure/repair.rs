//! The shape of a document's structure tree held to what 14.7 and 14.8 ask of one, and
//! mended.
//!
//! [`check`] names each thing that is wrong with it by the element it is wrong with, and
//! [`repair`] mends each of them in an editor and says which there were. A tree that has
//! none is left as it is: nothing is written, and the document that is saved is the one
//! that would have been saved without.
//!
//! What they hold is the tree itself: that each element is in one place of it and says
//! which, that the cells of each table fill its rows and columns, and that the attributes
//! of its tables are values there are. What the elements say of the content of a page is
//! read by [`Document::structure`], and what PDF/UA asks beside by
//! [`Document::validate_pdfua`].
//!
//! Feature documentation: `docs/features/editing.md`, *A structure tree checked and
//! repaired*.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::sync::Arc;

use tinker_pdf_cos::{Dict, DocumentEditor, Name, ObjRef, Object, Resolve};

use super::{read_role_map, standard_type, MAX_KIDS, MAX_STRUCTURE_DEPTH, MAX_STRUCTURE_ELEMENTS};
use crate::content_filter::without;
use crate::Document;

/// How many entries of the `/K` of all the elements are read, whatever they are.
const MOST_ENTRIES: usize = 1 << 22;

/// How many entries of `/K` that name nothing, or an element once more, are kept.
const MOST_ODD: usize = 1 << 16;

/// The most columns a cell is taken to span.
const MOST_COLUMNS: usize = 1 << 12;

/// How many places of tables, a column of a row each, are gone through in a document.
const MOST_PLACES: usize = 1 << 22;

/// What is wrong with a structure tree ([`check`]), or was and is mended ([`repair`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct StructureCheck {
    /// Each thing, in the order the elements are read, and what is wrong with the rows and
    /// the columns of tables after the rest.
    pub faults: Vec<StructureFault>,
    /// Whether all of the tree was gone through. Of one that has more elements or nests
    /// deeper than [`Document::structure`] reads, the part that was read is held to what is
    /// asked of the elements, and its tables are not.
    pub is_whole: bool,
}

/// One thing that is wrong with an element of a structure tree.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct StructureFault {
    /// The element: `None` for one that is written inside the one it is in, and for what is
    /// no element.
    pub element: Option<ObjRef>,
    /// Its type, as [`StructElement::standard_type`](crate::StructElement::standard_type)
    /// has it; `StructTreeRoot` for the root of the tree, and the name of the class for a
    /// class of attributes.
    pub name: String,
    /// What is wrong.
    pub kind: StructureFaultKind,
}

/// What can be wrong with an element of a structure tree.
///
/// Remedy: mend the tree with `structure::repair`, or with
/// `tpdf repair --structure`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum StructureFaultKind {
    /// 14.7.2: its `/P` is not the element that has it among its kids. It is made to say
    /// that one.
    Parent {
        /// What it says, where it says anything.
        stated: Option<ObjRef>,
        /// The one that has it.
        is: ObjRef,
    },
    /// 14.7.2: it has among its kids one that it is in itself, or itself. It has it no
    /// longer.
    Cycle {
        /// The kid.
        kid: ObjRef,
    },
    /// 14.7.2: it has among its kids one that is in another place of the tree, too. The
    /// kid stays in one: that of the element its `/P` says where that has it, and otherwise
    /// the first.
    Repeated {
        /// The kid.
        kid: ObjRef,
    },
    /// 14.7.2: it has among its kids an object that the document does not have, or that is
    /// null. It has it no longer.
    Missing {
        /// What it names.
        kid: ObjRef,
    },
    /// 14.8.5.7: the cell goes down past the last row of its table. It ends there.
    RowSpan {
        /// How many rows it says that it spans.
        stated: u32,
        /// How many there are for it.
        fits: u32,
    },
    /// 14.8.5.7: the cell goes over one that comes down from a row above it, past the last
    /// column of its table, or so far that a cell after it has no column. It ends before
    /// that.
    ColumnSpan {
        /// How many columns it says that it spans.
        stated: u32,
        /// How many there are for it.
        fits: u32,
    },
    /// The cells of the row leave columns of its table empty. It gets a `TD` with nothing
    /// in it for each.
    ShortRow {
        /// How many columns are filled.
        filled: u32,
        /// How many the table has.
        columns: u32,
    },
    /// 14.8.5.7: what it says for this attribute of a table is no value of it. The one that
    /// it can only mean takes its place, `Row` that of `row` and 2 that of 2.0, and where
    /// there is none the attribute goes.
    Attribute {
        /// Its key.
        key: String,
    },
    /// 14.8.5.7: the cell says that it is under the header cell of this identifier, which
    /// no header cell of the document has. It says so no longer.
    Header {
        /// The identifier.
        id: Vec<u8>,
    },
}

/// An object, as a file names it.
struct Named(ObjRef);

impl fmt::Display for Named {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {} R", self.0.num, self.0.gen)
    }
}

impl fmt::Display for StructureFault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.element {
            Some(element) => write!(f, "{}, {}: {}", Named(element), self.name, self.kind),
            None => write!(f, "{}: {}", self.name, self.kind),
        }
    }
}

impl fmt::Display for StructureFaultKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StructureFaultKind::Parent { stated, is } => {
                write!(f, "it is in {} and says ", Named(*is))?;
                match stated {
                    Some(stated) => write!(f, "{}", Named(*stated)),
                    None => f.write_str("nothing of it"),
                }
            }
            StructureFaultKind::Cycle { kid } => {
                write!(f, "it has {} in it, which it is in", Named(*kid))
            }
            StructureFaultKind::Repeated { kid } => {
                write!(f, "it has {} in it, which is in another place", Named(*kid))
            }
            StructureFaultKind::Missing { kid } => {
                write!(f, "it has {} in it, which is not there", Named(*kid))
            }
            StructureFaultKind::RowSpan { stated, fits } => {
                write!(f, "it spans {stated} rows, and {fits} are there for it")
            }
            StructureFaultKind::ColumnSpan { stated, fits } => {
                write!(f, "it spans {stated} columns, and {fits} are there for it")
            }
            StructureFaultKind::ShortRow { filled, columns } => {
                write!(f, "its cells fill {filled} of {columns} columns")
            }
            StructureFaultKind::Attribute { key } => {
                write!(f, "what it says for /{key} is no value of that")
            }
            StructureFaultKind::Header { id } => {
                let id = String::from_utf8_lossy(id);
                write!(f, "it names a header cell `{id}` that is not there")
            }
        }
    }
}

/// What is wrong with the structure tree of `document`. Nothing is where it has none.
#[must_use]
pub fn check(document: &Document) -> StructureCheck {
    let doc = document.cos();
    Tree::read(doc).map_or_else(StructureCheck::of_none, |tree| tree.examined(doc).0)
}

/// Mends what is wrong with the structure tree of `editor`'s document, and returns what was
/// ([`check`]). It writes the elements that change and nothing else.
pub fn repair(editor: &mut DocumentEditor) -> StructureCheck {
    let _entry = editor.enter("structure::repair");
    let Some(tree) = Tree::read(editor) else {
        return StructureCheck::of_none();
    };
    let (check, changes) = tree.examined(editor);
    tree.change(editor, changes);
    check
}

/// Has no element of the tree name what is gone from it: a cell the header cell that had one of
/// the identifiers `ids` (14.8.5.7), and since PDF 2.0 any element one of `gone` that it refers
/// to, by its `/Ref` (ISO 32000-2, Table 355).
pub(crate) fn forget_elements(
    editor: &mut DocumentEditor,
    gone: &[ObjRef],
    ids: &HashSet<Vec<u8>>,
) {
    let _entry = editor.enter("structure::forget_elements");
    let may_refer = editor.declared_version() >= (2, 0);
    if ids.is_empty() && !may_refer {
        return;
    }
    let Some(tree) = Tree::read(editor) else {
        return;
    };
    let [attributes, referred] = [&b"A"[..], b"Ref"].map(|key| editor.document().intern(key));
    let mut changes = Changes::default();
    for (index, node) in tree.nodes.iter().enumerate().skip(1) {
        let Some(dict) = node.dict() else {
            continue;
        };
        let stated = dict.get(attributes);
        let is_under = !ids.is_empty() && names_a_header(editor, stated, ids);
        let left = dict.get(referred).and_then(|refers| {
            let refers = found(editor, refers).1;
            let refers = refers.as_array()?;
            let is_gone = |entry: &&Object| {
                let named = editor.object_named(entry);
                named.is_some_and(|named| gone.contains(&named))
            };
            let left = refers.iter().filter(|entry| !is_gone(entry)).cloned();
            let left: Vec<Object> = left.collect();
            (left.len() < refers.len()).then_some(left)
        });
        if is_under || left.is_some() {
            let change = changes.elements.entry(index).or_default();
            change.refers = left;
            if is_under {
                change.headers.clone_from(ids);
            }
        }
    }
    tree.change(editor, changes);
}

/// Whether `attributes`, the `/A` of an element, names one of `ids` among its `/Headers`.
fn names_a_header<R: Resolve + ?Sized>(
    doc: &R,
    attributes: Option<&Object>,
    ids: &HashSet<Vec<u8>>,
) -> bool {
    let Some(attributes) = attributes else {
        return false;
    };
    let attributes = found(doc, attributes).1;
    let key = doc.intern(b"Headers");
    entries_of(&attributes).iter().any(|entry| {
        let entry = found(doc, entry).1;
        let headers = entry.as_dict().and_then(|dict| dict.get(key));
        let headers = headers.map(|headers| found(doc, headers).1);
        let headers = headers.as_ref().and_then(|headers| headers.as_array());
        headers.unwrap_or_default().iter().any(|id| {
            let id = found(doc, id).1;
            id.as_string().is_some_and(|id| ids.contains(&*id.bytes))
        })
    })
}

impl StructureCheck {
    /// That of a document with no structure tree.
    fn of_none() -> StructureCheck {
        StructureCheck {
            faults: Vec::new(),
            is_whole: true,
        }
    }
}

/// One element of a tree, or its root.
struct Node {
    /// The object it is: `None` for one that is written inside another.
    at: Option<ObjRef>,
    object: Arc<Object>,
    /// Its type, after the role map.
    kind: Vec<u8>,
    /// The element that has it, by its place in [`Tree::nodes`], and its place among the
    /// entries of the `/K` there. The root's own for the root.
    held: (usize, usize),
    /// How many are above it.
    depth: u32,
}

impl Node {
    fn dict(&self) -> Option<&Dict> {
        self.object.as_dict()
    }
}

/// The elements of a structure tree, each once.
struct Tree {
    /// The root first.
    nodes: Vec<Node>,
    /// The entries of `/K` that give no element its place: the element with the entry, the
    /// place of the entry there, and what is odd about it.
    odd: Vec<(usize, usize, Odd)>,
    /// The elements in each, in their order.
    kids: Vec<Vec<usize>>,
    is_whole: bool,
}

/// What an entry of `/K` names that gives no element its place.
#[derive(Clone, Copy)]
enum Odd {
    /// An element that has its place already.
    Again(usize),
    /// Nothing.
    Missing(ObjRef),
}

/// What an element is changed to.
#[derive(Default)]
struct Change {
    parent: Option<ObjRef>,
    /// The entries of `/K` that go, by their places.
    gone: HashSet<usize>,
    /// The elements written in `/K` that change, by their places.
    inside: BTreeMap<usize, Object>,
    /// How many empty cells come after its kids.
    cells: u32,
    /// Whether an attribute of a table has a value that is none of it.
    is_unfit: bool,
    /// Attributes of a table that it gets.
    table: Vec<(&'static [u8], Object)>,
    /// The headers that it names no longer.
    headers: HashSet<Vec<u8>>,
    /// The elements that it refers to, where some of them are gone.
    refers: Option<Vec<Object>>,
    /// The classes of attributes, for the root.
    classes: Option<Object>,
}

/// `value`, with what it names where it is a reference.
fn found<R: Resolve + ?Sized>(doc: &R, value: &Object) -> (Option<ObjRef>, Arc<Object>) {
    match value.as_objref() {
        Some(r) => match doc.object_behind(r) {
            Some((r, object)) => (Some(r), object),
            None => (Some(r), Arc::new(Object::Null)),
        },
        None => (None, Arc::new(value.clone())),
    }
}

/// The entries of an element's `/K`, which may be one that is no array.
struct Entries {
    /// The element, or the array where that is an object of its own.
    object: Arc<Object>,
    key: Name,
}

impl Entries {
    fn of<R: Resolve + ?Sized>(doc: &R, element: &Arc<Object>) -> Entries {
        let key = doc.intern(b"K");
        let named = element.as_dict().and_then(|dict| dict.get_ref(key));
        let array = named
            .and_then(|r| doc.object_behind(r))
            .map(|(_, object)| object)
            .filter(|object| object.as_array().is_some());
        Entries {
            object: array.unwrap_or_else(|| Arc::clone(element)),
            key,
        }
    }

    fn all(&self) -> &[Object] {
        let of_the_element = self.object.as_dict().map(|dict| dict.get(self.key));
        match of_the_element {
            Some(None | Some(Object::Null)) => &[],
            Some(Some(Object::Array(entries))) => entries,
            Some(Some(one)) => std::slice::from_ref(one),
            None => self.object.as_array().unwrap_or_default(),
        }
    }
}

/// The type of the element `dict`, after the role maps, as
/// [`StructElement::standard_type`](crate::StructElement::standard_type) has it.
pub(crate) fn kind_of<R: Resolve + ?Sized>(
    doc: &R,
    dict: &Dict,
    roles: &BTreeMap<Vec<u8>, Vec<u8>>,
) -> Vec<u8> {
    let raw = doc.resolve_key(dict, doc.intern(b"S"));
    let raw = raw.as_name().and_then(|name| doc.name_bytes(name));
    let raw = raw.as_deref().unwrap_or_default();
    let namespace = dict.get(doc.intern(b"NS"));
    let namespace = namespace.and_then(|namespace| doc.object_named(namespace));
    standard_type(doc, raw, namespace, roles)
}

impl Tree {
    /// The tree of `doc`, or `None` where it has none.
    fn read<R: Resolve + ?Sized>(doc: &R) -> Option<Tree> {
        let (at, root) = {
            let catalog = doc.catalog()?;
            found(doc, catalog.get(doc.intern(b"StructTreeRoot"))?)
        };
        let roles = read_role_map(doc, root.as_dict()?);
        let mut known: HashMap<u32, usize> = at.iter().map(|r| (r.num, 0)).collect();
        // The elements whose entries are being read, and how many of them are.
        let mut open = vec![(0, Entries::of(doc, &root), 0)];
        let mut entries = 0;
        let mut tree = Tree {
            nodes: vec![Node {
                at,
                object: root,
                kind: b"StructTreeRoot".to_vec(),
                held: (0, 0),
                depth: 0,
            }],
            odd: Vec::new(),
            kids: Vec::new(),
            is_whole: true,
        };
        while let Some((holder, among, next)) = open.last_mut() {
            let (holder, place) = (*holder, *next);
            let Some(entry) = among.all().get(place) else {
                open.pop();
                continue;
            };
            *next += 1;
            entries += 1;
            let is_past = [
                (place, MAX_KIDS),
                (entries, MOST_ENTRIES),
                (tree.nodes.len(), MAX_STRUCTURE_ELEMENTS),
                (tree.odd.len(), MOST_ODD),
            ];
            if is_past.iter().any(|(count, most)| count >= most) {
                tree.is_whole = false;
                open.pop();
                continue;
            }
            if entry.as_int().is_some() {
                continue;
            }
            let (at, object) = found(doc, entry);
            if let Some(kid) = entry.as_objref().filter(|_| object.is_null()) {
                tree.odd.push((holder, place, Odd::Missing(kid)));
                continue;
            }
            let Some(dict) = object.as_dict() else {
                continue;
            };
            if let Some(known) = at.and_then(|r| known.get(&r.num)) {
                tree.odd.push((holder, place, Odd::Again(*known)));
                continue;
            }
            let of = doc.resolve_key(dict, Name::TYPE);
            let of = of.as_name().and_then(|name| doc.name_bytes(name));
            if matches!(of.as_deref(), Some(b"MCR" | b"OBJR")) {
                continue;
            }
            let index = tree.nodes.len();
            let depth = tree.nodes.get(holder).map_or(0, |holder| holder.depth) + 1;
            known.extend(at.map(|r| (r.num, index)));
            let kind = kind_of(doc, dict, &roles);
            let inner = Entries::of(doc, &object);
            tree.nodes.push(Node {
                at,
                object,
                kind,
                held: (holder, place),
                depth,
            });
            if depth < MAX_STRUCTURE_DEPTH {
                open.push((index, inner, 0));
            } else {
                tree.is_whole &= inner.all().is_empty();
            }
        }
        tree.settle(doc);
        Some(tree)
    }

    /// Gives each element that has several places the one it stays in, and lists the ones
    /// that are in each then.
    fn settle<R: Resolve + ?Sized>(&mut self, doc: &R) {
        let mut odd = std::mem::take(&mut self.odd);
        for (holder, place, of) in &mut odd {
            let Odd::Again(kid) = of else {
                continue;
            };
            let is_stated = |tree: &Tree, node: usize| {
                let at = tree.nodes.get(node).and_then(|node| node.at);
                at.is_some() && at == tree.stated_parent(doc, *kid)
            };
            let Some(held) = self.nodes.get(*kid).map(|kid| kid.held) else {
                continue;
            };
            let moves = *kid != 0
                && is_stated(self, *holder)
                && !is_stated(self, held.0)
                && !self.is_in(*holder, *kid);
            if let Some(kid) = self.nodes.get_mut(*kid).filter(|_| moves) {
                kid.held = (*holder, *place);
                (*holder, *place) = held;
            }
        }
        odd.sort_unstable_by_key(|(holder, place, _)| (*holder, *place));
        self.odd = odd;
        self.kids = vec![Vec::new(); self.nodes.len()];
        for (index, node) in self.nodes.iter().enumerate().skip(1) {
            if let Some(kids) = self.kids.get_mut(node.held.0) {
                kids.push(index);
            }
        }
        for kids in &mut self.kids {
            kids.sort_by_key(|kid| self.nodes.get(*kid).map(|kid| kid.held.1));
        }
    }

    /// What the `/P` of `node` names.
    fn stated_parent<R: Resolve + ?Sized>(&self, doc: &R, node: usize) -> Option<ObjRef> {
        let stated = self.nodes.get(node)?.dict()?.get_ref(doc.intern(b"P"))?;
        Some(doc.object_behind(stated).map_or(stated, |(r, _)| r))
    }

    /// Whether `node` is `other` or in it, or in more than are gone through.
    fn is_in(&self, node: usize, other: usize) -> bool {
        let mut at = node;
        for _ in 0..=MAX_STRUCTURE_DEPTH {
            if at == other {
                return true;
            }
            match self.nodes.get(at) {
                Some(node) if at != 0 => at = node.held.0,
                _ => return false,
            }
        }
        true
    }

    fn fault(&self, node: usize, kind: StructureFaultKind) -> StructureFault {
        let node = self.nodes.get(node);
        let name = node.map(|node| String::from_utf8_lossy(&node.kind).into_owned());
        StructureFault {
            element: node.and_then(|node| node.at),
            name: name.unwrap_or_default(),
            kind,
        }
    }

    /// What is wrong with the tree, and what is changed to mend it.
    fn examined<R: Resolve + ?Sized>(&self, doc: &R) -> (StructureCheck, Changes) {
        let mut examiner = Examiner {
            doc,
            tree: self,
            classes: HashMap::new(),
            faults: Vec::new(),
            changes: Changes::default(),
            values: crate::limits::of(doc.document())
                .reading
                .max_structure_values,
            places: MOST_PLACES,
            is_whole: self.is_whole,
        };
        examiner.classes();
        examiner.elements();
        if examiner.is_whole {
            examiner.tables();
        }
        let check = StructureCheck {
            faults: examiner.faults,
            is_whole: examiner.is_whole,
        };
        (check, examiner.changes)
    }

    /// Writes `changes`.
    fn change(&self, editor: &mut DocumentEditor, changes: Changes) {
        let Changes {
            mut elements,
            classes,
        } = changes;
        let root = self.nodes.first().and_then(Node::dict);
        if let Some(root) = root.filter(|_| !classes.is_empty()) {
            let key = editor.document().intern(b"ClassMap");
            let (at, map) = root
                .get(key)
                .map_or((None, Arc::new(Object::Null)), |map| found(editor, map));
            let mut map = map.as_dict().cloned().unwrap_or_default();
            for (name, class) in classes {
                map.insert(name, class);
            }
            match at {
                Some(at) => editor.put_stated(at, Object::Dict(map)),
                None => elements.entry(0).or_default().classes = Some(Object::Dict(map)),
            }
        }
        // One that is written in another comes after it, so what holds it is still there.
        while let Some((index, change)) = elements.pop_last() {
            let Some(node) = self.nodes.get(index) else {
                continue;
            };
            let Some(dict) = change.of(editor, node) else {
                continue;
            };
            let object = Object::Dict(dict);
            match node.at {
                Some(at) => editor.put_stated(at, object),
                None if index == 0 => {
                    let key = editor.document().intern(b"StructTreeRoot");
                    editor.update_catalog(|catalog| {
                        catalog.insert(key, object);
                    });
                }
                None => {
                    let (holder, place) = node.held;
                    let holder = elements.entry(holder).or_default();
                    holder.inside.insert(place, object);
                }
            }
        }
    }
}

/// What a tree is changed to.
#[derive(Default)]
struct Changes {
    /// The elements that change, by their places in [`Tree::nodes`].
    elements: BTreeMap<usize, Change>,
    /// The classes of attributes that do.
    classes: Vec<(Name, Object)>,
}

impl Change {
    /// The dictionary of `node`, changed.
    fn of(mut self, editor: &mut DocumentEditor, node: &Node) -> Option<Dict> {
        let name = |key: &[u8]| editor.document().intern(key);
        let (parent, kids, attributes, classes) =
            (name(b"P"), name(b"K"), name(b"A"), name(b"ClassMap"));
        let mut dict = node.dict()?.clone();
        if let Some(is) = self.parent {
            dict.insert(parent, Object::Ref(is));
        }
        if let Some(map) = self.classes.take() {
            dict.insert(classes, map);
        }
        if let Some(refers) = self.refers.take() {
            let key = name(b"Ref");
            dict = match refers.is_empty() {
                true => without(&dict, key),
                false => {
                    dict.insert(key, Object::Array(refers));
                    dict
                }
            };
        }
        if !self.gone.is_empty() || !self.inside.is_empty() || self.cells > 0 {
            let mut kept = Vec::new();
            for (place, entry) in Entries::of(editor, &node.object).all().iter().enumerate() {
                if !self.gone.contains(&place) {
                    kept.push(self.inside.remove(&place).unwrap_or_else(|| entry.clone()));
                }
            }
            for _ in 0..self.cells {
                kept.push(empty_cell(editor, node.at));
            }
            dict = match kept.is_empty() {
                true => without(&dict, kids),
                false => {
                    dict.insert(kids, Object::Array(kept));
                    dict
                }
            };
        }
        if self.is_unfit || !self.table.is_empty() || !self.headers.is_empty() {
            let value = dict.get(attributes).cloned();
            let value = mended(editor, value.as_ref(), self.table, &self.headers);
            dict.insert(attributes, value);
        }
        Some(dict)
    }
}

/// A cell with nothing in it, of the row `row`.
fn empty_cell(editor: &mut DocumentEditor, row: Option<ObjRef>) -> Object {
    let name = |bytes: &[u8]| editor.document().intern(bytes);
    let mut cell = Dict::new();
    cell.insert(Name::TYPE, Object::Name(name(b"StructElem")));
    cell.insert(name(b"S"), Object::Name(name(b"TD")));
    let Some(row) = row else {
        return Object::Dict(cell);
    };
    cell.insert(name(b"P"), Object::Ref(row));
    let at = editor.allocate();
    editor.put(at, Object::Dict(cell));
    Object::Ref(at)
}

/// The attributes of a table (14.8.5.7, Table 384), by their keys.
const ATTRIBUTES: [&[u8]; 6] = [
    b"RowSpan", b"ColSpan", b"Headers", b"Scope", b"Summary", b"Short",
];

/// Whether `value` is one of the attribute `key` of a table, or `Err` with the one it can
/// only mean, where there is one.
fn is_value<R: Resolve + ?Sized>(
    doc: &R,
    key: &[u8],
    value: &Object,
) -> Result<(), Option<Object>> {
    let value = found(doc, value).1;
    let fits = |is: bool| if is { Ok(()) } else { Err(None) };
    match key {
        _ if value.is_null() => Ok(()),
        b"RowSpan" | b"ColSpan" => match value.as_int() {
            Some(span) => fits(span >= 1),
            None => Err(value
                .as_real()
                .filter(|span| span.fract() == 0.0 && (1.0..=f64::from(i32::MAX)).contains(span))
                .map(|span| Object::Int(span as i64))),
        },
        b"Headers" => {
            let Some(ids) = value.as_array() else {
                let one = value
                    .as_string()
                    .map(|_| Object::Array(vec![(*value).clone()]));
                return Err(one);
            };
            let is_id = |id: &&Object| found(doc, id).1.as_string().is_some();
            let strings: Vec<Object> = ids.iter().filter(is_id).cloned().collect();
            match strings.len() {
                all if all == ids.len() => Ok(()),
                0 => Err(None),
                _ => Err(Some(Object::Array(strings))),
            }
        }
        b"Scope" => {
            let name = value.as_name().and_then(|name| doc.name_bytes(name));
            let written = name.as_deref();
            if matches!(written, Some(b"Row" | b"Column" | b"Both")) {
                return Ok(());
            }
            let written = written.or(value.as_string().map(|text| &*text.bytes));
            let is = |name: &str| {
                written.is_some_and(|written| written.eq_ignore_ascii_case(name.as_bytes()))
            };
            let meant: &[u8] = if is("row") {
                b"Row"
            } else if is("column") || is("col") {
                b"Column"
            } else if is("both") {
                b"Both"
            } else {
                return Err(None);
            };
            Err(Some(Object::Name(doc.intern(meant))))
        }
        _ => fits(value.as_string().is_some()),
    }
}

/// Whether `attributes` is an attribute object of a table.
fn is_of_a_table<R: Resolve + ?Sized>(doc: &R, attributes: &Object) -> bool {
    let owner = attributes
        .as_dict()
        .map(|dict| doc.resolve_key(dict, doc.intern(b"O")));
    let owner = owner.and_then(|owner| doc.name_bytes(owner.as_name()?));
    owner.as_deref() == Some(b"Table")
}

/// The entries of an `/A` or of a class: the attribute objects, and the numbers after them.
fn entries_of(object: &Object) -> &[Object] {
    match object {
        Object::Array(entries) => entries,
        Object::Null => &[],
        one => std::slice::from_ref(one),
    }
}

/// `value`, an `/A` or a class, with the value it can only mean for each attribute of a
/// table that is none, or without it; with `set` for what it says of those; and without the
/// headers `gone`.
fn mended<R: Resolve + ?Sized>(
    doc: &R,
    value: Option<&Object>,
    mut set: Vec<(&'static [u8], Object)>,
    gone: &HashSet<Vec<u8>>,
) -> Object {
    let given: Vec<&'static [u8]> = set.iter().map(|(key, _)| *key).collect();
    let (_, object) = value.map_or((None, Arc::new(Object::Null)), |value| found(doc, value));
    let whole = match value {
        // The one attribute object, which may be an object of its own.
        Some(value) if object.as_array().is_none() => value.clone(),
        _ => (*object).clone(),
    };
    let mut out = Vec::new();
    for entry in entries_of(&whole) {
        let attributes = found(doc, entry).1;
        let Object::Dict(dict) = &*attributes else {
            out.push(entry.clone());
            continue;
        };
        if !is_of_a_table(doc, &attributes) {
            out.push(entry.clone());
            continue;
        }
        let mut changed = dict.clone();
        for key in ATTRIBUTES {
            let name = doc.intern(key);
            let Some(stated) = dict.get(name) else {
                continue;
            };
            let mut is = match is_value(doc, key, stated) {
                Ok(()) => Some(stated.clone()),
                Err(meant) => meant,
            };
            if given.contains(&key) {
                // The first says it, and those after it no longer.
                let at = set.iter().position(|(of, _)| *of == key);
                is = at.map(|at| set.swap_remove(at).1);
            }
            if key == b"Headers" && !gone.is_empty() {
                is = is.and_then(|ids| {
                    let ids = found(doc, &ids).1;
                    let is_kept = |id: &&Object| {
                        let id = found(doc, id).1;
                        !id.as_string().is_some_and(|id| gone.contains(&id.bytes))
                    };
                    let kept = ids.as_array()?.iter().filter(is_kept);
                    let kept: Vec<Object> = kept.cloned().collect();
                    (!kept.is_empty()).then_some(Object::Array(kept))
                });
            }
            match is {
                Some(is) if is == *stated => {}
                Some(is) => {
                    changed.insert(name, is);
                }
                None => changed = without(&changed, name),
            }
        }
        out.push(match changed == *dict {
            true => entry.clone(),
            false => Object::Dict(changed),
        });
    }
    if !set.is_empty() {
        let mut more = Dict::new();
        more.insert(doc.intern(b"O"), Object::Name(doc.intern(b"Table")));
        for (key, value) in set {
            more.insert(doc.intern(key), value);
        }
        out.push(Object::Dict(more));
    }
    match (out.len(), &whole) {
        (1, one) if one.as_array().is_none() || one.is_null() => out.swap_remove(0),
        _ => Object::Array(out),
    }
}

/// The attributes of a table that an element or a class states, by their keys.
type Stated = BTreeMap<&'static [u8], Object>;

struct Examiner<'a, R: Resolve + ?Sized> {
    doc: &'a R,
    tree: &'a Tree,
    /// What each class says of a table.
    classes: HashMap<Vec<u8>, Stated>,
    faults: Vec<StructureFault>,
    changes: Changes,
    /// How many entries of attributes are still read, and places of tables gone through.
    values: usize,
    places: usize,
    is_whole: bool,
}

impl<R: Resolve + ?Sized> Examiner<'_, R> {
    /// Takes `count` from the entries of attributes that are read, or says that not all are.
    fn reads(&mut self, count: usize) -> bool {
        let left = self.values.checked_sub(count.max(1));
        self.values = left.unwrap_or_default();
        self.is_whole &= left.is_some();
        left.is_some()
    }

    /// What `value`, an `/A` or a class, says of a table, and the keys it says something for
    /// that is no value of them.
    fn stated(&mut self, value: Option<&Object>) -> (Stated, Vec<&'static [u8]>) {
        let (mut stated, mut unfit) = (Stated::new(), Vec::new());
        let Some(value) = value else {
            return (stated, unfit);
        };
        let object = found(self.doc, value).1;
        let entries = entries_of(&object);
        if !self.reads(entries.len()) {
            return (stated, unfit);
        }
        for entry in entries {
            let attributes = found(self.doc, entry).1;
            let Some(dict) = attributes.as_dict() else {
                continue;
            };
            if !is_of_a_table(self.doc, &attributes) {
                continue;
            }
            for key in ATTRIBUTES {
                let Some(value) = dict.get(self.doc.intern(key)) else {
                    continue;
                };
                let ids = found(self.doc, value)
                    .1
                    .as_array()
                    .map_or(0, <[Object]>::len);
                if !self.reads(ids) {
                    return (stated, unfit);
                }
                let is = match is_value(self.doc, key, value) {
                    Ok(()) => Some(value.clone()),
                    // Those in a stream are read as they are and are not written.
                    Err(meant) if attributes.as_stream().is_some() => meant,
                    Err(meant) => {
                        unfit.push(key);
                        meant
                    }
                };
                if let Some(is) = is.filter(|is| !found(self.doc, is).1.is_null()) {
                    stated.entry(key).or_insert(is);
                }
            }
        }
        (stated, unfit)
    }

    /// Reads the classes of attributes, and mends each value of a table's that is none.
    fn classes(&mut self) {
        let root = self.tree.nodes.first().and_then(Node::dict);
        let map = root.map(|root| self.doc.resolve_key(root, self.doc.intern(b"ClassMap")));
        let Some(map) = map.as_ref().and_then(|map| map.as_dict()) else {
            return;
        };
        for (class, value) in map.iter() {
            let (stated, unfit) = self.stated(Some(value));
            let Some(name) = self.doc.name_bytes(*class) else {
                continue;
            };
            for key in &unfit {
                self.faults.push(StructureFault {
                    element: None,
                    name: String::from_utf8_lossy(&name).into_owned(),
                    kind: StructureFaultKind::Attribute {
                        key: String::from_utf8_lossy(key).into_owned(),
                    },
                });
            }
            if !unfit.is_empty() {
                let class_is = mended(self.doc, Some(value), Vec::new(), &HashSet::new());
                self.changes.classes.push((*class, class_is));
            }
            self.classes.insert(name.to_vec(), stated);
        }
    }

    fn change(&mut self, element: usize) -> &mut Change {
        self.changes.elements.entry(element).or_default()
    }

    /// Holds each element to its place in the tree, and its attributes of a table to their
    /// values.
    fn elements(&mut self) {
        let tree = self.tree;
        let mut odd = tree.odd.iter().peekable();
        let ids = tree.nodes.iter().filter(|node| node.kind == b"TH");
        let ids: HashSet<Vec<u8>> = ids
            .filter_map(|node| {
                let id = self.doc.resolve_key(node.dict()?, self.doc.intern(b"ID"));
                Some(id.as_string()?.bytes.clone())
            })
            .collect();
        for (index, node) in tree.nodes.iter().enumerate() {
            let holder = tree.nodes.get(node.held.0).and_then(|holder| holder.at);
            if let (Some(_), Some(is), true) = (node.at, holder, index > 0) {
                let stated = tree.stated_parent(self.doc, index);
                if stated != Some(is) {
                    let kind = StructureFaultKind::Parent { stated, is };
                    self.faults.push(tree.fault(index, kind));
                    self.change(index).parent = Some(is);
                }
            }
            while let Some((_, place, of)) = odd.next_if(|(holder, ..)| *holder == index) {
                let named = match *of {
                    Odd::Again(kid) => tree.nodes.get(kid).and_then(|kid| kid.at),
                    Odd::Missing(kid) => Some(kid),
                };
                let Some(kid) = named else {
                    continue;
                };
                let kind = match *of {
                    Odd::Missing(_) => StructureFaultKind::Missing { kid },
                    Odd::Again(kid_at) if tree.is_in(index, kid_at) => {
                        StructureFaultKind::Cycle { kid }
                    }
                    Odd::Again(_) => StructureFaultKind::Repeated { kid },
                };
                self.faults.push(tree.fault(index, kind));
                self.change(index).gone.insert(*place);
            }
            let attributes = node.dict().and_then(|dict| dict.get(self.doc.intern(b"A")));
            let (stated, unfit) = self.stated(attributes);
            for key in unfit {
                let key = String::from_utf8_lossy(key).into_owned();
                let kind = StructureFaultKind::Attribute { key };
                self.faults.push(tree.fault(index, kind));
                self.change(index).is_unfit = true;
            }
            let headers = stated.get(b"Headers".as_slice());
            let headers = headers.map(|headers| found(self.doc, headers).1);
            for id in headers.iter().flat_map(|ids| entries_of(ids)) {
                let id = found(self.doc, id).1;
                let Some(id) = id.as_string().filter(|id| !ids.contains(&id.bytes)) else {
                    continue;
                };
                // One that was not read may have it.
                if self.is_whole && !self.change(index).headers.contains(&id.bytes) {
                    let id = id.bytes.clone();
                    let kind = StructureFaultKind::Header { id: id.clone() };
                    self.faults.push(tree.fault(index, kind));
                    self.change(index).headers.insert(id);
                }
            }
        }
    }

    /// How many columns and rows the cell `cell` says that it spans.
    fn span(&mut self, cell: usize) -> (u32, u32) {
        let dict = self.tree.nodes.get(cell).and_then(Node::dict);
        let Some(dict) = dict else {
            return (1, 1);
        };
        let (own, _) = self.stated(dict.get(self.doc.intern(b"A")));
        let classes = self.doc.resolve_key(dict, self.doc.intern(b"C"));
        let classes = entries_of(&classes);
        if !self.reads(classes.len()) {
            return (1, 1);
        }
        let names = classes.iter().filter_map(|class| {
            let class = found(self.doc, class).1;
            self.doc.name_bytes(class.as_name()?)
        });
        let classes: Vec<&Stated> = names.filter_map(|name| self.classes.get(&*name)).collect();
        let [columns, rows] = [b"ColSpan", b"RowSpan"].map(|key| {
            let stated = std::iter::once(&own).chain(classes.iter().copied());
            let span = stated
                .filter_map(|stated| stated.get(key.as_slice()))
                .next();
            let span = span.and_then(|span| found(self.doc, span).1.as_int());
            span.map_or(1, |span| u32::try_from(span).unwrap_or(u32::MAX))
        });
        (columns, rows)
    }

    /// Holds the cells of each table to its rows and columns.
    fn tables(&mut self) {
        for table in 0..self.tree.nodes.len() {
            let is_one = self
                .tree
                .nodes
                .get(table)
                .is_some_and(|node| node.kind == b"Table");
            let Some(rows) = is_one.then(|| self.tree.rows(table)).flatten() else {
                continue;
            };
            let spans: Vec<Vec<(u32, u32)>> = rows
                .iter()
                .map(|row| row.cells.iter().map(|cell| self.span(*cell)).collect())
                .collect();
            if !self.is_whole {
                return;
            }
            let Some((columns, laid)) = laid(&spans, &mut self.places) else {
                self.is_whole = false;
                return;
            };
            for ((row, spans), laid) in rows.iter().zip(&spans).zip(&laid) {
                self.row(row, spans, (columns, laid));
            }
        }
    }

    /// Changes the cells of `row` that do not span what fits, and adds the ones it lacks.
    fn row(&mut self, row: &Row, spans: &[(u32, u32)], (columns, laid): (u32, &LaidRow)) {
        let tree = self.tree;
        for ((cell, stated), fits) in row.cells.iter().zip(spans).zip(&laid.cells) {
            if stated.0 != fits.0 {
                let (stated, fits) = (stated.0, fits.0);
                let kind = StructureFaultKind::ColumnSpan { stated, fits };
                self.faults.push(tree.fault(*cell, kind));
                let span = (b"ColSpan".as_slice(), Object::Int(i64::from(fits)));
                self.change(*cell).table.push(span);
            }
            if stated.1 != fits.1 {
                let (stated, fits) = (stated.1, fits.1);
                let kind = StructureFaultKind::RowSpan { stated, fits };
                self.faults.push(tree.fault(*cell, kind));
                let span = (b"RowSpan".as_slice(), Object::Int(i64::from(fits)));
                self.change(*cell).table.push(span);
            }
        }
        if laid.left > 0 {
            let filled = columns.saturating_sub(laid.left);
            let kind = StructureFaultKind::ShortRow { filled, columns };
            self.faults.push(tree.fault(row.at, kind));
            self.change(row.at).cells = laid.left;
        }
    }
}

/// A row of a table: the element, and those of its cells.
struct Row {
    at: usize,
    cells: Vec<usize>,
}

impl Tree {
    /// The rows of the table `table`, or `None` where something is in it, or in a row, that
    /// is neither: what that is to its columns is not said.
    fn rows(&self, table: usize) -> Option<Vec<Row>> {
        let kind = |node: usize| self.nodes.get(node).map(|node| &*node.kind);
        let kids = |node: usize| self.kids.get(node).map_or(&[][..], Vec::as_slice);
        let mut rows = Vec::new();
        for part in kids(table) {
            match kind(*part)? {
                b"TR" => rows.push(*part),
                b"THead" | b"TBody" | b"TFoot" => {
                    let of_rows = kids(*part).iter().all(|row| kind(*row) == Some(b"TR"));
                    rows.extend(of_rows.then_some(kids(*part))?);
                }
                b"Caption" | b"Artifact" => {}
                _ => return None,
            }
        }
        rows.into_iter()
            .map(|at| {
                let is_cell = |cell: &usize| matches!(kind(*cell), Some(b"TH" | b"TD"));
                let cells = kids(at).to_vec();
                cells.iter().all(is_cell).then_some(Row { at, cells })
            })
            .collect()
    }
}

/// How a row's cells stand in its table.
struct LaidRow {
    /// How many columns and rows there are for each.
    cells: Vec<(u32, u32)>,
    /// How many columns are left empty.
    left: u32,
}

/// Lays the cells of `rows`, each spanning so many columns and rows, in as many columns as
/// most of the rows are wide, or as many as there are cells for in one of them; a cell takes
/// the first column of its row that none before it has. Returns how many columns they are,
/// or `None` where there are more places than `places`.
fn laid(rows: &[Vec<(u32, u32)>], places: &mut usize) -> Option<(u32, Vec<LaidRow>)> {
    let mut columns = width(rows, places)?;
    loop {
        match laid_in(columns, rows, places)? {
            Ok(laid) => return Some((u32::try_from(columns).ok()?, laid)),
            Err(more) => columns += more,
        }
    }
}

/// How many columns most of `rows` are wide, the greater number where two are as many.
fn width(rows: &[Vec<(u32, u32)>], places: &mut usize) -> Option<usize> {
    // The first row that each column is free in again.
    let mut free_at: Vec<usize> = Vec::new();
    let mut widths: BTreeMap<usize, usize> = BTreeMap::new();
    for (row, cells) in rows.iter().enumerate() {
        let mut at = 0;
        for (columns, down) in cells {
            while free_at.get(at).is_some_and(|free| *free > row) {
                at += 1;
            }
            let columns = usize::try_from(*columns).unwrap_or(MOST_COLUMNS);
            let end = at + columns.min(MOST_COLUMNS);
            *places = places.checked_sub(end - at)?;
            free_at.resize(free_at.len().max(end), 0);
            let below = row.saturating_add(usize::try_from(*down).unwrap_or(usize::MAX));
            for free in free_at.get_mut(at..end)? {
                *free = below.max(*free);
            }
            at = end;
        }
        *places = places.checked_sub(free_at.len() + 1)?;
        let is_wide = free_at.iter().rposition(|free| *free > row);
        if let Some(last) = is_wide {
            *widths.entry(last + 1).or_default() += 1;
        }
    }
    let most = widths.iter().max_by_key(|(width, rows)| (**rows, **width));
    Some(most.map_or(0, |(width, _)| *width))
}

/// Lays the cells of `rows` in `columns`, or says how many more a row has cells for.
fn laid_in(
    columns: usize,
    rows: &[Vec<(u32, u32)>],
    places: &mut usize,
) -> Option<Result<Vec<LaidRow>, usize>> {
    let mut free_at = vec![0; columns];
    let mut laid = Vec::with_capacity(rows.len());
    for (row, cells) in rows.iter().enumerate() {
        *places = places.checked_sub(columns + 1)?;
        let mut left = free_at.iter().filter(|free| **free <= row).count();
        if cells.len() > left {
            return Some(Err(cells.len() - left));
        }
        let mut at = 0;
        let mut fit = Vec::with_capacity(cells.len());
        for (after, (wide, down)) in (0..cells.len()).rev().zip(cells) {
            at += free_at.get(at..)?.iter().position(|free| *free <= row)?;
            let most = usize::try_from(*wide)
                .unwrap_or(usize::MAX)
                .min(left - after);
            let run = free_at.get(at..)?.iter().take(most);
            let columns = run.take_while(|free| **free <= row).count();
            *places = places.checked_sub(columns)?;
            let down = usize::try_from(*down)
                .unwrap_or(usize::MAX)
                .min(rows.len() - row);
            free_at.get_mut(at..at + columns)?.fill(row + down);
            fit.push((u32::try_from(columns).ok()?, u32::try_from(down).ok()?));
            at += columns;
            left -= columns;
        }
        // Each is an element that is made.
        *places = places.checked_sub(left.checked_mul(64)?)?;
        let left = u32::try_from(left).ok()?;
        laid.push(LaidRow { cells: fit, left });
    }
    Some(Ok(laid))
}
