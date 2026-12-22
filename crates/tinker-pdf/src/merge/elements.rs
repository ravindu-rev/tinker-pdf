//! A structure tree (14.7.2) as joining it to another's asks: what its elements
//! say by names that another's have for something else, where among them another
//! document's can stand, and which of its headings say no level.
//!
//! Each object of a tree is read once, whatever names it, and the walk keeps its
//! place in a list, so a cycle ends and depth costs no stack. An element is an
//! object of its own or is written in what holds it, and is known by the object
//! it is written in and its place among the elements written there.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use tinker_pdf_cos::{
    decode_text_string, limits, Dict, Name, ObjRef, Object, Resolve, PDF_2_0_NAMESPACE,
};

use super::room::Room;
use crate::structure::{heading_level, is_namespace, read_role_map, role_in_namespace, role_of};

/// How deep in each other the `Document`s are that another document can be put
/// in the middle of.
const MAX_LEVELS: u32 = 32;

/// The last level there is a heading of (Table 335).
const MAX_HEADING: u32 = 6;

/// What an element says, in one document's names.
#[derive(Clone, Copy, Debug)]
pub(super) struct Keys {
    pub(super) c: Name,
    pub(super) id: Name,
    pub(super) k: Name,
    pub(super) lang: Name,
    mcr: Name,
    pub(super) ns: Name,
    objr: Name,
    pub(super) p: Name,
    pg: Name,
    pub(super) s: Name,
}

impl Keys {
    pub(super) fn of(view: &dyn Resolve) -> Keys {
        Keys {
            c: view.intern(b"C"),
            id: view.intern(b"ID"),
            k: view.intern(b"K"),
            lang: view.intern(b"Lang"),
            mcr: view.intern(b"MCR"),
            ns: view.intern(b"NS"),
            objr: view.intern(b"OBJR"),
            p: view.intern(b"P"),
            pg: view.intern(b"Pg"),
            s: view.intern(b"S"),
        }
    }

    /// Whether `dict`, which an element or the root holds, is an element, and
    /// not content one marks (14.7.4).
    pub(super) fn is_element(&self, view: &dyn Resolve, dict: &Dict) -> bool {
        let kind = view.resolve_key(dict, Name::TYPE).as_name();
        kind != Some(self.mcr) && kind != Some(self.objr)
    }

    /// Whether `dict` is in a namespace (ISO 32000-2 14.7.4), whose names its
    /// type is then one of.
    pub(super) fn is_in_namespace(&self, view: &dyn Resolve, dict: &Dict) -> bool {
        dict.get_ref(self.ns).is_some_and(|r| is_namespace(view, r))
    }
}

/// What an element is, as far as joining asks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Kind {
    /// No element, but content.
    #[default]
    Content,
    /// A whole document, with its namespace where that is PDF 2.0's.
    Document(Option<ObjRef>),
    /// A heading that says no level: `H`.
    Heading,
    /// One that says its own.
    Level(u8),
    Other,
}

/// A heading that says no level: which it is of the elements written in one
/// object, and the level it is of.
pub(super) type Heading = (u32, u8);

/// What of its document something in the tree is about.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Span {
    /// The first and the last page it has content on: by their numbers in what
    /// a walk makes, and by their objects' in the joined document.
    pub(super) pages: Option<(u32, u32)>,
    /// The levels of the first and of the last heading in it.
    pub(super) headings: Option<(u8, u8)>,
}

impl Span {
    /// What it and `next`, which is read after it, are about. The pages are
    /// numbers.
    fn and(self, next: Span) -> Span {
        let pages = match (self.pages, next.pages) {
            (Some(one), Some(two)) => Some((one.0.min(two.0), one.1.max(two.1))),
            (one, two) => one.or(two),
        };
        let headings = self.headings_and(next);
        Span { pages, headings }
    }

    /// It with the pages it is about, which are numbers of `pages`, said by their
    /// objects'.
    pub(super) fn on(self, pages: &[ObjRef]) -> Span {
        let page = |number: u32| pages.get(usize::try_from(number).ok()?);
        let both = self.pages.and_then(|(first, last)| {
            let (first, last) = (page(first)?, page(last)?);
            Some((first.num, last.num))
        });
        let headings = self.headings;
        Span {
            pages: both,
            headings,
        }
    }

