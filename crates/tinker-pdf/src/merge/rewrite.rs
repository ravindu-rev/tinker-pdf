//! What an object of one document is to say in the joined one, where that is
//! not what it says.
//!
//! An object names another by reference, which a graft map renumbers; what is
//! read here is what it says by a **number** or a **name** that means something
//! only in its own document. Dictionaries are known by the entries the standard
//! gives them, so nothing has to be found first: an object is asked as it is
//! copied.
//!
//! - A destination says its page by reference (12.3.2.2), and a producer that
//!   wrote the page's number is read all the same. Here it says the page. One
//!   that is a name (12.3.2.3) says what the name is called here.
//! - The target of a go-to-embedded action says the page a file is attached on
//!   by its number and has no other way to but a name (12.6.4.4), so it is given
//!   its number once every page has come.
//! - A place in the structure's parent tree (14.7.4.4) is an entry of that tree
//!   and of no other's.
//! - A structure element says its type, its classes and its identifier by their
//!   names (14.7.2), and a table's cell its headers by their identifiers
//!   (14.8.5.7).
//! - A page says the template it was made from by the template's name (12.7.6),
//!   and a rendition says its own for scripts to find it by (Table 266).
//! - An action that goes to an article thread says it by reference, by its number
//!   in the document's list of them or by its title (12.6.4.6), of which only the
//!   first is no other document's here.
//! - What handles a requirement of the document is a script it opens with, by that
//!   script's name (12.10.2).
//! - A default appearance says the font, the colour space, the pattern and the
//!   graphics state it draws with by their names in the form's default
//!   resources (12.7.3.3).
//! - An action that hides, sends or resets fields, and what locks them once a
//!   field is signed, say them by their names (12.6.4.10, 12.7.5, 12.7.4.5).

use std::cell::Cell;
use std::collections::HashMap;
use std::sync::Arc;

use tinker_pdf_cos::{decode_text_string, limits, Dict, Name, ObjRef, Object, PdfString, Resolve};

use super::catalog::Threads;
use super::forms;
use super::names::{each_said, Sayings};
use super::room::Room;
use super::scripts::Scripts;
use super::structure;

/// The names read here, in one document's table.
struct Keys {
    action: Name,
    d: Name,
    da: Name,
    dest: Name,
    /// The child of a file, in a target, and the parent: `/C` and `/P`.
    child: Name,
    f: Name,
    fields: Name,
    go_to: Name,
    go_to_e: Name,
    headers: Name,
    hide: Name,
    js: Name,
    mr: Name,
    n: Name,
    o: Name,
    open_action: Name,
    p: Name,
    r: Name,
    reset_form: Name,
    s: Name,
    script: Name,
    sd: Name,
    sr: Name,
    struct_parent: Name,
    struct_parents: Name,
    submit_form: Name,
    t: Name,
    table: Name,
    template: Name,
    thread: Name,
}

/// What a document's names are called in the joined one.
#[derive(Debug, Default)]
pub(super) struct Called {
    pub(super) dests: Sayings,
    /// Whether the destinations it names by name objects are ones a string
    /// names here: the dictionary of those had no room for them.
    pub(super) dests_by_string: bool,
    pub(super) files: Sayings,
    /// Those of its renditions that are called something else, by the text of
    /// what they were called.
    pub(super) renditions: HashMap<String, Vec<u8>>,
    /// Those of the scripts it opens with, in the same way.
    pub(super) handlers: HashMap<String, Vec<u8>>,
    /// Those of its templates and named pages, as a name object says each.
    pub(super) templates: HashMap<Vec<u8>, Vec<u8>>,
    /// Those of its form, and what its fields say here.
    pub(super) form: forms::Called,
    /// Those of its structure, and the numbers it files things under.
    pub(super) structure: structure::Called,
    /// Its article threads, once they are read.
    pub(super) threads: Option<Threads>,
    /// Its scripts, which are read for the names they say.
    pub(super) scripts: Scripts,
}

/// Whose objects are read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Whose {
    /// A source's, which are about to be copied.
    Source,
    /// The document's own, which stay where they are.
    Own {
        /// Whether its pages are about to have other numbers. Where they are not,
        /// what says one by its number goes on doing so.
        moves: bool,
    },
}

/// What becomes of an entry of a dictionary.
enum Entry {
    /// It stays, and what is written in it is read in turn.
    Stays,
    /// It has this value.
    Is(Object),
    /// It is left out.
    Goes,
}

