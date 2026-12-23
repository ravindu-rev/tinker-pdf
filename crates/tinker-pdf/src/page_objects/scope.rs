//! What the names in a stream stand for: the resources it was read with, and
//! those the editor has for it, with what the edits add to them.

use std::cell::{OnceCell, RefCell};
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Deref;
use std::rc::Rc;
use std::sync::Arc;

use tinker_pdf_cos::{Dict, Name, ObjRef, Object, Resolve};

use super::codes::{Codes, Lacks};
use super::own::Program;
use super::read::{scope_of, Source};
use super::ShownGlyph;
use crate::resources::PageResources;
use crate::stats::Work;
use crate::{BlendMode, DocumentEditor};

/// The resources a stream was read with, and what was worked out of them once
/// for everything edited in it.
pub(super) struct ReadScope<'s> {
    names: Names<'s>,
    /// Each font text was asked of, by its name there.
    codes: RefCell<BTreeMap<Vec<u8>, Codes>>,
}

enum Names<'s> {
    /// A page's, built where an edit first asks them something: of a font or of
    /// a colour space, which most ask nothing of. What they read counts into the
    /// tally beside it.
    Page(&'s Source, Option<Arc<Work>>, OnceCell<Arc<PageResources>>),
    /// A form's own.
    Form(Arc<PageResources>),
}

impl<'s> ReadScope<'s> {
    pub(super) fn of_page(source: &'s Source, work: Option<&Arc<Work>>) -> ReadScope<'s> {
        ReadScope {
            names: Names::Page(source, work.cloned(), OnceCell::new()),
            codes: RefCell::default(),
        }
    }

    pub(super) fn of_form(names: Arc<PageResources>) -> ReadScope<'s> {
        ReadScope {
            names: Names::Form(names),
            codes: RefCell::default(),
        }
    }

    /// `text` as a string of the font `name`, as [`Codes::encoded`] writes one: `own` are the
    /// glyphs it is shown in the place of, and `column` is the font's program where that goes
    /// down a column.
    pub(super) fn encoded(
        &self,
        text: &str,
        own: &[ShownGlyph],
        seen: bool,
        name: &[u8],
        column: Option<Rc<Program>>,
    ) -> Result<Vec<u8>, Lacks> {
        let encoded = |codes: &Codes| {
            let mut finds = codes.finds(own, seen).down(column);
            finds.takes_level = true;
            codes.encoded(text, finds, name, self)
        };
        let first = text.chars().next().unwrap_or_default();
        self.codes(name, encoded).ok_or(Lacks::Code(first))?
    }

    /// What `of` makes of the codes of the font `name`; `None` where there is no
    /// such font. A font is read backwards once, however many runs are shown in
    /// it.
    pub(super) fn codes<T>(&self, name: &[u8], of: impl FnOnce(&Codes) -> T) -> Option<T> {
        let mut read = self.codes.borrow_mut();
        let codes = match read.entry(name.to_vec()) {
            Entry::Occupied(codes) => codes.into_mut(),
            Entry::Vacant(place) => {
                let (font, _) = self.named_font(name)?;
                place.insert(Codes::of(font))
            }
        };
        Some(of(codes))
    }
}

impl Deref for ReadScope<'_> {
    type Target = Arc<PageResources>;

    fn deref(&self) -> &Arc<PageResources> {
        match &self.names {
            Names::Page(source, work, built) => {
                built.get_or_init(|| scope_of(&source.shared, &source.page, work.as_ref()))
            }
            Names::Form(names) => names,
        }
    }
}

/// One category of resources, found by name and by what each is.
#[derive(Clone, Debug, Default)]
struct Table {
    entries: Vec<(Name, Object)>,
    /// The entry of each name, by its place.
    names: HashMap<Name, usize>,
    /// The first entry that is each object of its own, by its place, and those
    /// that are written out.
    objects: HashMap<ObjRef, usize>,
    direct: Vec<usize>,
}