    /// The first heading and the last of what it and `next`, which is read
    /// after it, are about.
    pub(super) fn headings_and(self, next: Span) -> Option<(u8, u8)> {
        match (self.headings, next.headings) {
            (Some((first, _)), Some((_, last))) => Some((first, last)),
            (one, two) => one.or(two),
        }
    }
}

/// One thing the root holds, or a `Document` that another document can be put
/// in the middle of.
#[derive(Debug)]
pub(super) struct Kid {
    /// As it stands there: a reference, or an element or content written there.
    pub(super) value: Object,
    pub(super) kind: Kind,
    pub(super) span: Span,
    /// What it holds, where it is a `Document` that is an object of its own.
    pub(super) within: Option<Vec<Kid>>,
    /// Whether that is `Document`s and nothing else.
    pub(super) is_set: bool,
    /// Whether it is to hold something else than it says.
    pub(super) changed: bool,
    /// The headings that say no level, where it is written there.
    pub(super) headings: Vec<Heading>,
}

impl Kid {
    pub(super) fn is_document(&self) -> bool {
        matches!(self.kind, Kind::Document(_))
    }

    /// Has it, and what is in it, say the pages it is about, which are numbers
    /// of `pages`, by their objects'.
    pub(super) fn on(&mut self, pages: &[ObjRef]) {
        self.span = self.span.on(pages);
        for kid in self.within.iter_mut().flatten() {
            kid.on(pages);
        }
    }
}

/// Which elements say a type that no namespace has a meaning for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Said {
    /// Some that are in no namespace.
    pub(super) plain: bool,
    /// Some that are in one, whose name for them it is.
    pub(super) spaced: bool,
}

/// What the elements of a document say.
#[derive(Debug, Default)]
pub(super) struct Elements {
    /// The role map (14.7.3).
    pub(super) roles: BTreeMap<Vec<u8>, Vec<u8>>,
    /// The objects that are elements, or lists of what one holds.
    pub(super) objects: HashSet<u32>,
    pub(super) types: BTreeMap<Vec<u8>, Said>,
    pub(super) classes: BTreeSet<Vec<u8>>,
    pub(super) ids: BTreeSet<Vec<u8>>,
    /// The namespaces they are in.
    pub(super) namespaces: BTreeSet<ObjRef>,
    /// What the root holds.
    pub(super) kids: Vec<Kid>,
    /// The headings that say no level, by the objects they are written in.
    pub(super) headings: BTreeMap<ObjRef, Vec<Heading>>,
    /// Whether there are headings that do.
    pub(super) is_numbered: bool,
}

impl Elements {
    /// Those of the tree `root` is the root of, in a document whose pages are
    /// `pages`, and those that something is `filed` under in its parent tree
    /// (14.7.4.4) and that the tree has not.
    pub(super) fn of(
        view: &dyn Resolve,
        root: &Dict,
        filed: &[(i64, Object)],
        pages: &[ObjRef],
        room: &Room,
    ) -> Elements {
        let mut numbers = HashMap::with_capacity(pages.len());
        for (number, page) in (0..).zip(pages) {
            numbers.entry(page.num).or_insert(number);
        }
        let mut walk = Walk {
            view,
            room,
            keys: Keys::of(view),
            pages: numbers,
            kinds: HashMap::new(),
            classes: HashSet::new(),
            open: vec![Open::default()],
            span: Span::default(),
            written: Vec::new(),
            in_tree: true,
            out: Elements {
                roles: read_role_map(view, root),
                ..Elements::default()
            },
        };
        let listed = walk.listed(root.get(walk.keys.k)).unwrap_or_default();
        let kids = listed.into_iter().map(|value| walk.kid(value, 0)).collect();
        walk.out.kids = kids;
        walk.in_tree = false;
        for (_, value) in filed {
            walk.filed(value);
        }
        let classes = walk
            .classes
            .iter()
            .filter_map(|name| view.name_bytes(*name));
        walk.out.classes = crate::sort::set(classes.map(|name| name.to_vec()));
        walk.out
    }

    /// Whether `name` is a type here: one an element says, or one the role map
    /// has.
    pub(super) fn has_type(&self, name: &[u8]) -> bool {
        let mut roles = self.roles.values();
        self.types.contains_key(name)
            || self.roles.contains_key(name)
            || roles.any(|role| role == name)
    }

    /// What all the root holds is about.
    pub(super) fn span(&self) -> Span {
        let kids = self.kids.iter();
        kids.fold(Span::default(), |span, kid| span.and(kid.span))
    }
}