/// What one document's objects are to say in a joined one.
pub(super) struct Rewriting {
    keys: Keys,
    whose: Whose,
    /// The document's pages, by number.
    pages: Arc<[ObjRef]>,
    pub(super) called: Called,
    room: Room,
}

/// The way a go-to-embedded action goes from the document it is in to the file
/// it goes to (12.6.4.4).
struct Way {
    /// The targets it passes, outermost first, each with whether it is a file
    /// embedded in that document.
    targets: Vec<(Arc<Object>, bool)>,
    /// Whether it ends in that document again, so that the destination is one
    /// of it.
    back: bool,
}

/// What an entry of a go-to-embedded action says of the document it is in.
struct Said {
    /// The entry, written where its action is, so that the action is what holds
    /// the number.
    value: Object,
    /// Whether it says a page by its number.
    counts: bool,
}

/// The number a page has in its own document.
fn as_it_is(number: usize) -> i64 {
    i64::try_from(number).unwrap_or(i64::MAX)
}

impl Rewriting {
    /// What the objects `view` reads are to say, whose pages are `pages` and
    /// whose names are called as `called` has them. As much of that is written as
    /// there is `room` for.
    pub(super) fn new<R: Resolve + ?Sized>(
        view: &R,
        whose: Whose,
        pages: Arc<[ObjRef]>,
        called: Called,
        room: Room,
    ) -> Rewriting {
        let name = |bytes: &[u8]| view.intern(bytes);
        Rewriting {
            keys: Keys {
                action: name(b"Action"),
                d: name(b"D"),
                da: name(b"DA"),
                dest: name(b"Dest"),
                child: name(b"C"),
                f: name(b"F"),
                fields: name(b"Fields"),
                go_to: name(b"GoTo"),
                go_to_e: name(b"GoToE"),
                headers: name(b"Headers"),
                hide: name(b"Hide"),
                js: name(b"JS"),
                mr: name(b"MR"),
                n: name(b"N"),
                o: name(b"O"),
                open_action: name(b"OpenAction"),
                p: name(b"P"),
                r: name(b"R"),
                reset_form: name(b"ResetForm"),
                s: name(b"S"),
                script: name(b"Script"),
                sd: name(b"SD"),
                sr: name(b"SR"),
                struct_parent: name(b"StructParent"),
                struct_parents: name(b"StructParents"),
                submit_form: name(b"SubmitForm"),
                t: name(b"T"),
                table: name(b"Table"),
                template: name(b"TemplateInstantiated"),
                thread: name(b"Thread"),
            },
            whose,
            pages,
            called,
            room,
        }
    }

    /// Whether a page that is said by its number goes on being said so.
    fn keeps_numbers(&self) -> bool {
        self.whose == (Whose::Own { moves: false })
    }

    /// Whether there was more that says something else here than there was room
    /// for, which then says what it said.
    pub(super) fn is_cut(&self) -> bool {
        self.room.is_spent()
    }

    /// Whether there is room for `value`, one of many made of what they share.
    pub(super) fn affords(&self, value: &Object) -> bool {
        self.room.take(value)
    }

    /// `object`, which is `r` there where it is not written in another, as the
    /// joined document is to have it; `None` where that is as it stands. A stream
    /// is answered for by its dictionary.
    pub(super) fn object<R: Resolve>(
        &self,
        view: &R,
        r: Option<ObjRef>,
        object: &Object,
    ) -> Option<Object> {
        let keys = &self.keys;
        let new = rewritten(object, 0, &|dict, key, value| {
            if key == keys.struct_parent || key == keys.struct_parents {
                return self.filed(&self.read(view, value));
            }
            if key == keys.js {
                self.called.scripts.read(view, value);
            }
            if self.is_cut() {
                return Entry::Stays;
            }
            let new = self.entry(view, dict, key, value);
            let new = new.filter(|new| self.room.take(new));
            new.map_or(Entry::Stays, Entry::Is)
        });
        // What a field or an element is told to say is what is said here already.
        let said = new.as_ref().unwrap_or(object);
        let told = r.and_then(|r| {
            let (form, structure) = (&self.called.form, &self.called.structure);
            let told = form.told(view, r, said, &self.room);
            told.or_else(|| structure.told(view, r, said, &self.room))
        });
        told.or(new)
    }

    /// `value`, an element of the structure that is written in what holds it, or
    /// a list of what one holds, as the joined document is to have it.
    pub(super) fn element(&self, view: &dyn Resolve, value: &Object) -> Option<Object> {
        self.called.structure.elements(view, value, &self.room)
    }