impl Table {
    fn get(&self, name: Name) -> Option<&Object> {
        let place = self.names.get(&name)?;
        self.entries.get(*place).map(|(_, object)| object)
    }

    /// The first name `object` has.
    fn name_of(&self, object: &Object) -> Option<Name> {
        let place = match object {
            Object::Ref(object) => self.objects.get(object),
            _ => self
                .direct
                .iter()
                .find(|at| self.entries[**at].1 == *object),
        };
        place.map(|place| self.entries[*place].0)
    }

    /// Has `object` be called by `name`, which nothing is.
    fn insert(&mut self, name: Name, object: Object) {
        let place = self.entries.len();
        self.names.insert(name, place);
        match &object {
            Object::Ref(object) => {
                self.objects.entry(*object).or_insert(place);
            }
            _ => self.direct.push(place),
        }
        self.entries.push((name, object));
    }
}

/// The resources a stream brings, as the editor has them, each category as it is
/// first asked: one for every placement of the stream.
pub(crate) struct Resources {
    dict: Dict,
    tables: RefCell<HashMap<Name, Rc<Table>>>,
    /// The graphics states by what each sets, spelled by [`spell`].
    states: OnceCell<HashMap<Vec<u8>, Name>>,
}

impl Resources {
    pub(crate) fn new(dict: Dict) -> Resources {
        Resources {
            dict,
            tables: RefCell::default(),
            states: OnceCell::new(),
        }
    }

    pub(crate) fn dict(&self) -> &Dict {
        &self.dict
    }

    fn table(&self, editor: &DocumentEditor, category: Name) -> Rc<Table> {
        let mut tables = self.tables.borrow_mut();
        let of = tables.entry(category).or_insert_with(|| {
            let resolved = Resolve::resolve_key(editor, &self.dict, category);
            let mut table = Table::default();
            for (name, object) in resolved.as_dict().into_iter().flat_map(Dict::iter) {
                table.insert(*name, object.clone());
            }
            Rc::new(table)
        });
        Rc::clone(of)
    }

    /// What `name` is in `category`; `None` where nothing is.
    pub(super) fn named(
        &self,
        editor: &DocumentEditor,
        category: &[u8],
        name: &[u8],
    ) -> Option<Object> {
        let table = self.table(editor, editor.intern(category));
        table.get(editor.intern(name)).cloned()
    }

    /// The first graphics state that sets what `sets` spells and nothing else.
    fn state(&self, editor: &DocumentEditor, sets: &[u8]) -> Option<Name> {
        let states = self.states.get_or_init(|| {
            let mut states = HashMap::new();
            for (name, state) in &self.table(editor, editor.intern(b"ExtGState")).entries {
                let state = Resolve::resolve(editor, state);
                if let Some(state) = state.as_dict() {
                    let sets = what_it_sets(editor, state);
                    states.entry(sets).or_insert(*name);
                }
            }
            states
        });
        states.get(sets).copied()
    }
}

/// The resources a stream's names resolve in, as the editor has them, with what
/// the edits planned so far add.
#[derive(Clone)]
pub(crate) struct Scope {
    resources: Rc<Resources>,
    /// What is added, by category, in the order it was: an entry of a name that the
    /// resources have stands in the place of theirs.
    added: Vec<(Name, Table)>,
    /// The entries that go, by category and name.
    removed: BTreeSet<(Name, Name)>,
    /// The number the next name that begins so is tried with, by category.
    next: HashMap<(Name, Vec<u8>), usize>,
    /// The graphics states added, by what each sets.
    states: HashMap<Vec<u8>, Name>,
    /// The names that forms are to have which are not added yet.
    reserved: HashMap<ObjRef, Name>,
}

impl Scope {
    pub(crate) fn new(resources: Rc<Resources>) -> Scope {
        Scope {
            resources,
            added: Vec::new(),
            removed: BTreeSet::new(),
            next: HashMap::new(),
            states: HashMap::new(),
            reserved: HashMap::new(),
        }
    }