/// An element the walk is in.
#[derive(Default)]
struct Open {
    /// The page its content is on where that says none itself.
    page: Option<u32>,
    /// How many of the elements around it have had their heading.
    above: u32,
    /// Whether it has had its own.
    is_headed: bool,
}

/// One step of the walk over what is written in an object.
enum Step {
    Open(Kind, Option<u32>),
    Close,
    /// An object, and whether it can be a list.
    Go(ObjRef, bool),
    Content(Option<u32>),
}

/// An object being walked over.
struct Frame {
    /// `None` for what is written in the root or in a `Document` that holds it.
    object: Option<ObjRef>,
    /// How many of the elements written in it have been met.
    met: u32,
    steps: std::vec::IntoIter<Step>,
}

/// A structure tree being read.
struct Walk<'w> {
    view: &'w dyn Resolve,
    room: &'w Room,
    keys: Keys,
    /// The number of each page.
    pages: HashMap<u32, u32>,
    /// What each type is, by the namespace of the elements that say it.
    kinds: HashMap<(Option<ObjRef>, Name), Kind>,
    classes: HashSet<Name>,
    /// The elements the walk is in, the root first.
    open: Vec<Open>,
    /// What all that was read since it was last taken is about.
    span: Span,
    /// The headings met that say no level and are written in no object.
    written: Vec<Heading>,
    /// Whether what is read is in the tree.
    in_tree: bool,
    out: Elements,
}

