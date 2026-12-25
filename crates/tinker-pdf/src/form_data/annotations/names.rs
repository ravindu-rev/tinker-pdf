//! What the annotations of a page are called, by which what answers one says so in a file and
//! an import knows one that is there already.
//!
//! An annotation's `/NM` is its own among those of its page, and it need not have one (Table
//! 164). One that has none is called by what it says: a name made of a digest of its entries.
//! That is the same wherever it is read, in a document, in a file of it and in the document
//! that this was put into, for as long as nobody changes it. Where a file has it for one that
//! says something else, that is one which was changed since, and says what it was.

use std::collections::HashMap;
use std::sync::Arc;

use tinker_pdf_cos::resolve::Looked;
use tinker_pdf_cos::{limits, Dict, Object, Resolve};
use tinker_pdf_crypto::sha2::sha256;

use super::source::PLACES;
use super::{is_in_files, LISTED, LOOKED_AT};
use crate::annotations::{kind_of, AnnotationKind};
use crate::copies::Copies;

/// What a name that is made here begins with.
const MADE: &str = "unnamed-";

/// How many bytes of the digest a name has.
const DIGITS: usize = 16;

/// The entries that do not say what an annotation is, beside [`PLACES`]: what it is called, and
/// what it is beside in the file that it is in.
const OF_ITS_PLACE: [&[u8]; 7] = [b"IRT", b"NM", b"P", b"Page", b"Parent", b"Popup", b"RT"];

/// What annotations of one page are called, no two of them the same.
///
/// A window is called nothing, and what an FDF file has none of: neither is ever looked for.
#[derive(Default)]
pub(super) struct Names {
    /// By their places in the list that they are read from.
    each: HashMap<usize, Called>,
    places: HashMap<String, usize>,
    /// Where those are that are called nothing and have a name, by that.
    others: HashMap<String, usize>,
}

/// What an annotation is called.
struct Called {
    name: String,
    /// Whether that is made of what it says, and is not its `/NM`.
    is_made: bool,
}

impl Names {
    /// What those of `entries`, a list of annotations, are called that stand at `places`: all
    /// that are of one page, or are for one. An annotation is called by its name where it is the
    /// first that has it and that name `is_its` own. What is read for it is paid for out of
    /// `budget`, which may not do for all.
    pub(super) fn of(
        doc: &dyn Resolve,
        entries: &[Object],
        places: impl IntoIterator<Item = usize>,
        is_its: impl Fn(&str, &Dict, &mut Copies) -> bool,
        budget: &mut Copies,
    ) -> Names {
        Names::among(doc, entries, places, is_in_files, is_its, budget)
    }

    /// [`Names::of`] for those among them that no file may have: a link, a field.
    pub(super) fn of_others(
        doc: &dyn Resolve,
        entries: &[Object],
        places: impl IntoIterator<Item = usize>,
        budget: &mut Copies,
    ) -> Names {
        let is_other = |kind: &AnnotationKind| !is_in_files(kind);
        Names::among(doc, entries, places, is_other, |_, _, _| true, budget)
    }

    fn among(
        doc: &dyn Resolve,
        entries: &[Object],
        places: impl IntoIterator<Item = usize>,
        is_meant: impl Fn(&AnnotationKind) -> bool,
        is_its: impl Fn(&str, &Dict, &mut Copies) -> bool,
        budget: &mut Copies,
    ) -> Names {
        let mut names = Names::default();
        let mut unnamed = Vec::new();
        for place in places {
            // Any number of pages may have one list.
            if !budget.charge(LISTED) {
                break;
            }
            let Some(entry) = entries.get(place) else {
                continue;
            };
            let annotation = Looked::at(doc, entry);
            let Some(dict) = annotation.as_dict() else {
                continue;
            };
            let kind = kind_of(doc, dict);
            let is_called = is_meant(&kind) && kind != AnnotationKind::Popup;
            match own_name(doc, dict, budget) {
                Some(name) if !is_called => {
                    names.others.entry(name).or_insert(place);
                }
                Some(name) if !names.places.contains_key(&name) && is_its(&name, dict, budget) => {
                    names.call(place, name, false);
                }
                _ if is_called => unnamed.push(place),
                _ => {}
            }
        }
        // How many are called by each name that was made, those that say the same in their order.
        let mut made: HashMap<String, usize> = HashMap::new();
        for place in unnamed {
            let Some(annotation) = entries.get(place).map(|entry| Looked::at(doc, entry)) else {
                continue;
            };
            let Some(dict) = annotation.as_dict() else {
                continue;
            };
            let first = made_of(doc, dict, budget);
            let known = made.entry(first.clone()).or_default();
            let name = loop {
                *known += 1;
                let name = nth(&first, *known);
                if !names.places.contains_key(&name) {
                    break name;
                }
            };
            names.call(place, name, true);
        }
        names
    }

    fn call(&mut self, place: usize, name: String, is_made: bool) {
        self.places.insert(name.clone(), place);
        self.each.insert(place, Called { name, is_made });
    }

    /// What the annotation at `place` of the list is called.
    pub(super) fn at(&self, place: usize) -> Option<&str> {
        self.each.get(&place).map(|called| called.name.as_str())
    }

    /// Whether the annotation at `place` is called by a name that is not its `/NM`.
    pub(super) fn is_made(&self, place: usize) -> bool {
        self.each.get(&place).is_some_and(|called| called.is_made)
    }

    /// The place in the list of the annotation that is called `name`.
    pub(super) fn place(&self, name: &str) -> Option<usize> {
        self.places.get(name).copied()
    }

    /// The place in the list of the first annotation that is called nothing and has this name.
    pub(super) fn other(&self, name: &str) -> Option<usize> {
        self.others.get(name).copied()
    }
}