    /// The resources themselves.
    pub(crate) fn resources(&self) -> &Rc<Resources> {
        &self.resources
    }

    /// The resources as the edits have them, where those change them.
    pub(crate) fn changed(&self, editor: &DocumentEditor) -> Option<Dict> {
        if self.added.is_empty() && self.removed.is_empty() {
            return None;
        }
        let mut resources = self.resources.dict.clone();
        let mut categories: Vec<Name> = self.added.iter().map(|(category, _)| *category).collect();
        for (category, _) in &self.removed {
            if !categories.contains(category) {
                categories.push(*category);
            }
        }
        for category in categories {
            let own = Resolve::resolve_key(editor, &self.resources.dict, category);
            let own = own.as_dict().into_iter().flat_map(Dict::iter);
            let mut dict = Dict::new();
            for (name, object) in own.filter(|(name, _)| !self.removed.contains(&(category, *name)))
            {
                dict.insert(*name, object.clone());
            }
            for (name, object) in self.table(category).iter().flat_map(|added| &added.entries) {
                dict.insert(*name, object.clone());
            }
            resources.insert(category, Object::Dict(dict));
        }
        Some(resources)
    }

    /// What the edits add and what goes, spelled: two placements of one stream whose
    /// edits do the same leave it the same resources.
    pub(crate) fn what_is_added(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for (category, name) in &self.removed {
            out.push(b'-');
            spell_name(&mut out, *category);
            spell_name(&mut out, *name);
        }
        for (category, added) in &self.added {
            spell_name(&mut out, *category);
            spell_length(&mut out, added.entries.len());
            for (name, object) in &added.entries {
                spell_name(&mut out, *name);
                spell(&mut out, object);
            }
        }
        out
    }

    fn table(&self, category: Name) -> Option<&Table> {
        let mut added = self.added.iter();
        let of = added.find(|(name, _)| *name == category);
        of.map(|(_, table)| table)
    }

    fn get(&self, editor: &DocumentEditor, category: Name, name: Name) -> Option<Object> {
        if self.removed.contains(&(category, name)) {
            return None;
        }
        let added = self.table(category).and_then(|added| added.get(name));
        added.cloned().or_else(|| {
            let table = self.resources.table(editor, category);
            table.get(name).cloned()
        })
    }

    fn name_of(&self, editor: &DocumentEditor, category: Name, object: &Object) -> Option<Vec<u8>> {
        let table = self.resources.table(editor, category);
        // An entry that went, or was given to another, is that object's no more.
        let is_still = |name: &Name| self.get(editor, category, *name).as_ref() == Some(object);
        let name = table.name_of(object).filter(is_still).or_else(|| {
            let added = self.table(category);
            let name = added.and_then(|added| added.name_of(object));
            name.filter(is_still)
        });
        bytes_of(editor, name?)
    }

    fn add(&mut self, category: Name, name: Name, object: Object) {
        // It stands where the entry that went did.
        self.removed.remove(&(category, name));
        let of = self.added.iter().position(|(name, _)| *name == category);
        let of = of.unwrap_or_else(|| {
            self.added.push((category, Table::default()));
            self.added.len() - 1
        });
        self.added[of].1.insert(name, object);
    }

    /// What `name` is in `category`; `None` where nothing is.
    pub(crate) fn named(
        &self,
        editor: &DocumentEditor,
        category: &[u8],
        name: &[u8],
    ) -> Option<Object> {
        self.get(editor, editor.intern(category), editor.intern(name))
    }

    /// The name of the font `font`: one the resources have for it, or a new
    /// one.
    pub(super) fn font(&mut self, editor: &DocumentEditor, font: Object) -> Vec<u8> {
        match self.name_of(editor, Name::FONT, &font) {
            Some(name) => name,
            None => self.register(editor, Name::FONT, b"F", font),
        }
    }

