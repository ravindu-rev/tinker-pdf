//! What an object of one document is to say in the joined one, where that is
//! not what it says.
//!
//! An object names another by reference, which a graft map renumbers; what is
//! read here is what it says by a **number** that means something only in its
//! own document. Dictionaries are known by the entries the standard gives them,
//! so nothing has to be found first: an object is asked as it is copied.
//!
//! - A destination says its page by reference (12.3.2.2), and a producer that
//!   wrote the page's number is read all the same. Here it says the page.
//! - The target of a go-to-embedded action says the page a file is attached on
//!   by its number and has no other way to (12.6.4.4), so it is given its
//!   number once every page has come.
//! - A place in the structure's parent tree (14.7.4.4) is an entry of that tree
//!   and of no other's.

use std::cell::Cell;
use std::sync::Arc;

use tinker_pdf_cos::{limits, Dict, Name, ObjRef, Object, Resolve};

/// The names read here, in one document's table.
struct Keys {
    d: Name,
    dest: Name,
    embedded_child: Name,
    f: Name,
    go_to: Name,
    go_to_e: Name,
    open_action: Name,
    p: Name,
    r: Name,
    s: Name,
    struct_parent: Name,
    struct_parents: Name,
    t: Name,
}

/// Whose objects are read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Whose {
    /// A source's, which are about to be copied.
    Source,
    /// The document's own, which stay where they are.
    Own,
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
}

impl Rewriting {
    /// What the objects `view` reads are to say, whose pages are `pages`.
    pub(super) fn new<R: Resolve + ?Sized>(
        view: &R,
        whose: Whose,
        pages: Arc<[ObjRef]>,
    ) -> Rewriting {
        let name = |bytes: &[u8]| view.intern(bytes);
        Rewriting {
            keys: Keys {
                d: name(b"D"),
                dest: name(b"Dest"),
                embedded_child: name(b"C"),
                f: name(b"F"),
                go_to: name(b"GoTo"),
                go_to_e: name(b"GoToE"),
                open_action: name(b"OpenAction"),
                p: name(b"P"),
                r: name(b"R"),
                s: name(b"S"),
                struct_parent: name(b"StructParent"),
                struct_parents: name(b"StructParents"),
                t: name(b"T"),
            },
            whose,
            pages,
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
            if self.is_target(view, dict, key) {
                return is(self.target_in_place(view, value));
            }
            if self.whose == Whose::Source
                && (key == keys.struct_parent || key == keys.struct_parents)
            {
                return Entry::Goes;
            }
            Entry::Stays
        })
    }

    /// Whether `object` says a page of its document by a number it cannot say
    /// otherwise.
    pub(super) fn counts_pages<R: Resolve + ?Sized>(&self, view: &R, object: &Object) -> bool {
        let found = Cell::new(false);
        rewritten(object, 0, &|dict, key, value| {
            if self.is_target(view, dict, key) && self.counted(view, value).is_some() {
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
        rewritten(object, 0, &|dict, key, value| {
            if !self.is_target(view, dict, key) {
                return Entry::Stays;
            }
            let Some((mut target, number)) = self.counted(view, value) else {
                return Entry::Stays;
            };
            target.insert(self.keys.p, Object::Int(now(number)));
            Entry::Is(Object::Dict(target))
        })
    }

    /// Whether `dict` is an action of the kind `kind` (12.6.2).
    fn does<R: Resolve + ?Sized>(&self, view: &R, dict: &Dict, kind: Name) -> bool {
        view.resolve_key(dict, self.keys.s).as_name() == Some(kind)
    }

    /// A destination that says its page by a number, saying the page; one that
    /// says a number no page has says none.
    fn destination<R: Resolve + ?Sized>(&self, view: &R, value: &Object) -> Option<Object> {
        let read = view.resolve(value);
        let items = read.as_array()?;
        let number = usize::try_from(items.first()?.as_int()?).ok()?;
        let mut items = items.to_vec();
        *items.first_mut()? = self
            .pages
            .get(number)
            .map_or(Object::Null, |page| Object::Ref(*page));
        Some(Object::Array(items))
    }

    /// Whether `key` of `dict` is the target of an action that goes to a file
    /// embedded in the document itself (12.6.4.4): without an `/F`, the path to
    /// it starts here.
    fn is_target<R: Resolve + ?Sized>(&self, view: &R, dict: &Dict, key: Name) -> bool {
        key == self.keys.t
            && !dict.contains_key(self.keys.f)
            && self.does(view, dict, self.keys.go_to_e)
    }

    /// The target dictionary `value` is, and the page it says by its number: the
    /// one the file is attached on.
    fn counted<R: Resolve + ?Sized>(&self, view: &R, value: &Object) -> Option<(Dict, usize)> {
        let target = view.resolve(value);
        let target = target.as_dict()?;
        let embedded = view.resolve_key(target, self.keys.r).as_name()?;
        let number = view.resolve_key(target, self.keys.p).as_int()?;
        let number = usize::try_from(number).ok()?;
        (embedded == self.keys.embedded_child).then(|| (target.clone(), number))
    }

    /// A target that says a page by its number, written where its action is, so
    /// that the action is what holds the number.
    fn target_in_place<R: Resolve + ?Sized>(&self, view: &R, value: &Object) -> Option<Object> {
        value.as_objref()?;
        let (target, _) = self.counted(view, value)?;
        Some(Object::Dict(target))
    }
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