    /// What becomes of `number`, which something says it is filed under in the
    /// parent tree of its document.
    fn filed(&self, number: &Object) -> Entry {
        let structure = &self.called.structure;
        if matches!(self.whose, Whose::Own { .. }) {
            if let Some(number) = number.as_int() {
                structure.state(number);
            }
            return Entry::Stays;
        }
        let number = number.as_int().and_then(|number| structure.number(number));
        number.map_or(Entry::Goes, |number| Entry::Is(Object::Int(number)))
    }

    /// `value` as `view` has it, read as [`Room::read`] does.
    fn read<R: Resolve + ?Sized>(&self, view: &R, value: &Object) -> Arc<Object> {
        self.room.read(view, Some(value))
    }

    /// What `key` of `dict`, which is `value`, is to say here where that is not
    /// what it says.
    fn entry<R: Resolve + ?Sized>(
        &self,
        view: &R,
        dict: &Dict,
        key: Name,
        value: &Object,
    ) -> Option<Object> {
        let keys = &self.keys;
        if key == keys.dest
            || key == keys.open_action
            || (key == keys.d && self.does(view, dict, keys.go_to))
        {
            return self.destination(view, value);
        }
        if let Some(said) = self.embedded(view, dict, key, Some(&as_it_is)) {
            let is_new = !self.keeps_numbers() && said.value != *value;
            return is_new.then_some(said.value);
        }
        if key == keys.template {
            return self.template(view, value);
        }
        if key == keys.n && (self.does(view, dict, keys.mr) || self.does(view, dict, keys.sr)) {
            return self.titled(view, value, &self.called.renditions);
        }
        if key == keys.script && self.does(view, dict, keys.js) {
            return self.titled(view, value, &self.called.handlers);
        }
        // One with an `/F` goes to a thread of that file.
        if key == keys.d && self.does(view, dict, keys.thread) && !dict.contains_key(keys.f) {
            let threads = self.called.threads.as_ref()?;
            return threads.called(&self.read(view, value));
        }
        if key == keys.da {
            return self.called.form.appearance(&self.read(view, value));
        }
        let structure = &self.called.structure;
        if key == keys.headers && view.resolve_key(dict, keys.o).as_name() == Some(keys.table) {
            let said = self.read(view, value);
            return each_said(&said, &|id| self.read(view, id), &|id| structure.id(id));
        }
        if key == keys.sd && self.way(view, dict).is_some_and(|way| way.back) {
            // Out of a file, the element is said by its identifier.
            let said = self.read(view, value);
            let mut items = said.as_array()?.to_vec();
            let id = items.first_mut()?;
            *id = structure.id(&self.read(view, id))?;
            return Some(Object::Array(items));
        }
        let says_fields = match key {
            _ if key == keys.t => self.does(view, dict, keys.hide),
            _ if key == keys.fields => {
                let kind = view.resolve_key(dict, keys.s).as_name();
                kind.is_some_and(|kind| kind == keys.submit_form || kind == keys.reset_form)
                    || view.resolve_key(dict, keys.action).as_name().is_some()
            }
            _ => false,
        };
        if says_fields {
            let said = self.read(view, value);
            let form = &self.called.form;
            return form.said(&said, &|item| self.read(view, item));
        }
        None
    }

    /// What a name stands for in the tables of destinations, as the joined
    /// document is to have it: a destination, or a dictionary whose `/D` is one
    /// (12.3.2.3).
    pub(super) fn named<R: Resolve + ?Sized>(&self, view: &R, value: &Object) -> Option<Object> {
        if self.is_cut() {
            return None;
        }
        let read = view.resolve(value);
        let new = match read.as_dict() {
            Some(dict) => {
                let there = self.destination(view, dict.get(self.keys.d)?)?;
                let mut dict = dict.clone();
                dict.insert(self.keys.d, there);
                Object::Dict(dict)
            }
            None => self.destination(view, value)?,
        };
        Some(new).filter(|new| self.room.take(new))
    }

    /// Whether `object` says a page of its document by a number it cannot say
    /// otherwise, and which may have to be another here.
    pub(super) fn counts_pages<R: Resolve + ?Sized>(&self, view: &R, object: &Object) -> bool {
        let found = Cell::new(false);
        rewritten(object, 0, &|dict, key, _| {
            if (self.embedded(view, dict, key, None)).is_some_and(|said| said.counts) {
                found.set(true);
            }
            Entry::Stays
        });
        found.get()
    }