    /// A name for `object` in `category`: `name`, where it is the object's
    /// already or nothing's; another the object has; or a new one.
    pub(crate) fn bind(
        &mut self,
        editor: &DocumentEditor,
        category: &[u8],
        name: &[u8],
        object: Object,
    ) -> Vec<u8> {
        let category = editor.intern(category);
        let key = editor.intern(name);
        match self.get(editor, category, key) {
            Some(bound) if bound == object => return name.to_vec(),
            Some(_) => {}
            None => {
                self.add(category, key, object);
                return name.to_vec();
            }
        }
        if let Some(bound) = self.name_of(editor, category, &object) {
            return bound;
        }
        let digits = name.iter().rev().take_while(|byte| byte.is_ascii_digit());
        let prefix = &name[..name.len() - digits.count()];
        self.register(editor, category, prefix, object)
    }

    /// What the resources themselves have by `name` in `category`, whatever was made of
    /// that.
    pub(crate) fn own(
        &self,
        editor: &DocumentEditor,
        category: &[u8],
        name: &[u8],
    ) -> Option<Object> {
        self.resources.named(editor, category, name)
    }

    /// Everything the resources themselves have in `category`, by its name.
    pub(crate) fn entries(&self, editor: &DocumentEditor, category: &[u8]) -> Vec<(Name, Object)> {
        let table = self.resources.table(editor, editor.intern(category));
        table.entries.clone()
    }

    /// Has each entry that the resources have in `category` be what `other` says of it, by
    /// its name.
    pub(crate) fn replace_each(
        &mut self,
        editor: &DocumentEditor,
        category: &[u8],
        other: impl Fn(Name, &Object) -> Option<Object>,
    ) {
        let category = editor.intern(category);
        let table = self.resources.table(editor, category);
        for (name, object) in &table.entries {
            if let Some(object) = other(*name, object) {
                self.add(category, *name, object);
            }
        }
    }

    /// Has the entry `name` in `category` go.
    pub(crate) fn remove(&mut self, editor: &DocumentEditor, category: &[u8], name: &[u8]) {
        let entry = (editor.intern(category), editor.intern(name));
        self.removed.insert(entry);
    }

    /// The name the form `form` has, or is to have once it is kept ([`Scope::keep`]):
    /// nothing else is given it.
    pub(crate) fn reserve(&mut self, editor: &DocumentEditor, form: ObjRef) -> Vec<u8> {
        if let Some(name) = self.name_of(editor, Name::XOBJECT, &Object::Ref(form)) {
            return name;
        }
        let reserved = self.reserved.get(&form);
        if let Some(name) = reserved.and_then(|name| bytes_of(editor, *name)) {
            return name;
        }
        let name = self.unused(editor, Name::XOBJECT, b"Glyph");
        self.reserved.insert(form, editor.intern(&name));
        name
    }

    /// Has the form `form` have the name that was reserved for it.
    pub(crate) fn keep(&mut self, form: ObjRef) {
        if let Some(name) = self.reserved.remove(&form) {
            self.add(Name::XOBJECT, name, Object::Ref(form));
        }
    }

    /// Names `object` in `category` under a new name beginning with `prefix`.
    fn register(
        &mut self,
        editor: &DocumentEditor,
        category: Name,
        prefix: &[u8],
        object: Object,
    ) -> Vec<u8> {
        let name = self.unused(editor, category, prefix);
        self.add(category, editor.intern(&name), object);
        name
    }

    /// A name in `category` beginning with `prefix` that nothing has, given once.
    fn unused(&mut self, editor: &DocumentEditor, category: Name, prefix: &[u8]) -> Vec<u8> {
        let beginning = (category, prefix.to_vec());
        // Only so many are taken, and none is ever let go.
        let mut number = self.next.get(&beginning).copied().unwrap_or(0);
        let name = loop {
            let name = [prefix, number.to_string().as_bytes()].concat();
            number += 1;
            if self.get(editor, category, editor.intern(&name)).is_none() {
                break name;
            }
        };
        self.next.insert(beginning, number);
        name
    }

