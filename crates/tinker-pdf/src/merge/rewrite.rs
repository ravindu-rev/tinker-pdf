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
//! - A page says the template it was made from by the template's name (12.7.6),
//!   and a rendition says its own for scripts to find it by (Table 266).

use std::cell::Cell;
use std::collections::HashMap;
use std::sync::Arc;

use tinker_pdf_cos::{decode_text_string, limits, Dict, Name, ObjRef, Object, PdfString, Resolve};

use super::names::Sayings;

/// The names read here, in one document's table.
struct Keys {
    d: Name,
    dest: Name,
    /// The child of a file, in a target, and the parent: `/C` and `/P`.
    child: Name,
    f: Name,
    go_to: Name,
    go_to_e: Name,
    mr: Name,
    n: Name,
    open_action: Name,
    p: Name,
    r: Name,
    s: Name,
    sr: Name,
    struct_parent: Name,
    struct_parents: Name,
    t: Name,
    template: Name,
}

/// What a document's names are called in the joined one.
#[derive(Debug)]
pub(super) struct Called {
    pub(super) dests: Sayings,
    /// Whether the destinations it names by name objects are ones a string
    /// names here: the dictionary of those had no room for them.
    pub(super) dests_by_string: bool,
    pub(super) files: Sayings,
    /// Those of its renditions that are called something else, by the text of
    /// what they were called.
    pub(super) renditions: HashMap<String, Vec<u8>>,
    /// Those of its templates and named pages, as a name object says each.
    pub(super) templates: HashMap<Vec<u8>, Vec<u8>>,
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
    /// Whether they are the document's own, which stay where they are, and not
    /// a source's, which are about to be copied.
    own: bool,
    /// The document's pages, by number.
    pages: Arc<[ObjRef]>,
    pub(super) called: Called,
}

/// The way a go-to-embedded action goes from the document it is in to the file
/// it goes to (12.6.4.4).
struct Way {
    /// The targets it passes, outermost first, each with whether it is a file
    /// embedded in that document.
    targets: Vec<(Dict, bool)>,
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
    /// whose names are called as `called` has them: the document's `own`, or a
    /// source's.
    pub(super) fn new<R: Resolve + ?Sized>(
        view: &R,
        own: bool,
        pages: Arc<[ObjRef]>,
        called: Called,
    ) -> Rewriting {
        let name = |bytes: &[u8]| view.intern(bytes);
        Rewriting {
            keys: Keys {
                d: name(b"D"),
                dest: name(b"Dest"),
                child: name(b"C"),
                f: name(b"F"),
                go_to: name(b"GoTo"),
                go_to_e: name(b"GoToE"),
                mr: name(b"MR"),
                n: name(b"N"),
                open_action: name(b"OpenAction"),
                p: name(b"P"),
                r: name(b"R"),
                s: name(b"S"),
                sr: name(b"SR"),
                struct_parent: name(b"StructParent"),
                struct_parents: name(b"StructParents"),
                t: name(b"T"),
                template: name(b"TemplateInstantiated"),
            },
            own,
            pages,
            called,
        }
    }

    /// `object` as the joined document is to have it; `None` where that is as it
    /// stands. A stream is answered for by its dictionary.
    pub(super) fn object<R: Resolve + ?Sized>(&self, view: &R, object: &Object) -> Option<Object> {
        rewritten(object, 0, &|dict, key, value| {
            let keys = &self.keys;
            let is = |value: Option<Object>| value.map_or(Entry::Stays, Entry::Is);
            if key == keys.dest
                || key == keys.open_action
                || (key == keys.d && self.does(view, dict, keys.go_to))
            {
                return is(self.destination(view, value));
            }
            if let Some(said) = self.embedded(view, dict, key, &as_it_is) {
                return is((said.value != *value).then_some(said.value));
            }
            if key == keys.template {
                return is(self.template(view, value));
            }
            if key == keys.n && (self.does(view, dict, keys.mr) || self.does(view, dict, keys.sr)) {
                return is(self.rendition(view, value));
            }
            if !self.own && (key == keys.struct_parent || key == keys.struct_parents) {
                return Entry::Goes;
            }
            Entry::Stays
        })
    }

    /// What a name stands for in the tables of destinations, as the joined
    /// document is to have it: a destination, or a dictionary whose `/D` is one
    /// (12.3.2.3).
    pub(super) fn named<R: Resolve + ?Sized>(&self, view: &R, value: &Object) -> Option<Object> {
        let read = view.resolve(value);
        let Some(dict) = read.as_dict() else {
            return self.destination(view, value);
        };
        let there = self.destination(view, dict.get(self.keys.d)?)?;
        let mut dict = dict.clone();
        dict.insert(self.keys.d, there);
        Some(Object::Dict(dict))
    }