    /// `object`, a copy of one that counts pages, with each number as `now` has
    /// it.
    pub(super) fn recounted<R: Resolve + ?Sized>(
        &self,
        view: &R,
        object: &Object,
        now: &dyn Fn(usize) -> i64,
    ) -> Option<Object> {
        rewritten(object, 0, &|dict, key, _| {
            if self.is_cut() {
                return Entry::Stays;
            }
            let said = self.embedded(view, dict, key, Some(now));
            let said = said.filter(|said| said.counts && self.room.take(&said.value));
            said.map_or(Entry::Stays, |said| Entry::Is(said.value))
        })
    }

    /// Whether `dict` is an action, or a rendition, of the kind `kind` (12.6.2).
    fn does<R: Resolve + ?Sized>(&self, view: &R, dict: &Dict, kind: Name) -> bool {
        view.resolve_key(dict, self.keys.s).as_name() == Some(kind)
    }

    /// A destination that says its page by a number, saying the page; one that
    /// says a number no page has says none; and one that is a name, as the name
    /// is called here.
    fn destination<R: Resolve + ?Sized>(&self, view: &R, value: &Object) -> Option<Object> {
        let read = self.read(view, value);
        let Some(items) = read.as_array() else {
            return self.destination_named(view, &read);
        };
        let number = view.resolve(items.first()?).as_int()?;
        let page = self.pages.get(usize::try_from(number).ok()?);
        if page.is_some() && self.keeps_numbers() {
            return None;
        }
        let mut items = items.to_vec();
        *items.first_mut()? = page.map_or(Object::Null, |page| Object::Ref(*page));
        Some(Object::Array(items))
    }

    /// The name of a destination, `value`, as it is called here.
    fn destination_named<R: Resolve + ?Sized>(&self, view: &R, value: &Object) -> Option<Object> {
        let dests = &self.called.dests;
        match value {
            Object::String(name) => renamed(name, dests),
            Object::Name(name) => {
                let bytes = view.name_bytes(*name)?;
                let new = dests.called(&bytes);
                if self.called.dests_by_string && dests.names(&bytes) {
                    let name = new.unwrap_or_else(|| bytes.to_vec());
                    return Some(Object::String(PdfString::literal(name)));
                }
                new.map(|new| Object::Name(view.intern(&new)))
            }
            _ => None,
        }
    }

    /// The template a page says it was made from, as it is called here.
    fn template<R: Resolve + ?Sized>(&self, view: &R, value: &Object) -> Option<Object> {
        let name = self.read(view, value).as_name()?;
        let new = self.called.templates.get(&*view.name_bytes(name)?)?;
        Some(Object::Name(view.intern(new)))
    }

    /// The name `value`, by the text it is, where `called` has something else for
    /// it.
    fn titled<R: Resolve + ?Sized>(
        &self,
        view: &R,
        value: &Object,
        called: &HashMap<String, Vec<u8>>,
    ) -> Option<Object> {
        let name = self.read(view, value);
        let name = name.as_string()?;
        let new = called.get(&decode_text_string(&name.bytes))?;
        Some(Object::String(PdfString {
            bytes: new.clone(),
            hex: name.hex,
        }))
    }

    /// The way `dict` goes, where it goes to an embedded file from the document
    /// it is in: one with an `/F` goes from that file.
    fn way<R: Resolve + ?Sized>(&self, view: &R, dict: &Dict) -> Option<Way> {
        let keys = &self.keys;
        if dict.contains_key(keys.f) || !self.does(view, dict, keys.go_to_e) {
            return None;
        }
        let mut targets = Vec::new();
        // How many files down from the document it is, once and for as long as
        // it has not left it upwards.
        let mut down = Some(0_u32);
        let mut next = self.read(view, dict.get(keys.t)?);
        while let Some(target) = next.as_dict() {
            // One that comes round to itself ends nowhere.
            if targets.len() >= limits::MAX_RESOLVE_DEPTH as usize {
                return None;
            }
            let relation = view.resolve_key(target, keys.r).as_name();
            let child = relation == Some(keys.child);
            let here = child && down == Some(0);
            down = down.and_then(|down| match relation {
                _ if child => Some(down + 1),
                Some(relation) if relation == keys.p => down.checked_sub(1),
                _ => None,
            });
            let further = self.room.read(view, target.get(keys.t));
            targets.push((std::mem::replace(&mut next, further), here));
        }
        Some(Way {
            back: down == Some(0) && !targets.is_empty(),
            targets,
        })
    }