/// The `/NM` of `dict`, where that says something.
pub(super) fn own_name(doc: &dyn Resolve, dict: &Dict, budget: &mut Copies) -> Option<String> {
    let name = budget.text(doc, dict, b"NM");
    name.filter(|name| !name.is_empty())
}

/// Whether two annotations of one name, each with what it is read from, are one: they are of one
/// kind, and one user made them at one time. Programs count the annotations of a page, so that
/// two of them may give one name; and what they say may have been changed since.
pub(super) fn is_same(
    one: (&dyn Resolve, &Dict),
    other: (&dyn Resolve, &Dict),
    budget: &mut Copies,
) -> bool {
    let mut is_said = |key: &[u8]| {
        let said = [one, other].map(|(doc, dict)| budget.text(doc, dict, key));
        said[0] == said[1]
    };
    kind_of(one.0, one.1) == kind_of(other.0, other.1) && is_said(b"T") && is_said(b"CreationDate")
}

/// Whether `name`, the `/NM` of `dict`, was made for it when it was written into a file, because
/// it has none and the file has to say which it is: where it goes, it is called that without it.
/// The second or a later of several that say the same is called so where the one before it
/// `is_there`.
pub(super) fn is_made_for(
    doc: &dyn Resolve,
    dict: &Dict,
    name: &str,
    is_there: impl Fn(&str) -> bool,
    budget: &mut Copies,
) -> bool {
    let Some((first, which)) = parted(name) else {
        return false;
    };
    first == made_of(doc, dict, budget) && (which == 1 || is_there(&nth(first, which - 1)))
}

/// Whether `name`, the `/NM` of `dict`, was made for it when it said something else.
pub(super) fn is_outdated(doc: &dyn Resolve, dict: &Dict, name: &str, budget: &mut Copies) -> bool {
    parted(name).is_some_and(|(first, _)| first != made_of(doc, dict, budget))
}

/// A name that was made: what the first of those is called that say the same, and which of them
/// it is, counted from one.
pub(super) fn parted(name: &str) -> Option<(&str, usize)> {
    let (first, rest) = name.split_at_checked(MADE.len() + 2 * DIGITS)?;
    let mut digits = first.strip_prefix(MADE)?.bytes();
    let is_made = digits.all(|digit| matches!(digit, b'0'..=b'9' | b'a'..=b'f'));
    let which = match rest.strip_prefix('-') {
        None => 1,
        Some(which) => which.parse().ok()?,
    };
    (is_made && nth(first, which) == name).then_some((first, which))
}

/// What the `which`th is called of those that say the same, the first of them `first`.
pub(super) fn nth(first: &str, which: usize) -> String {
    match which {
        0 | 1 => first.to_owned(),
        _ => format!("{first}-{which}"),
    }
}

/// The name that is made of what `dict` says.
pub(super) fn made_of(doc: &dyn Resolve, dict: &Dict, budget: &mut Copies) -> String {
    let of_its_place = |key: &[u8]| OF_ITS_PLACE.contains(&key) || PLACES.contains(&key);
    let mut entries: Vec<(Arc<[u8]>, &Object)> = dict
        .iter()
        .filter_map(|(key, value)| Some((doc.name_bytes(*key)?, value)))
        .filter(|(key, _)| !of_its_place(key))
        .collect();
    crate::sort::by(&mut entries, |one, other| one.0.cmp(&other.0));
    let mut said = Vec::new();
    for (key, value) in entries {
        let start = said.len();
        write_bytes(&mut said, b'/', &key);
        if !is_said(doc, value, &mut said, 0, budget) {
            said.truncate(start);
        }
    }
    let mut name = MADE.to_owned();
    for byte in sha256(&said).iter().take(DIGITS) {
        name.push_str(&format!("{byte:02x}"));
    }
    name
}

/// Writes `value` to `said`, however it stands in its file, and says whether that is all of it:
/// a dictionary or a stream is written by whoever writes the annotation, and is no part of what
/// it is known by. Nor is less than a hundredth of a number, which not all of them write.
fn is_said(
    doc: &dyn Resolve,
    value: &Object,
    said: &mut Vec<u8>,
    depth: u32,
    budget: &mut Copies,
) -> bool {
    // An array may hold itself, and any number of others may hold one.
    let cost = value.as_objref().map_or(1, |_| LOOKED_AT);
    if depth > limits::MAX_NEST_DEPTH || !budget.charge(cost) {
        return false;
    }
    let value = Looked::at(doc, value);
    match &*value {
        Object::Bool(is) => said.push(if *is { b't' } else { b'f' }),
        Object::Int(_) | Object::Real(_) => {
            let hundredths = (value.as_number().unwrap_or_default() * 100.0).round() as i64;
            said.extend_from_slice(format!(" {hundredths}").as_bytes());
        }
        Object::Name(name) => {
            let name = doc.name_bytes(*name).unwrap_or_default();
            if !budget.charge(name.len()) {
                return false;
            }
            write_bytes(said, b'/', &name);
        }
        Object::String(text) => {
            if !budget.charge(text.bytes.len()) {
                return false;
            }
            write_bytes(said, b'(', &text.bytes);
        }
        Object::Array(items) => {
            said.push(b'[');
            let mut items = items.iter();
            if !items.all(|item| is_said(doc, item, said, depth + 1, budget)) {
                return false;
            }
            said.push(b']');
        }
        _ => return false,
    }
    true
}

/// Writes `bytes` with how many they are, so that no others can be read there.
fn write_bytes(said: &mut Vec<u8>, kind: u8, bytes: &[u8]) {
    said.push(kind);
    said.extend_from_slice(bytes.len().to_string().as_bytes());
    said.push(b':');
    said.extend_from_slice(bytes);
}