    /// The name of a graphics state that sets the blend mode to `mode` and
    /// nothing else: one the resources have, or a new one's.
    pub(super) fn blend(&mut self, editor: &DocumentEditor, mode: BlendMode) -> Vec<u8> {
        let mut state = Dict::new();
        let mode = Object::Name(editor.intern(mode.pdf_name()));
        state.insert(editor.intern(b"BM"), mode);
        self.state(editor, state)
    }

    /// The name of a graphics state that sets what `wanted` does and nothing
    /// else: one the resources have, or a new one's.
    pub(super) fn state(&mut self, editor: &DocumentEditor, wanted: Dict) -> Vec<u8> {
        let sets = what_it_sets(editor, &wanted);
        let found = self.resources.state(editor, &sets);
        let found = found.or_else(|| self.states.get(&sets).copied());
        if let Some(name) = found.and_then(|name| bytes_of(editor, name)) {
            return name;
        }
        let mut state = Dict::new();
        state.insert(Name::TYPE, Object::Name(editor.intern(b"ExtGState")));
        for (key, value) in wanted.iter() {
            state.insert(*key, value.clone());
        }
        let category = editor.intern(b"ExtGState");
        let name = self.register(editor, category, b"GS", Object::Dict(state));
        self.states.insert(sets, editor.intern(&name));
        name
    }
}

fn bytes_of(editor: &DocumentEditor, name: Name) -> Option<Vec<u8>> {
    let bytes = editor.document().name_bytes(name);
    bytes.map(|bytes| bytes.to_vec())
}

/// What the graphics state `state` sets, spelled: its entries but its `/Type`,
/// each as what it stands for.
fn what_it_sets(editor: &DocumentEditor, state: &Dict) -> Vec<u8> {
    let mut sets = Dict::with_capacity(state.len());
    for (key, value) in state.iter().filter(|(key, _)| *key != Name::TYPE) {
        let value = Resolve::resolve(editor, value);
        sets.insert(*key, (*value).clone());
    }
    let mut out = Vec::new();
    spell(&mut out, &Object::Dict(sets));
    out
}

/// `dict` spelled: two are spelled alike only where they say the same.
pub(crate) fn spelled(dict: &Dict) -> Vec<u8> {
    let mut out = Vec::new();
    spell(&mut out, &Object::Dict(dict.clone()));
    out
}

fn spell_name(out: &mut Vec<u8>, name: Name) {
    out.extend_from_slice(&name.id().to_le_bytes());
}

fn spell_length(out: &mut Vec<u8>, length: usize) {
    out.extend_from_slice(&(length as u64).to_le_bytes());
}