    /// Whether `object` says a page of its document by a number it cannot say
    /// otherwise.
    pub(super) fn counts_pages<R: Resolve + ?Sized>(&self, view: &R, object: &Object) -> bool {
        let found = Cell::new(false);
        rewritten(object, 0, &|dict, key, _| {
            if (self.embedded(view, dict, key, &as_it_is)).is_some_and(|said| said.counts) {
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
            let said = self.embedded(view, dict, key, now);
            let said = said.filter(|said| said.counts);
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
        let read = view.resolve(value);
        let Some(items) = read.as_array() else {
            return self.destination_named(view, &read);
        };
        let number = usize::try_from(items.first()?.as_int()?).ok()?;
        let mut items = items.to_vec();
        *items.first_mut()? = self
            .pages
            .get(number)
            .map_or(Object::Null, |page| Object::Ref(*page));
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
        let name = view.resolve(value).as_name()?;
        let new = self.called.templates.get(&*view.name_bytes(name)?)?;
        Some(Object::Name(view.intern(new)))
    }

    /// What a rendition says it is called, where it is one that is called
    /// something else here.
    fn rendition<R: Resolve + ?Sized>(&self, view: &R, value: &Object) -> Option<Object> {
        let name = view.resolve(value);
        let name = name.as_string()?;
        let renditions = &self.called.renditions;
        let new = renditions.get(&decode_text_string(&name.bytes))?;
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
        let mut next = view.resolve(dict.get(keys.t)?);
        while let Some(target) = next.as_dict() {
            // One that comes round to itself ends nowhere.
            if targets.len() >= limits::MAX_RESOLVE_DEPTH as usize {
                return None;
            }
            let relation = view.resolve_key(target, keys.r).as_name();
            let child = relation == Some(keys.child);
            targets.push((target.clone(), child && down == Some(0)));
            down = down.and_then(|down| match relation {
                _ if child => Some(down + 1),
                Some(relation) if relation == keys.p => down.checked_sub(1),
                _ => None,
            });
            let target = view.resolve_key(target, keys.t);
            next = target;
        }
        Some(Way {
            back: down == Some(0) && !targets.is_empty(),
            targets,
        })
    }

    /// What `key` of `dict` says of the document it is in, where `dict` goes to
    /// an embedded file: the names of a file, of a destination and of where a
    /// file is attached, as they are called here, and pages by their numbers,
    /// which `now` gives.
    fn embedded<R: Resolve + ?Sized>(
        &self,
        view: &R,
        dict: &Dict,
        key: Name,
        now: &dyn Fn(usize) -> i64,
    ) -> Option<Said> {
        let keys = &self.keys;
        if key != keys.t && key != keys.d {
            return None;
        }
        let way = self.way(view, dict)?;
        let numbered = |value: &Object| usize::try_from(value.as_int()?).ok().map(now);
        if key == keys.d {
            let read = view.resolve(dict.get(key).filter(|_| way.back)?);
            let Some(items) = read.as_array() else {
                let value = self.destination_named(view, &read)?;
                return Some(Said {
                    value,
                    counts: false,
                });
            };
            let number = numbered(items.first()?)?;
            let mut items = items.to_vec();
            *items.first_mut()? = Object::Int(number);
            return Some(Said {
                value: Object::Array(items),
                counts: true,
            });
        }

        let (mut counts, mut says) = (false, false);
        let mut within: Option<Dict> = None;
        for (mut target, here) in way.targets.into_iter().rev() {
            if here {
                let file = view.resolve_key(&target, keys.n);
                let file = file.as_string();
                if let Some(file) = file.and_then(|name| renamed(name, &self.called.files)) {
                    target.insert(keys.n, file);
                    says = true;
                }
                let page = view.resolve_key(&target, keys.p);
                if let Some(number) = numbered(&page) {
                    target.insert(keys.p, Object::Int(number));
                    counts = true;
                } else if let Some(name) = self.destination_named(view, &page) {
                    target.insert(keys.p, name);
                    says = true;
                }
            }
            if let Some(within) = within {
                target.insert(keys.t, Object::Dict(within));
            }
            within = Some(target);
        }
        let value = Object::Dict(within.filter(|_| counts || says)?);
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
