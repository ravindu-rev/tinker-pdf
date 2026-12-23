//! What runs by itself and brings no resources: the cell of a tiling pattern, which is to
//! bring some (8.7.3.1, Table 74), and the procedures of a Type 3 font, which need not
//! (9.6.5). Its names stand in the resources of what names it, so it is another for each
//! meaning that they have there. It is run for each, with what it takes of those for its
//! own; and what names it there is made to name what comes of that.

use std::cell::{Cell, RefCell};
use std::collections::hash_map::Entry as Known;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use tinker_pdf_content::filter::Operations;
use tinker_pdf_content::{is_colour_operator, named_by, Operation};
use tinker_pdf_cos::{CosDocument, Dict, Name, ObjRef, Object};
use tinker_pdf_crypto::sha2::sha256;

use crate::page_objects::scope::{spelled, Scope};
use crate::resources::{type3_procedures, Operation as Reading, PageResources};
use crate::DocumentEditor;

/// An entry of a resource dictionary (7.8.3): its category, and its name there.
type Entry = (&'static [u8], Vec<u8>);

/// What is known of an object by the category that names it and by its number.
type ByCategory<T> = HashMap<(&'static [u8], u32), T>;

/// The categories that name what may bring no resources: a pattern, a font, and the font
/// that a graphics state sets (Table 57).
const NAMING: [&[u8]; 3] = [b"Pattern", b"Font", b"ExtGState"];

/// What resources may have stand for the device spaces (8.6.5.6).
const DEFAULTS: [&[u8]; 3] = [b"DefaultGray", b"DefaultRGB", b"DefaultCMYK"];

/// What it counts for to look a name up, in bytes written: about as long is spent on it.
const LOOKED_UP: usize = 64;

/// What a content stream takes of the resources that it runs in, or all the procedures of
/// a font do.
#[derive(Debug, Default)]
struct Takes {
    names: BTreeSet<Entry>,
    /// Whether it states a colour, which may be of a space that another stands for.
    has_colours: bool,
}

impl Takes {
    fn is_nothing(&self) -> bool {
        self.names.is_empty() && !self.has_colours
    }
}

/// What brings no resources, by what it is.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Id {
    Object(u32),
    /// A font written into the resources that name it, spelled.
    Written(Vec<u8>),
}

/// The same, as it is to be run.
#[derive(Clone, Debug)]
pub(super) enum What {
    Cell(ObjRef),
    /// A Type 3 font, and the object it is where it is one.
    Font(Dict, Option<ObjRef>),
}

impl What {
    fn object(&self) -> Option<ObjRef> {
        match self {
            What::Cell(cell) => Some(*cell),
            What::Font(_, object) => *object,
        }
    }
}

/// One that resources name.
struct Found {
    id: Id,
    what: What,
    takes: Arc<Takes>,
    /// How many bytes a copy of it is.
    length: usize,
}

/// One that is to be run, for one meaning of its names.
pub(super) struct Lent {
    pub(super) what: What,
    /// The object that is to be what comes of it.
    pub(super) to: ObjRef,
    /// What it takes of the resources that name it so.
    pub(super) resources: Dict,
}

/// What brings no resources in a document, and what each is where it is named.
pub(super) struct Borrowers {
    view: Arc<CosDocument>,
    /// Names that stand for nothing, to read an inline image with.
    unscoped: PageResources,
    /// What each stream takes, and each font, and how long it is.
    taken: RefCell<HashMap<u32, (Arc<Takes>, usize)>>,
    /// By the category it is named in and the object that is named there, what brings none.
    found: RefCell<ByCategory<Option<Rc<Found>>>>,
    /// By what it is and by what it takes, spelled, the object that it is there.
    lent: HashMap<Id, HashMap<[u8; 32], ObjRef>>,
    /// Whether that is ever another than it was.
    has_others: bool,
    /// How much was looked up, in bytes: the names, and [`LOOKED_UP`] for each.
    looked: Cell<usize>,
}

impl Borrowers {
    /// Of the document that is `view`, with none of them read.
    pub(super) fn new(view: &Arc<CosDocument>) -> Borrowers {
        Borrowers {
            view: Arc::clone(view),
            unscoped: PageResources::unscoped(view, Reading::none()),
            taken: RefCell::default(),
            found: RefCell::default(),
            lent: HashMap::new(),
            has_others: false,
            looked: Cell::new(0),
        }
    }

    /// Reads what each of `scopes`, the resources of the document, names that brings none:
    /// each of those as it is to be run, once for each meaning that its names have. Beside
    /// them how many bytes their copies come to: where that, and the names looked up for
    /// it, is more than `most`, it is all there is.
    pub(super) fn read(
        &mut self,
        editor: &mut DocumentEditor,
        scopes: &[Arc<Object>],
        most: usize,
    ) -> Result<(Vec<Lent>, usize), usize> {
        let mut lent = Vec::new();
        let mut copied = 0usize;
        // What the categories name that are objects of their own.
        let mut read: ByCategory<Rc<Vec<Rc<Found>>>> = HashMap::new();
        for resources in scopes.iter().filter_map(|scope| scope.as_dict()) {
            for category in NAMING {
                let stated = resources.get(self.view.intern(category));
                let object = stated.and_then(Object::as_objref);
                let known = object.and_then(|object| read.get(&(category, object.num)));
                let found = match (known, stated) {
                    (Some(known), _) => Rc::clone(known),
                    (None, Some(stated)) => Rc::new(self.named_in(category, stated)),
                    (None, None) => continue,
                };
                if let (None, Some(object)) = (known, object) {
                    // What takes nothing is the same wherever it is named.
                    let takes = found.iter().filter(|one| !one.takes.is_nothing());
                    let takes = Rc::new(takes.cloned().collect());
                    read.insert((category, object.num), takes);
                }
                for one in found.iter() {
                    let needs = self.needs(resources, &one.takes);
                    let spelled = spelled(&needs);
                    let known = self.lent.entry(one.id.clone()).or_default();
                    let is_first = known.is_empty();
                    if let Known::Vacant(place) = known.entry(sha256(&spelled)) {
                        let own = one.what.object().filter(|_| is_first);
                        let to = own.unwrap_or_else(|| {
                            copied = copied.saturating_add(one.length + spelled.len());
                            editor.allocate()
                        });
                        self.has_others |= own.is_none();
                        place.insert(to);
                        lent.push(Lent {
                            what: one.what.clone(),
                            to,
                            resources: needs,
                        });
                    }
                    self.looks_up(&spelled);
                    let all = copied.saturating_add(self.looked.get());
                    if all > most {
                        return Err(all);
                    }
                }
            }
        }
        Ok((lent, copied))
    }

    /// What `stream`, which brings no resources, takes of `around`, those that name it.
    pub(super) fn of_stream(&self, stream: ObjRef, around: &Dict) -> Dict {
        self.needs(around, &self.stream(stream).0)
    }

    /// Whether `stream` is a cell that brings none.
    pub(super) fn has(&self, stream: ObjRef) -> bool {
        self.lent.contains_key(&Id::Object(stream.num))
    }

    /// Has `scope`, which is over `resources`, name each of those that they name by what
    /// it is there.
    pub(super) fn stand_in(&self, editor: &DocumentEditor, resources: &Dict, scope: &mut Scope) {
        if !self.has_others {
            return;
        }
        let other = |category: &'static [u8], object: &Object| {
            let found = self.found(category, object)?;
            let known = self.lent.get(&found.id)?;
            let key = sha256(&spelled(&self.needs(resources, &found.takes)));
            let to = known.get(&key)?;
            (found.what.object() != Some(*to)).then_some(Object::Ref(*to))
        };
        for category in [&b"Pattern"[..], b"Font"] {
            scope.replace_each(editor, category, |_, object| other(category, object));
        }
        scope.replace_each(editor, b"ExtGState", |_, state| {
            let font = other(b"ExtGState", state)?;
            let mut state = self.view.resolve(state).as_dict()?.clone();
            let set = self.view.resolve_key(&state, Name::FONT);
            let mut set = set.as_array()?.to_vec();
            *set.first_mut()? = font;
            state.insert(Name::FONT, Object::Array(set));
            Some(Object::Dict(state))
        });
    }

    /// Whether `dict`, a stream's or a font's, brings resources.
    fn brings(&self, dict: &Dict) -> bool {
        let own = self.view.resolve_key(dict, Name::RESOURCES);
        own.as_dict().is_some()
    }

    fn is(&self, dict: &Dict, key: Name, value: &[u8]) -> bool {
        let stated = self.view.resolve_key(dict, key);
        stated.as_name() == Some(self.view.intern(value))
    }

    /// What `stated`, the entries of `category` in some resources, name that runs by itself
    /// and brings none.
    fn named_in(&self, category: &'static [u8], stated: &Object) -> Vec<Rc<Found>> {
        let entries = self.view.resolve(stated);
        let entries = entries.as_dict().into_iter().flat_map(Dict::iter);
        let found = entries.filter_map(|(_, object)| self.found(category, object));
        found.collect()
    }

    /// What `object`, which resources name in `category`, has run by itself that brings
    /// none: of a graphics state, the font it sets.
    fn found(&self, category: &'static [u8], object: &Object) -> Option<Rc<Found>> {
        let Some(object) = object.as_objref() else {
            return self.find(category, object).map(Rc::new);
        };
        let key = (category, object.num);
        if let Some(found) = self.found.borrow().get(&key) {
            return found.clone();
        }
        let found = self.find(category, &Object::Ref(object)).map(Rc::new);
        self.found.borrow_mut().insert(key, found.clone());
        found
    }

    fn find(&self, category: &'static [u8], object: &Object) -> Option<Found> {
        let reference = object.as_objref();
        let read = self.view.resolve(object);
        let dict = read.as_dict()?;
        match category {
            b"ExtGState" => {
                let set = self.view.resolve_key(dict, Name::FONT);
                let font = set.as_array()?.first()?;
                font.as_objref().and_then(|_| self.find(b"Font", font))
            }
            _ if self.brings(dict) => None,
            b"Pattern" => {
                let kind = self
                    .view
                    .resolve_key(dict, self.view.intern(b"PatternType"));
                let cell = reference.filter(|_| kind.as_int() == Some(1))?;
                let (takes, length) = self.stream(cell);
                Some(Found {
                    id: Id::Object(cell.num),
                    what: What::Cell(cell),
                    takes,
                    length,
                })
            }
            _ => {
                if !self.is(dict, Name::SUBTYPE, b"Type3") {
                    return None;
                }
                let takes = self.font(reference, dict);
                let written = spelled(dict);
                let length = written.len();
                let id = match reference {
                    Some(object) => Id::Object(object.num),
                    // There is nothing to be another in it.
                    None if takes.is_nothing() => return None,
                    None => Id::Written(written),
                };
                Some(Found {
                    id,
                    what: What::Font(dict.clone(), reference),
                    takes,
                    length,
                })
            }
        }
    }

    /// What the content `stream` takes, and how long it is.
    fn stream(&self, stream: ObjRef) -> (Arc<Takes>, usize) {
        if let Some(known) = self.taken.borrow().get(&stream.num) {
            return known.clone();
        }
        // What does not decode stays as it is, and is one thing everywhere.
        let content = self.view.stream_decoded(stream).unwrap_or_default();
        let mut takes = Takes::default();
        let mut operations = Operations::new(&content);
        while let Some(operation) = operations.next_operation() {
            takes.names.extend(named_by(&operation));
            takes.has_colours |= match operation.operator {
                b"BI" => !self.is_stencil(&operation),
                operator => is_colour_operator(operator),
            };
        }
        let known = (Arc::new(takes), content.len());
        self.taken.borrow_mut().insert(stream.num, known.clone());
        known
    }

    fn is_stencil(&self, image: &Operation<'_>) -> bool {
        let entries = image.inline_image_parts().map(|(entries, _)| entries);
        let dict = entries.and_then(|entries| self.unscoped.inline_dict(entries));
        dict.is_some_and(|dict| self.unscoped.is_stencil(&dict))
    }

    /// What the procedures of the font `dict` take, which is `object` where it is one.
    fn font(&self, object: Option<ObjRef>, dict: &Dict) -> Arc<Takes> {
        let known = object.and_then(|object| self.taken.borrow().get(&object.num).cloned());
        if let Some((takes, _)) = known {
            return takes;
        }
        let mut takes = Takes::default();
        for (_, procedure) in type3_procedures(&self.view, dict) {
            let (its, _) = self.stream(procedure);
            takes.names.extend(its.names.iter().cloned());
            takes.has_colours |= its.has_colours;
        }
        let takes = Arc::new(takes);
        if let Some(object) = object {
            let known = (Arc::clone(&takes), 0);
            self.taken.borrow_mut().insert(object.num, known);
        }
        takes
    }

    /// What `takes` takes of `resources`, and what that takes of them in its turn; and what
    /// they have stand for a device space, where a colour may be of one.
    fn needs(&self, resources: &Dict, takes: &Arc<Takes>) -> Dict {
        let mut needs: BTreeMap<Entry, Object> = BTreeMap::new();
        let mut has_colours = false;
        let mut waiting = vec![Arc::clone(takes)];
        let mut read = HashSet::new();
        while let Some(takes) = waiting.pop() {
            if !read.insert(Arc::as_ptr(&takes)) {
                continue;
            }
            has_colours |= !takes.is_nothing();
            for entry in &takes.names {
                self.looks_up(&entry.1);
                if needs.contains_key(entry) {
                    continue;
                }
                if let Some(object) = self.entry(resources, entry.0, &entry.1) {
                    self.follow(entry.0, &object, &mut waiting);
                    needs.insert(entry.clone(), object);
                }
            }
        }
        for name in DEFAULTS.into_iter().filter(|_| has_colours) {
            if let Some(space) = self.entry(resources, b"ColorSpace", name) {
                needs.insert((b"ColorSpace", name.to_vec()), space);
            }
        }
        let mut categories: BTreeMap<&[u8], Dict> = BTreeMap::new();
        for ((category, name), object) in needs {
            let named = categories.entry(category).or_default();
            named.insert(self.view.intern(&name), object);
        }
        let mut needs = Dict::new();
        for (category, named) in categories {
            needs.insert(self.view.intern(category), Object::Dict(named));
        }
        needs
    }

    fn looks_up(&self, name: &[u8]) {
        let one = name.len().saturating_add(LOOKED_UP);
        self.looked.set(self.looked.get().saturating_add(one));
    }

    fn entry(&self, resources: &Dict, category: &[u8], name: &[u8]) -> Option<Object> {
        let named = self.view.resolve_key(resources, self.view.intern(category));
        named.as_dict()?.get(self.view.intern(name)).cloned()
    }

    /// Adds to `waiting` what `object`, which resources name in `category`, takes of them
    /// in its turn: a form, a mask's group, a cell or a font that brings none.
    fn follow(&self, category: &[u8], object: &Object, waiting: &mut Vec<Arc<Takes>>) {
        let stream = |object: &Object, is: &dyn Fn(&Dict) -> bool| {
            let stream = object.as_objref()?;
            let read = self.view.resolve(object);
            let dict = read.as_dict().filter(|dict| is(dict) && !self.brings(dict));
            dict.map(|_| self.stream(stream).0)
        };
        let found = |category| {
            self.found(category, object)
                .map(|found| Arc::clone(&found.takes))
        };
        match category {
            b"XObject" => {
                let is_form = |dict: &Dict| self.is(dict, Name::SUBTYPE, b"Form");
                waiting.extend(stream(object, &is_form));
            }
            b"Pattern" => waiting.extend(found(b"Pattern")),
            b"Font" => waiting.extend(found(b"Font")),
            b"ExtGState" => {
                waiting.extend(found(b"ExtGState"));
                let state = self.view.resolve(object);
                let key = |dict: &Dict, key: &[u8]| {
                    let key = self.view.intern(key);
                    dict.get(key).map(|object| self.view.resolve(object))
                };
                let mask = state.as_dict().and_then(|state| key(state, b"SMask"));
                let mask = mask.as_deref().and_then(Object::as_dict);
                let group = mask.and_then(|mask| mask.get(self.view.intern(b"G")));
                waiting.extend(group.and_then(|group| stream(group, &|_| true)));
            }
            _ => {}
        }
    }
}