/// Spells `object` so that two objects are spelled alike only where they say the
/// same, in whatever order a dictionary has its entries and whether or not a
/// whole number is written as one.
pub(crate) fn spell(out: &mut Vec<u8>, object: &Object) {
    let sized = |out: &mut Vec<u8>, kind: u8, length: usize| {
        out.push(kind);
        spell_length(out, length);
    };
    match object {
        Object::Null => out.push(b'0'),
        Object::Bool(value) => out.push(if *value { b't' } else { b'f' }),
        Object::Int(_) | Object::Real(_) => {
            // The two zeros are one number.
            let number = object.as_number().unwrap_or_default() + 0.0;
            out.push(b'n');
            out.extend_from_slice(&number.to_bits().to_le_bytes());
        }
        Object::String(string) => {
            sized(out, b's', string.bytes.len());
            out.extend_from_slice(&string.bytes);
        }
        Object::Name(name) => {
            out.push(b'/');
            spell_name(out, *name);
        }
        Object::Array(items) => {
            sized(out, b'[', items.len());
            items.iter().for_each(|item| spell(out, item));
        }
        Object::Dict(dict) => {
            let mut entries: Vec<&(Name, Object)> = dict.iter().collect();
            crate::sort::by_key(&mut entries, |(name, _)| *name);
            sized(out, b'<', entries.len());
            for (name, value) in entries {
                spell_name(out, *name);
                spell(out, value);
            }
        }
        // Never written out inside another: one is named by its reference.
        Object::Stream(stream) => {
            sized(out, b'~', 1);
            out.extend_from_slice(&stream.data_start.to_le_bytes());
        }
        Object::Ref(object) => {
            out.push(b'R');
            out.extend_from_slice(&object.num.to_le_bytes());
            out.extend_from_slice(&object.gen.to_le_bytes());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tinker_pdf_cos::{CosDocument, PdfString};

    fn editor() -> DocumentEditor {
        let file = b"%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
                     2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\n\
                     trailer\n<< /Size 3 /Root 1 0 R >>\n%%EOF\n";
        let document = CosDocument::open(file.to_vec()).expect("it opens");
        DocumentEditor::new(Arc::new(document))
    }

    fn dictionary(editor: &DocumentEditor, entries: &[(&str, Object)]) -> Dict {
        let mut dict = Dict::new();
        for (key, value) in entries {
            dict.insert(editor.intern(key.as_bytes()), value.clone());
        }
        dict
    }

    fn at(num: u32) -> Object {
        Object::Ref(ObjRef::new(num, 0))
    }

    /// Two objects are spelled alike where they say the same and only there: a
    /// number however it is written, a dictionary in any order, and nothing run
    /// together with what comes after it.
    #[test]
    fn what_says_the_same_is_spelled_alike() {
        let editor = editor();
        let string = |bytes: &[u8]| Object::String(PdfString::literal(bytes.to_vec()));
        let name = |name: &[u8]| Object::Name(editor.intern(name));
        let pair = |a: Object, b: Object| Object::Array(vec![a, b]);
        let dict = |entries: &[(&str, Object)]| Object::Dict(dictionary(&editor, entries));
        let spelled = |object: &Object| {
            let mut out = Vec::new();
            spell(&mut out, object);
            out
        };
        for (one, other) in [
            (Object::Int(1), Object::Real(1.0)),
            (Object::Int(0), Object::Real(-0.0)),
            (
                dict(&[("A", Object::Int(1)), ("B", at(2))]),
                dict(&[("B", at(2)), ("A", Object::Real(1.0))]),
            ),
            (
                string(b"ab"),
                Object::String(PdfString {
                    bytes: b"ab".to_vec(),
                    hex: true,
                }),
            ),
        ] {
            assert_eq!(spelled(&one), spelled(&other), "{one:?} and {other:?}");
        }
        let apart = [
            Object::Null,
            Object::Bool(false),
            Object::Bool(true),
            Object::Real(0.1),
            Object::Real(0.1 + f64::EPSILON),
            string(b""),
            string(b"0"),
            name(b"A"),
            name(b"B"),
            at(1),
            Object::Ref(ObjRef::new(1, 1)),
            pair(string(b"a"), string(b"bc")),
            pair(string(b"ab"), string(b"c")),
            pair(pair(at(1), at(2)), at(3)),
            pair(at(1), pair(at(2), at(3))),
            Object::Array(vec![]),
            dict(&[]),
            dict(&[("A", at(1))]),
            dict(&[("B", at(1))]),
            Object::Array(vec![name(b"A"), at(1)]),
        ];
        let every: Vec<Vec<u8>> = apart.iter().map(spelled).collect();
        for (at, one) in every.iter().enumerate() {
            let same = every.iter().position(|other| other == one);
            assert_eq!(same, Some(at), "{:?}", apart[at]);
        }
    }

    /// **What is added goes by a name of its own, and by the one it has**: a
    /// name nothing has where that is free, another the object has where it has
    /// one, and else the first free number after the name's beginning. The
    /// resources keep every entry they had, what they had first, and are changed
    /// for one placement and not for the others of the stream.
    #[test]
    fn a_resource_is_named_once_and_apart_from_the_rest() {
        let editor = editor();
        let fonts = dictionary(&editor, &[("F0", at(10)), ("F2", at(12)), ("G", at(10))]);
        let half = dictionary(
            &editor,
            &[
                ("Type", Object::Name(editor.intern(b"ExtGState"))),
                ("ca", Object::Real(0.5)),
            ],
        );
        let states = dictionary(&editor, &[("GS1", Object::Dict(half))]);
        let dict = dictionary(
            &editor,
            &[
                ("Font", Object::Dict(fonts)),
                ("ExtGState", Object::Dict(states)),
                ("ProcSet", at(3)),
            ],
        );
        let resources = Rc::new(Resources::new(dict.clone()));
        let mut scope = Scope::new(Rc::clone(&resources));
        assert_eq!(scope.changed(&editor), None);
        assert!(scope.what_is_added().is_empty());

        // By a name it has: its own, or another.
        assert_eq!(scope.font(&editor, at(10)), b"F0");
        assert_eq!(scope.bind(&editor, b"Font", b"G", at(10)), b"G");
        assert_eq!(scope.bind(&editor, b"Font", b"F2", at(10)), b"F0");
        let half = |value: Object| dictionary(&editor, &[("ca", value)]);
        assert_eq!(scope.state(&editor, half(Object::Real(0.5))), b"GS1");
        assert_eq!(scope.changed(&editor), None);

        // By a new one.
        assert_eq!(scope.font(&editor, at(20)), b"F1");
        assert_eq!(scope.font(&editor, at(21)), b"F3");
        assert_eq!(scope.font(&editor, at(20)), b"F1", "the one it was given");
        assert_eq!(scope.bind(&editor, b"Font", b"F0", at(22)), b"F4");
        assert_eq!(scope.bind(&editor, b"Font", b"Mine", at(23)), b"Mine");
        assert_eq!(scope.bind(&editor, b"XObject", b"Fm3", at(24)), b"Fm3");
        assert_eq!(scope.bind(&editor, b"XObject", b"Fm3", at(25)), b"Fm0");
        assert_eq!(scope.named(&editor, b"XObject", b"Fm0"), Some(at(25)));
        assert_eq!(scope.named(&editor, b"XObject", b"Fm1"), None);
        let whole = scope.state(&editor, half(Object::Int(1)));
        assert_eq!(whole, b"GS0");
        assert_eq!(scope.state(&editor, half(Object::Real(1.0))), whole);
        assert_eq!(scope.blend(&editor, BlendMode::Darken), b"GS2");
        assert_eq!(scope.blend(&editor, BlendMode::Darken), b"GS2");

        let changed = scope.changed(&editor).expect("more than there was");
        let keys = |dict: &Dict| dict.iter().map(|(key, _)| *key).collect::<Vec<Name>>();
        let intern = |names: &[&str]| -> Vec<Name> {
            let interned = names.iter().map(|name| editor.intern(name.as_bytes()));
            interned.collect()
        };
        assert_eq!(
            keys(&changed),
            intern(&["Font", "ExtGState", "ProcSet", "XObject"])
        );
        let fonts = changed.get(Name::FONT).and_then(Object::as_dict);
        assert_eq!(
            keys(fonts.expect("the fonts")),
            intern(&["F0", "F2", "G", "F1", "F3", "F4", "Mine"])
        );
        assert_eq!(resources.dict, dict);
        let other = Scope::new(resources);
        assert_eq!(other.named(&editor, b"Font", b"F1"), None);
        assert_eq!(other.changed(&editor), None);

        // Two that add the same are alike, and no two others.
        let added = |fonts: &[u32]| {
            let mut scope = Scope::new(Rc::clone(&other.resources));
            for font in fonts {
                scope.font(&editor, at(*font));
            }
            scope.what_is_added()
        };
        assert_eq!(added(&[20, 21]), added(&[20, 21]));
        assert_ne!(added(&[20, 21]), added(&[21, 20]));
        assert_ne!(added(&[20]), added(&[20, 21]));
    }
}