impl Walk<'_> {
    /// The object `r` leads to, the first time one does.
    fn enter(&mut self, mut r: ObjRef) -> Option<(ObjRef, Arc<Object>)> {
        while self.out.objects.insert(r.num) {
            let object = self.view.get(r).ok()?;
            match object.as_objref() {
                Some(next) => r = next,
                None => return Some((r, object)),
            }
        }
        None
    }

    /// What `kids` lists; `None` where it is a list that was read already.
    fn listed(&mut self, kids: Option<&Object>) -> Option<Vec<Object>> {
        let Some(kids) = kids else {
            return Some(Vec::new());
        };
        let read = self.view.resolve(kids);
        match (read.as_array(), kids.as_objref()) {
            (Some(items), Some(r)) => self.enter(r).map(|_| items.to_vec()),
            (Some(items), None) => Some(items.to_vec()),
            (None, _) if read.is_null() => Some(Vec::new()),
            (None, _) => Some(vec![kids.clone()]),
        }
    }

    /// Reads `value`, which the root holds, or a `Document` that is `depth` deep
    /// in others.
    fn kid(&mut self, mut value: Object, depth: u32) -> Kid {
        let before = std::mem::take(&mut self.span);
        let mut within = None;
        let kind = match value.as_objref() {
            Some(r) => match self.enter(r) {
                Some((at, object)) => {
                    value = Object::Ref(at);
                    let document = object.as_dict().filter(|dict| {
                        let is_open = depth < MAX_LEVELS && self.keys.is_element(self.view, dict);
                        is_open && matches!(self.kind(dict), Kind::Document(_))
                    });
                    match document {
                        Some(dict) => {
                            let kind = self.kind(dict);
                            self.says(dict);
                            self.begin(kind, self.page(dict), (Some(at), 0));
                            let listed = self.listed(dict.get(self.keys.k));
                            within = listed.map(|listed| {
                                let kids = listed.into_iter();
                                kids.map(|value| self.kid(value, depth + 1)).collect()
                            });
                            self.open.pop();
                            kind
                        }
                        None => self.read(Some(at), &object),
                    }
                }
                None => Kind::Other,
            },
            None => self.read(None, &value),
        };
        let span = std::mem::replace(&mut self.span, before);
        self.span = before.and(span);
        let holds: &[Kid] = within.as_deref().unwrap_or_default();
        Kid {
            value,
            kind,
            span,
            is_set: !holds.is_empty() && holds.iter().all(Kid::is_document),
            within,
            changed: false,
            headings: std::mem::take(&mut self.written),
        }
    }

    /// Reads the elements that something is filed under and that are not in the
    /// tree: `value` is one, or an array of them, which may be of many numbers.
    fn filed(&mut self, value: &Object) {
        let read = self.view.resolve(value);
        let listed = match (read.as_array(), value.as_objref()) {
            (Some(_), Some(r)) if !self.out.objects.insert(r.num) => &[],
            (Some(items), _) => items,
            (None, _) => std::slice::from_ref(value),
        };
        for item in listed {
            let r = item.as_objref();
            if r.is_some_and(|r| !self.out.objects.contains(&r.num)) {
                self.read(None, item);
            }
        }
    }

    /// Reads `value`, which is `object` where it is one of its own, and
    /// everything it holds, and says what it is.
    fn read(&mut self, object: Option<ObjRef>, value: &Object) -> Kind {
        let mut steps = Vec::new();
        self.steps(value, false, 0, &mut steps);
        let kind = match steps.first() {
            Some(Step::Open(kind, _)) => *kind,
            _ => Kind::Content,
        };
        let mut frames = vec![Frame {
            object,
            met: 0,
            steps: steps.into_iter(),
        }];
        while let Some(frame) = frames.last_mut() {
            match frame.steps.next() {
                Some(Step::Open(kind, page)) => {
                    let at = (frame.object, frame.met);
                    frame.met += 1;
                    self.begin(kind, page, at);
                }
                Some(Step::Close) => {
                    self.open.pop();
                }
                Some(Step::Content(page)) => {
                    let around = self.open.last().and_then(|open| open.page);
                    let pages = page.or(around).map(|page| (page, page));
                    let headings = None;
                    self.span = self.span.and(Span { pages, headings });
                }
                Some(Step::Go(r, is_list)) => {
                    if let Some((r, object)) = self.enter(r) {
                        let mut steps = Vec::new();
                        self.steps(&object, is_list, 0, &mut steps);
                        frames.push(Frame {
                            object: Some(r),
                            met: 0,
                            steps: steps.into_iter(),
                        });
                    }
                }
                None => {
                    frames.pop();
                }
            }
        }
        kind
    }

    /// Writes down the steps over `value`, which an element holds, or lists what
    /// one holds.
    fn steps(&mut self, value: &Object, is_list: bool, depth: u32, out: &mut Vec<Step>) {
        // No value a file states nests so deep (the parser's own cap).
        if depth > limits::MAX_NEST_DEPTH {
            return;
        }
        match value {
            Object::Ref(r) => out.push(Step::Go(*r, is_list)),
            Object::Array(items) if is_list => {
                for item in items {
                    self.steps(item, false, depth + 1, out);
                }
            }
            Object::Int(_) => out.push(Step::Content(None)),
            Object::Dict(dict) if self.keys.is_element(self.view, dict) => {
                let kind = self.kind(dict);
                self.says(dict);
                out.push(Step::Open(kind, self.page(dict)));
                if let Some(kids) = dict.get(self.keys.k) {
                    self.steps(kids, true, depth + 1, out);
                }
                out.push(Step::Close);
            }
            Object::Dict(dict) => out.push(Step::Content(self.page(dict))),
            _ => {}
        }
    }

    /// Begins an element, which is the one `at` of those written in an object.
    fn begin(&mut self, kind: Kind, page: Option<u32>, at: (Option<ObjRef>, u32)) {
        let (mut above, mut inherited) = (0, None);
        let mut level = None;
        if let Some(around) = self.open.last_mut() {
            if kind == Kind::Heading {
                around.is_headed = true;
                level = u8::try_from((around.above + 1).min(MAX_HEADING)).ok();
            }
            above = around.above + u32::from(around.is_headed);
            inherited = around.page;
        }
        if let (Some(level), true) = (level, self.in_tree) {
            let (object, nth) = at;
            match object {
                Some(object) => {
                    let headings = self.out.headings.entry(object).or_default();
                    headings.push((nth, level));
                }
                None => self.written.push((nth, level)),
            }
        }
        if let Kind::Level(own) = kind {
            self.out.is_numbered |= self.in_tree;
            level = Some(own);
        }
        let headings = level.map(|level| (level, level));
        let pages = None;
        self.span = self.span.and(Span { pages, headings });
        self.open.push(Open {
            page: page.or(inherited),
            above,
            is_headed: false,
        });
    }

    /// The number of the page `dict` says it is on.
    fn page(&self, dict: &Dict) -> Option<u32> {
        let page = dict.get_ref(self.keys.pg)?;
        self.pages.get(&page.num).copied()
    }

    /// Notes what else `dict`, an element, says by a name.
    fn says(&mut self, dict: &Dict) {
        let classes = self.room.read(self.view, dict.get(self.keys.c));
        let classes = match &*classes {
            Object::Array(items) => items,
            one => std::slice::from_ref(one),
        };
        let names = classes.iter().filter_map(|class| match class {
            Object::Name(name) => Some(*name),
            class => self.view.resolve(class).as_name(),
        });
        self.classes.extend(names);
        let id = self.room.read(self.view, dict.get(self.keys.id));
        if let Some(id) = id.as_string() {
            if !self.out.ids.contains(&id.bytes) {
                self.out.ids.insert(id.bytes.clone());
            }
        }
    }

    /// What `dict`, an element, is: its type as the role maps have it (14.7.3,
    /// ISO 32000-2 14.8.6.2), read as `Document::structure` reads it.
    fn kind(&mut self, dict: &Dict) -> Kind {
        let view = self.view;
        let namespace = dict.get_ref(self.keys.ns);
        let Some(said) = view.resolve_key(dict, self.keys.s).as_name() else {
            return Kind::Other;
        };
        if let Some(kind) = self.kinds.get(&(namespace, said)) {
            return *kind;
        }
        let raw = view.name_bytes(said).unwrap_or_default();
        let namespace_of_it = namespace.filter(|r| is_namespace(view, *r));
        self.out.namespaces.extend(namespace_of_it);
        let there = namespace_of_it.and_then(|r| role_in_namespace(view, &raw, r));
        let (role, lands) = match there {
            Some(role) => (role.kind, role.namespace),
            None => {
                let said = self.out.types.entry(raw.to_vec()).or_default();
                said.plain |= namespace_of_it.is_none();
                said.spaced |= namespace_of_it.is_some();
                (role_of(&self.out.roles, &raw).0.to_vec(), namespace_of_it)
            }
        };
        let kind = match &role[..] {
            b"Document" => {
                let uri = |r: ObjRef| uri_of(view, r, self.room);
                let newer = |r: &ObjRef| uri(*r).as_deref() == Some(PDF_2_0_NAMESPACE);
                Kind::Document(lands.filter(newer))
            }
            b"H" => Kind::Heading,
            role => heading_level(role).map_or(Kind::Other, Kind::Level),
        };
        self.kinds.insert((namespace, said), kind);
        kind
    }
}

