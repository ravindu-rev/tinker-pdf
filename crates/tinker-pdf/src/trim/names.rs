//! The names of what a trimming took out, dropped from the resources (7.8.3) in which
//! nothing uses them any more: a save that collects what nothing names
//! ([`crate::WriteOptions::garbage_collect`]) then writes none of it.

use std::collections::{BTreeMap, BTreeSet};

use tinker_pdf_content::filter::Operations;
use tinker_pdf_content::{named_by, MAX_FORM_DEPTH};
use tinker_pdf_cos::{Dict, Name, ObjRef, Object, Resolve};

use crate::content_filter::{contents_of, without};
use crate::drawers::Way;
use crate::nested::Nested;
use crate::DocumentEditor;

/// The categories of what is taken out that has a name.
const CATEGORIES: [&[u8]; 2] = [b"XObject", b"Shading"];

/// Names used, each with the place of its category among [`CATEGORIES`].
type Names = BTreeSet<(usize, Name)>;

/// Where a dictionary is written: the object it is in, and by which entries of that, one
/// in the other.
type Written = (ObjRef, Vec<Name>);

/// Which names of the resources that a document states are used.
#[derive(Default)]
struct Used {
    /// By where each category of some resources is written, those that what stands in them
    /// uses; `None` where not all of that is read.
    by: BTreeMap<Written, Option<Names>>,
    /// Those that is used by what brings no resources, and stands in any.
    anywhere: Names,
    /// Whether some of that is not read.
    is_unknown: bool,
    /// The streams among what uses them.
    streams: BTreeSet<ObjRef>,
}

/// Has no resources name an object of `gone` by a name that nothing uses in them. The
/// objects written.
pub(super) fn forget(editor: &mut DocumentEditor, gone: &BTreeSet<ObjRef>) -> Vec<ObjRef> {
    let mut written = Vec::new();
    if gone.is_empty() {
        return written;
    }
    for _ in 0..MAX_FORM_DEPTH {
        let used = Used::read(editor);
        let mut dropped = BTreeSet::new();
        if !used.is_unknown {
            for ((object, entries), names) in &used.by {
                let Some(names) = names else {
                    continue;
                };
                let is_idle = |name: Name, entry: &Object| {
                    let entry = entry.as_objref().filter(|entry| gone.contains(entry));
                    let is_used = |names: &Names| {
                        let mut each = (0..CATEGORIES.len()).map(|category| (category, name));
                        each.any(|name| names.contains(&name))
                    };
                    entry.filter(|_| !is_used(names) && !is_used(&used.anywhere))
                };
                let held = editor.get(*object);
                let dict = held.as_ref().and_then(Object::as_dict);
                let made = dict.and_then(|dict| but_idle(dict, entries, &is_idle, &mut dropped));
                if made.is_some_and(|dict| editor.put_dict_stated(*object, dict)) {
                    written.push(*object);
                }
            }
        }
        // What a stream uses is used no more once nothing names that.
        if dropped.is_disjoint(&used.streams) {
            break;
        }
    }
    written
}

/// `dict`, but for the names `is_idle` picks in the dictionary that `entries` lead to, one in
/// the other; `None` where there are none. `dropped` has what they named.
fn but_idle(
    dict: &Dict,
    entries: &[Name],
    is_idle: &impl Fn(Name, &Object) -> Option<ObjRef>,
    dropped: &mut BTreeSet<ObjRef>,
) -> Option<Dict> {
    let Some((entry, entries)) = entries.split_first() else {
        let mut kept = Dict::with_capacity(dict.len());
        for (name, entry) in dict.iter() {
            let _ = match is_idle(*name, entry) {
                Some(object) => dropped.insert(object),
                None => kept.insert(*name, entry.clone()),
            };
        }
        return (kept.len() < dict.len()).then_some(kept);
    };
    let made = but_idle(dict.get(*entry)?.as_dict()?, entries, is_idle, dropped)?;
    if made.is_empty() {
        return Some(without(dict, *entry));
    }
    let mut dict = dict.clone();
    dict.insert(*entry, Object::Dict(made));
    Some(dict)
}

impl Used {
    fn read(editor: &DocumentEditor) -> Used {
        let mut used = Used::default();
        let mut nested = Nested::default();
        for page in editor.page_refs() {
            let content = contents_of(editor, page);
            let is_read = content.parts.iter().all(|(_, span)| span.is_some());
            let names = is_read.then(|| names_in(editor, &content.bytes));
            if let Some((node, stated)) = nested.resources_of(editor, page) {
                used.add(editor, (node, &stated), names);
            }
            for reached in nested.reached(editor, page) {
                let stream = reached.stream;
                used.streams.insert(stream);
                let content = editor.stream_bytes(stream);
                let names = content.map(|content| names_in(editor, &content));
                let held = editor.get(stream);
                let own = held.as_ref().and_then(Object::as_dict);
                let own = own.and_then(|own| own.get(Name::RESOURCES));
                match own.filter(|_| reached.way != Way::Glyph) {
                    Some(stated) => used.add(editor, (stream, stated), names),
                    None => {
                        used.is_unknown |= names.is_none();
                        used.anywhere.extend(names.unwrap_or_default());
                    }
                }
            }
        }
        used
    }

    /// `names` are used, where they are known, in the resources that `holder` has as
    /// `stated`.
    fn add(
        &mut self,
        editor: &DocumentEditor,
        (holder, stated): (ObjRef, &Object),
        names: Option<Names>,
    ) {
        let (object, within) = match editor.object_named(stated) {
            Some(shared) => (shared, Vec::new()),
            None => (holder, vec![Name::RESOURCES]),
        };
        let resources = Resolve::resolve(editor, stated);
        for category in CATEGORIES.map(|category| editor.intern(category)) {
            let own = resources.as_dict().and_then(|own| own.get(category));
            let shared = own.and_then(|own| editor.object_named(own));
            let written = match (shared, own) {
                (Some(shared), _) => (shared, Vec::new()),
                (None, Some(Object::Dict(_))) => (object, [&within[..], &[category]].concat()),
                _ => continue,
            };
            let used = self.by.entry(written).or_insert_with(|| Some(Names::new()));
            match (used, &names) {
                (Some(used), Some(names)) => used.extend(names),
                (used, _) => *used = None,
            }
        }
    }
}

/// The names of those categories that the operators of `content` use.
fn names_in(editor: &DocumentEditor, content: &[u8]) -> Names {
    let mut names = Names::new();
    let mut operations = Operations::whole(content);
    while let Some(operation) = operations.next_operation() {
        if !matches!(operation.operator, b"Do" | b"sh") {
            continue;
        }
        let Some((category, name)) = named_by(&operation) else {
            continue;
        };
        if let Some(at) = CATEGORIES.iter().position(|one| *one == category) {
            names.insert((at, editor.intern(&name)));
        }
    }
    names
}