    /// What `key` of `dict` says of the document it is in, where `dict` goes to
    /// an embedded file: the names of a file, of a destination and of where a
    /// file is attached, as they are called here, and pages by their numbers,
    /// which `now` gives. Without one, only whether it says a page so is asked.
    fn embedded<R: Resolve + ?Sized>(
        &self,
        view: &R,
        dict: &Dict,
        key: Name,
        now: Option<&dyn Fn(usize) -> i64>,
    ) -> Option<Said> {
        let keys = &self.keys;
        if key != keys.t && key != keys.d {
            return None;
        }
        let way = self.way(view, dict)?;
        let numbered = |value: &Object| {
            let number = usize::try_from(view.resolve(value).as_int()?).ok()?;
            if now.is_none() && self.keeps_numbers() && number < self.pages.len() {
                return None;
            }
            Some(now.map_or(0, |now| now(number)))
        };
        if key == keys.d {
            let read = self.read(view, dict.get(key).filter(|_| way.back)?);
            let Some(items) = read.as_array() else {
                let value = self.destination_named(view, &read)?;
                return Some(Said {
                    value,
                    counts: false,
                });
            };
            let number = numbered(items.first()?)?;
            let mut items = match now {
                Some(_) => items.to_vec(),
                None => vec![Object::Null],
            };
            *items.first_mut()? = Object::Int(number);
            return Some(Said {
                value: Object::Array(items),
                counts: true,
            });
        }

        let mut counts = false;
        let mut new: Vec<Vec<(Name, Object)>> = Vec::with_capacity(way.targets.len());
        for (target, here) in &way.targets {
            let mut said = Vec::new();
            if let Some(target) = target.as_dict().filter(|_| *here) {
                let file = self.room.read(view, target.get(keys.n));
                let file = file.as_string();
                let file = file.and_then(|name| renamed(name, &self.called.files));
                said.extend(file.map(|file| (keys.n, file)));
                let page = self.room.read(view, target.get(keys.p));
                let number = numbered(&page).map(Object::Int);
                counts |= number.is_some();
                let page = number.or_else(|| self.destination_named(view, &page));
                said.extend(page.map(|page| (keys.p, page)));
            }
            new.push(said);
        }
        if new.iter().all(Vec::is_empty) {
            return None;
        }
        let mut within = None;
        if now.is_some() {
            for ((target, _), said) in way.targets.iter().zip(new).rev() {
                let mut target = target.as_dict().cloned().unwrap_or_default();
                for (key, value) in said {
                    target.insert(key, value);
                }
                if let Some(within) = within {
                    target.insert(keys.t, Object::Dict(within));
                }
                within = Some(target);
            }
        }
        let value = within.map_or(Object::Null, Object::Dict);
        Some(Said { value, counts })
    }
}

/// `name`, written as it is, as it is called here.
fn renamed(name: &PdfString, called: &Sayings) -> Option<Object> {
    let bytes = called.called(&name.bytes)?;
    let hex = name.hex;
    Some(Object::String(PdfString { bytes, hex }))
}

/// `value` with `rule` put to each entry of each dictionary written in it, the
/// outermost first; `None` where every one stays.
fn rewritten(
    value: &Object,
    depth: u32,
    rule: &dyn Fn(&Dict, Name, &Object) -> Entry,
) -> Option<Object> {
    // No value a file states nests so deep (the parser's own cap).
    if depth > limits::MAX_NEST_DEPTH {
        return None;
    }
    if let Object::Array(items) = value {
        let mut out: Option<Vec<Object>> = None;
        for (at, item) in items.iter().enumerate() {
            if let Some(new) = rewritten(item, depth + 1, rule) {
                let out = out.get_or_insert_with(|| items.clone());
                if let Some(item) = out.get_mut(at) {
                    *item = new;
                }
            }
        }
        return out.map(Object::Array);
    }
    let dict = value.as_dict()?;
    let mut out: Option<Dict> = None;
    for (at, (key, value)) in dict.iter().enumerate() {
        let entry = match rule(dict, *key, value) {
            Entry::Stays => rewritten(value, depth + 1, rule).map_or(Entry::Stays, Entry::Is),
            entry => entry,
        };
        if out.is_none() && matches!(entry, Entry::Stays) {
            continue;
        }
        let out = out.get_or_insert_with(|| {
            let mut out = Dict::with_capacity(dict.len());
            for (key, value) in dict.iter().take(at) {
                out.insert(*key, value.clone());
            }
            out
        });
        match entry {
            Entry::Stays => out.insert(*key, value.clone()),
            Entry::Is(value) => out.insert(*key, value),
            Entry::Goes => false,
        };
    }
    out.map(Object::Dict)
}