/// What the namespace `r` is called (ISO 32000-2 Table 356).
pub(super) fn uri_of(view: &dyn Resolve, r: ObjRef, room: &Room) -> Option<String> {
    let namespace = view.get(r).ok()?;
    let uri = room.read(view, namespace.as_dict()?.get(view.intern(b"NS")));
    uri.as_string().map(|uri| decode_text_string(&uri.bytes))
}

/// `value`, an element or a list of what one holds, with `rule` put to each
/// element written in it, in the order a walk meets them; `None` where every one
/// stays.
pub(super) fn each_element(
    view: &dyn Resolve,
    keys: &Keys,
    value: &Object,
    rule: &mut dyn FnMut(&Dict) -> Option<Dict>,
) -> Option<Object> {
    fn within(
        (view, keys): (&dyn Resolve, &Keys),
        value: &Object,
        is_list: bool,
        depth: u32,
        rule: &mut dyn FnMut(&Dict) -> Option<Dict>,
    ) -> Option<Object> {
        if depth > limits::MAX_NEST_DEPTH {
            return None;
        }
        match value {
            Object::Array(items) if is_list => {
                let mut new: Option<Vec<Object>> = None;
                for (at, item) in items.iter().enumerate() {
                    if let Some(element) = within((view, keys), item, false, depth + 1, rule) {
                        let new = new.get_or_insert_with(|| items.clone());
                        if let Some(item) = new.get_mut(at) {
                            *item = element;
                        }
                    }
                }
                new.map(Object::Array)
            }
            Object::Dict(dict) if keys.is_element(view, dict) => {
                let own = rule(dict);
                let kids = dict.get(keys.k);
                let kids = kids.and_then(|kids| within((view, keys), kids, true, depth + 1, rule));
                let Some(kids) = kids else {
                    return own.map(Object::Dict);
                };
                let mut dict = own.unwrap_or_else(|| dict.clone());
                dict.insert(keys.k, kids);
                Some(Object::Dict(dict))
            }
            _ => None,
        }
    }
    within((view, keys), value, true, 0, rule)
}
