//! What a document is made of, for whoever looks at it: what stands at a path, what stands at
//! every path of one shape, and the way that leads to an object.
//!
//! Feature documentation: `docs/features/inspection.md`.
//!
//! A path is the editor's ([`ObjectPath`]): from the trailer, or from an object, by the keys of
//! dictionaries and the positions of arrays, each reference on the way followed. [`find`] takes
//! one that may also start at the document's pages, and may have a `*` for every key and every
//! position there is. [`Labels`] is the other way round: of an object, the way to it from the
//! trailer.
//!
//! # What stands where
//!
//! ```
//! # let mut builder = tinker_pdf::DocumentBuilder::new();
//! # builder.add_base_font(b"F1", b"Helvetica");
//! # builder.add_page(300.0, 200.0, |page| {
//! #     page.text(b"F1", 12.0, 20.0, 170.0, "Rates");
//! #     page.text(b"F1", 12.0, 20.0, 150.0, "Water is 31.20.");
//! # });
//! # let document = tinker_pdf::Document::open(builder.finish())?;
//! use tinker_pdf::inspect::{self, Findings, Found};
//!
//! let found: Findings = inspect::find(&document, "pages/*/MediaBox")?;
//! let first: &Found = &found.found[0];
//! assert_eq!(inspect::spelled(&document, &first.value), "[0 0 300 200]");
//! assert!(!found.is_cut);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! What an object is there for, of which a program says only the number:
//!
//! ```
//! # let mut builder = tinker_pdf::DocumentBuilder::new();
//! # builder.add_base_font(b"F1", b"Helvetica");
//! # builder.add_page(300.0, 200.0, |page| {
//! #     page.text(b"F1", 12.0, 20.0, 170.0, "Rates");
//! #     page.text(b"F1", 12.0, 20.0, 150.0, "Water is 31.20.");
//! # });
//! # let document = tinker_pdf::Document::open(builder.finish())?;
//! use tinker_pdf::inspect::{self, Labels};
//!
//! let content = inspect::find(&document, "pages/1/Contents")?;
//! let object = content.found[0].object.ok_or("it is an object of its own")?;
//! let labels = Labels::of(&document);
//! let path = labels.path(object).ok_or("something leads to it")?;
//! assert_eq!(path.to_string(), "/Root/Pages/Kids/0/Contents");
//! assert!(labels.objects().contains(&object));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::fmt;
use std::sync::Arc;

use tinker_pdf_cos::{
    limits, CosDocument, EntryHolder, Name, ObjRef, Object, ObjectPath, ObjectPathError, PathStep,
    Resolve, XrefEntry,
};

use crate::Document;

/// How many places one path is followed to. Each `*` is as many ways as there are entries, and a
/// document may lead round, so that a few of them have no end in a small file.
const MOST_PLACES: usize = 1 << 16;

/// How many entries are looked at for one path, those that lead nowhere among them.
const MOST_TRIED: usize = 1 << 20;

/// How much is copied out of a document for one path, in values: a thousand ways may lead to one
/// array of a million numbers.
const MOST_COPIED: usize = 1 << 22;

/// What stands at one of the places that a path leads to.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    /// The path that was asked for, with what stands there for each `*` of it:
    /// `pages/1/Resources/Font/F1`.
    pub label: String,
    /// The same place as the editor's calls take one
    /// ([`DocumentEditor::set_entry`](crate::DocumentEditor::set_entry)). What a page has is from
    /// the page's own object on, or from the node of the page tree that it has it from.
    pub path: ObjectPath,
    /// The object that stands there, where it is one of its own and not a part of another.
    pub object: Option<ObjRef>,
    /// The value, a reference followed to what it names. A stream is its dictionary, and where
    /// its data is.
    pub value: Object,
}

/// What [`find`] found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Findings {
    /// Every place, in the order of the document: of the pages, of the entries of a dictionary as
    /// it lists them, and of the positions of an array.
    pub found: Vec<Found>,
    /// Whether there are more than are here: a path is followed to sixty-five thousand places,
    /// past a million entries and to four million values at the most.
    pub is_cut: bool,
}

/// What stands at each place in `document`, as it was opened, that `path` leads to.
///
/// `path` is spelled as [`ObjectPath`] has it, `/Root/Pages/Count` and `12 0 R/Resources`, with
/// three things more. A step that is `*` is every key of a dictionary, or every position of an
/// array: `/Root/Pages/Kids/*/MediaBox`. A path that begins with `pages` starts at the document's
/// pages, by their numbers from 1 as a reader counts them, `pages/1/Contents`, or all of them,
/// `pages/*/Resources/Font/*/BaseFont`; a page has the entries that it inherits from the page tree
/// too (7.7.3.4). And the `/` before the first step may be left out: `Root/Pages`. A key that is an
/// asterisk is `#2A`, and one of the trailer's that is `pages` is `/pages`.
///
/// A place that is not there is none: a font without a `/BaseFont` is left out of the fonts'
/// `*/BaseFont`, and an entry that is null is no entry (7.3.7).
///
/// ```
/// # use tinker_pdf::{inspect, Document, DocumentBuilder, Object};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_base_font(b"F1", b"Helvetica");
/// # builder.add_page(200.0, 100.0, |page| page.text(b"F1", 12.0, 20.0, 50.0, "a"));
/// # let document = Document::open(builder.finish())?;
/// let fonts = inspect::find(&document, "pages/*/Resources/Font/*/BaseFont")?;
/// assert_eq!(fonts.found[0].label, "pages/1/Resources/Font/F1/BaseFont");
/// assert_eq!(inspect::spelled(&document, &fonts.found[0].value), "/Helvetica");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Errors
///
/// [`ObjectPathError`]: that `path` is none, and where; and for one without a `*`, which is of one
/// place, how far it leads where nothing is there. One with a `*` that leads nowhere has found
/// nothing.
pub fn find(document: &Document, path: &str) -> Result<Findings, ObjectPathError> {
    let pattern = Pattern::parse(path)?;
    let doc = &document.inner;
    let is_of_many = pattern.steps.contains(&Sought::Every);
    let mut steps = pattern.steps.as_slice();
    let mut findings = Findings::default();
    let mut tried = 0usize;
    let mut places = match pattern.start {
        Start::Trailer => {
            let trailer = Arc::new(Object::Dict(doc.trailer().clone()));
            vec![Place::whole(ObjectPath::trailer(), trailer, None)]
        }
        Start::Object(object) => {
            let path = ObjectPath::object(object);
            let value = doc.get(object).ok().filter(|value| !value.is_null());
            let missing = || ObjectPathError::Missing { at: path.clone() };
            let value = value.ok_or_else(missing)?;
            vec![Place::whole(path, value, Some(object))]
        }
        Start::Pages => {
            let first = steps.split_first();
            steps = first.map_or(steps, |(_, rest)| rest);
            match first {
                Some((Sought::To(PathStep::Index(number)), _)) => {
                    let found = u32::try_from(*number).ok();
                    let found = found.and_then(|number| page(document, number));
                    if found.is_none() && !is_of_many {
                        let at = ObjectPath::trailer().key(b"pages").index(*number);
                        return Err(ObjectPathError::Missing { at });
                    }
                    found.into_iter().collect()
                }
                _ => {
                    let count = document.page_count();
                    findings.is_cut = count as usize > MOST_PLACES;
                    let numbers = (1..=count).take(MOST_PLACES);
                    numbers
                        .filter_map(|number| page(document, number))
                        .collect()
                }
            }
        }
    };
    for step in steps {
        let mut next: Vec<Place> = Vec::new();
        for place in &places {
            let room = MOST_PLACES - next.len();
            let left = MOST_TRIED - tried;
            if room == 0 || left == 0 {
                findings.is_cut = true;
                break;
            }
            match step {
                Sought::To(step) => {
                    tried += 1;
                    match place.inside(doc, step) {
                        Ok(found) => next.push(found),
                        Err(why) if !is_of_many => return Err(why),
                        Err(_) => {}
                    }
                }
                Sought::Every => {
                    let every = place.steps(doc);
                    findings.is_cut |= every.len() > left;
                    for step in every.iter().take(left) {
                        tried += 1;
                        let Ok(found) = place.inside(doc, step) else {
                            continue;
                        };
                        if next.len() == MOST_PLACES {
                            findings.is_cut = true;
                            break;
                        }
                        next.push(found);
                    }
                }
            }
        }
        places = next;
    }

    let mut left = MOST_COPIED;
    for place in places {
        let value = place.value(doc);
        let Some(after) = left.checked_sub(size_of(value, left)) else {
            findings.is_cut = true;
            break;
        };
        left = after;
        let value = value.clone();
        findings.found.push(Found {
            label: match place.label.as_str() {
                "" => "trailer".to_string(),
                _ => place.label,
            },
            path: place.path,
            object: place.object,
            value,
        });
    }
    Ok(findings)
}

/// `value`, of `document`, in the characters of ASCII and on one line, as an object of a file
/// says it: nothing of it is lost. A stream is its dictionary.
#[must_use]
pub fn spelled(document: &Document, value: &Object) -> String {
    let mut out = Vec::new();
    tinker_pdf_cos::write::write_object_line(&mut out, value, document.inner.names_table());
    String::from_utf8_lossy(&out).into_owned()
}

/// Where a path starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Start {
    Trailer,
    Object(ObjRef),
    /// The pages, by their numbers from 1.
    Pages,
}

/// One step of a path that may be of many.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Sought {
    To(PathStep),
    /// Every key or position there is.
    Every,
}

/// What [`find`] is asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Pattern {
    start: Start,
    steps: Vec<Sought>,
}

impl Pattern {
    fn parse(text: &str) -> Result<Pattern, ObjectPathError> {
        let first = text.split('/').next().unwrap_or_default();
        // How much of the text says where it starts: none of it where a step does already.
        let (start, said) = match first {
            "pages" => (Start::Pages, first.len()),
            "" if text.is_empty() => return Err(ObjectPathError::Malformed { at: 0 }),
            _ if first.is_empty() || first == "trailer" || first.ends_with(" R") => {
                let start: ObjectPath = first.parse()?;
                let start = match start.holder {
                    EntryHolder::Trailer => Start::Trailer,
                    EntryHolder::Object(object) => Start::Object(object),
                };
                (start, first.len())
            }
            _ => (Start::Trailer, 0),
        };
        let mut steps = Vec::new();
        let mut at = said;
        let rest = text.get(said..).unwrap_or_default();
        let rest = match rest.strip_prefix('/') {
            Some(rest) => {
                at += 1;
                rest
            }
            None if rest.is_empty() => return Ok(Pattern { start, steps }),
            None => rest,
        };
        for step in rest.split('/') {
            steps.push(match step {
                "*" => Sought::Every,
                // One step of a path from the trailer, and read as that is.
                step => match format!("/{step}").parse::<ObjectPath>() {
                    Ok(one) => {
                        let one = one.steps.into_iter().next();
                        Sought::To(one.unwrap_or(PathStep::Key(Vec::new())))
                    }
                    Err(ObjectPathError::Malformed { at: within }) => {
                        let at = at + within.saturating_sub(1);
                        return Err(ObjectPathError::Malformed { at });
                    }
                    Err(other) => return Err(other),
                },
            });
            at += step.len() + 1;
        }
        // A page is told by its number.
        let is_page =
            |step: &Sought| matches!(step, Sought::Every | Sought::To(PathStep::Index(1..)));
        if start == Start::Pages && !steps.first().is_none_or(is_page) {
            return Err(ObjectPathError::Malformed { at: said + 1 });
        }
        Ok(Pattern { start, steps })
    }
}

/// One place that a path has led to so far.
struct Place {
    label: String,
    path: ObjectPath,
    /// The object it is in, or the trailer.
    holder: Arc<Object>,
    /// The steps from there to it, none of which passes a reference.
    within: Vec<PathStep>,
    object: Option<ObjRef>,
    /// Whether it is a page, which has entries of the page tree's too.
    is_page: bool,
}

impl Place {
    fn whole(path: ObjectPath, holder: Arc<Object>, object: Option<ObjRef>) -> Place {
        Place {
            label: object.map(|object| object.to_string()).unwrap_or_default(),
            path,
            holder,
            within: Vec::new(),
            object,
            is_page: false,
        }
    }

    fn value(&self, doc: &CosDocument) -> &Object {
        let mut at = &*self.holder;
        for step in &self.within {
            at = entry(doc, at, step).ok().flatten().unwrap_or(&Object::Null);
        }
        at
    }

    /// Every step there is from here.
    fn steps(&self, doc: &CosDocument) -> Vec<PathStep> {
        let value = self.value(doc);
        match (value.as_dict(), value) {
            (Some(dict), _) => {
                let keys = dict.iter().filter(|(_, value)| !value.is_null());
                let keys = keys.filter_map(|(key, _)| doc.name_bytes(*key));
                keys.map(|key| PathStep::Key(key.to_vec())).collect()
            }
            (None, Object::Array(items)) => (0..items.len()).map(PathStep::Index).collect(),
            _ => Vec::new(),
        }
    }

    /// Where `step` leads from here.
    fn inside(&self, doc: &CosDocument, step: &PathStep) -> Result<Place, ObjectPathError> {
        let own = entry(doc, self.value(doc), step);
        let own = own.map_err(|()| ObjectPathError::NothingInside {
            at: self.path.clone(),
        })?;
        let mut path = self.path.clone();
        path.steps.push(step.clone());
        let label = format!("{}{}", self.label, one_step(step));
        let Some(found) = own else {
            let from = self.is_page.then(|| inherited(doc, &self.holder, step));
            let Some((node, holder)) = from.flatten() else {
                return Err(ObjectPathError::Missing { at: path });
            };
            let node = Place::whole(ObjectPath::object(node), holder, Some(node));
            return Ok(Place {
                label,
                ..node.inside(doc, step)?
            });
        };
        let mut place = Place {
            label,
            path,
            holder: Arc::clone(&self.holder),
            within: Vec::new(),
            object: None,
            is_page: false,
        };
        if !matches!(found, Object::Ref(_)) {
            place.within = self.within.clone();
            place.within.push(step.clone());
            return Ok(place);
        }
        // A reference to nothing is null (7.3.10).
        place.object = doc.object_named(found);
        place.holder = doc.resolve(found);
        match place.holder.is_null() {
            true => Err(ObjectPathError::Missing { at: place.path }),
            false => Ok(place),
        }
    }
}

/// What `step` leads to in `value`: nothing where there is no such key or position, or a null
/// value, which is none (7.3.7). An error where `value` holds nothing that a step can name.
fn entry<'o>(
    doc: &CosDocument,
    value: &'o Object,
    step: &PathStep,
) -> Result<Option<&'o Object>, ()> {
    let found = match (value.as_dict(), value, step) {
        (Some(dict), _, step) => {
            let key = match step {
                PathStep::Key(key) => doc.names_table().lookup(key),
                // In a dictionary a position is the key that its digits spell.
                PathStep::Index(at) => doc.names_table().lookup(at.to_string().as_bytes()),
            };
            key.and_then(|key| dict.get(key))
        }
        (None, Object::Array(items), PathStep::Index(at)) => items.get(*at),
        _ => return Err(()),
    };
    Ok(found.filter(|found| !found.is_null()))
}

/// The node of the page tree above the page `page` that has the entry `step` names, where that is
/// one of the four that a page inherits (7.7.3.4).
fn inherited(doc: &CosDocument, page: &Object, step: &PathStep) -> Option<(ObjRef, Arc<Object>)> {
    const INHERITED: [&[u8]; 4] = [b"Resources", b"MediaBox", b"CropBox", b"Rotate"];
    if !matches!(step, PathStep::Key(key) if INHERITED.contains(&key.as_slice())) {
        return None;
    }
    let parent = doc.intern(b"Parent");
    let mut above = doc.object_named(page.as_dict()?.get(parent)?)?;
    let mut seen = HashSet::new();
    while seen.insert(above) {
        let node = doc.get(above).ok()?;
        if entry(doc, &node, step).ok()?.is_some() {
            return Some((above, node));
        }
        above = doc.object_named(node.as_dict()?.get(parent)?)?;
    }
    None
}

/// The page numbered `number` from 1.
fn page(document: &Document, number: u32) -> Option<Place> {
    let object = tinker_pdf_cos::pages::at(&document.inner, number.checked_sub(1)?)?.reference;
    let holder = document.inner.get(object).ok()?;
    Some(Place {
        label: format!("pages/{number}"),
        is_page: true,
        ..Place::whole(ObjectPath::object(object), holder, Some(object))
    })
}

/// One step as a path spells it, behind its `/`.
fn one_step(step: &PathStep) -> String {
    let one = ObjectPath {
        holder: EntryHolder::Trailer,
        steps: vec![step.clone()],
    };
    one.to_string()
}

/// How many values `value` is, itself among them, or one more than `most`.
fn size_of(value: &Object, most: usize) -> usize {
    let mut count = 0usize;
    let mut within = vec![value];
    while let Some(value) = within.pop() {
        count += 1;
        if count > most {
            break;
        }
        match (value.as_dict(), value) {
            (Some(dict), _) => within.extend(dict.iter().map(|(_, value)| value)),
            (None, Object::Array(items)) => within.extend(items),
            _ => {}
        }
    }
    count
}

/// The way to each object of a document from its trailer: of all there are, one that passes the
/// fewest references, and of two that pass as many the one that is met first, in the order that
/// dictionaries and arrays list what is in them.
///
/// It is a label for the object: `12 0 R` says which it is, and `/Root/Pages/Kids/0/Contents` what
/// it is there for.
#[derive(Clone)]
pub struct Labels {
    doc: Arc<CosDocument>,
    /// The steps of every way, each behind the one before it.
    steps: Vec<(usize, Step)>,
    /// The last step of the way to each object, by its number.
    to: BTreeMap<u32, usize>,
}

#[derive(Clone, Copy)]
enum Step {
    /// None: the trailer.
    None,
    Key(Name),
    Index(usize),
}

impl fmt::Debug for Labels {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let objects = self.to.len();
        f.debug_struct("Labels").field("objects", &objects).finish()
    }
}

impl Labels {
    /// The ways to every object that the trailer of `document` leads to, as it was opened. Each of
    /// them is read for it, once.
    #[must_use]
    pub fn of(document: &Document) -> Labels {
        let doc = &document.inner;
        let mut labels = Labels {
            doc: Arc::clone(doc),
            steps: vec![(0, Step::None)],
            to: BTreeMap::new(),
        };
        let mut waiting = VecDeque::new();
        let trailer = Object::Dict(doc.trailer().clone());
        labels.walk(&trailer, 0, 0, &mut waiting);
        while let Some((object, way)) = waiting.pop_front() {
            if let Ok(value) = doc.get(object) {
                labels.walk(&value, way, 0, &mut waiting);
            }
        }
        labels
    }

    /// Notes the ways to what `value` names that has none yet, `way` being the one to it.
    fn walk(
        &mut self,
        value: &Object,
        way: usize,
        depth: u32,
        waiting: &mut VecDeque<(ObjRef, usize)>,
    ) {
        if depth > limits::MAX_NEST_DEPTH {
            return;
        }
        if let Some(dict) = value.as_dict() {
            for (key, value) in dict.iter() {
                self.follow(value, (way, Step::Key(*key)), depth, waiting);
            }
        } else if let Object::Array(items) = value {
            for (at, value) in items.iter().enumerate() {
                self.follow(value, (way, Step::Index(at)), depth, waiting);
            }
        }
    }

    fn follow(
        &mut self,
        value: &Object,
        step: (usize, Step),
        depth: u32,
        waiting: &mut VecDeque<(ObjRef, usize)>,
    ) {
        let way = self.steps.len();
        match value {
            Object::Ref(named) => {
                let entry = self.doc.xref().get(named.num);
                let is_there = !matches!(entry, None | Some(XrefEntry::Free { .. }));
                if is_there && !self.to.contains_key(&named.num) {
                    self.steps.push(step);
                    self.to.insert(named.num, way);
                    waiting.push_back((*named, way));
                }
            }
            Object::Dict(_) | Object::Array(_) => {
                let known = self.to.len();
                self.steps.push(step);
                self.walk(value, way, depth + 1, waiting);
                // The step is of no way where nothing new was in there.
                if self.to.len() == known {
                    self.steps.truncate(way);
                }
            }
            _ => {}
        }
    }

    /// The way to `object`, which is told by its number. `None` where the trailer does not lead to
    /// it: nothing uses it, or it is what other objects are stored in (7.5.7, 7.5.8).
    #[must_use]
    pub fn path(&self, object: ObjRef) -> Option<ObjectPath> {
        let mut at = *self.to.get(&object.num)?;
        let mut path = ObjectPath::trailer();
        while let Some((before, step)) = self.steps.get(at) {
            path.steps.push(match step {
                Step::Key(name) => PathStep::Key(self.doc.name_bytes(*name)?.to_vec()),
                Step::Index(position) => PathStep::Index(*position),
                Step::None => break,
            });
            at = *before;
        }
        path.steps.reverse();
        Some(path)
    }

    /// Every object that the trailer leads to, by their numbers.
    #[must_use]
    pub fn objects(&self) -> Vec<ObjRef> {
        let generation = |num: u32| match self.doc.xref().get(num) {
            Some(XrefEntry::Offset { gen, .. }) => gen,
            _ => 0,
        };
        let numbers = self.to.keys();
        numbers
            .map(|num| ObjRef::new(*num, generation(*num)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(text: &str) -> Result<Pattern, usize> {
        Pattern::parse(text).map_err(|why| match why {
            ObjectPathError::Malformed { at } => at,
            other => panic!("{text}: {other}"),
        })
    }

    fn key(name: &[u8]) -> Sought {
        Sought::To(PathStep::Key(name.to_vec()))
    }

    /// Where a path starts, however that is written, and its steps, each of which may be any.
    #[test]
    fn a_path_starts_at_the_trailer_an_object_or_the_pages() {
        let of = |start, steps: &[Sought]| {
            let steps = steps.to_vec();
            Ok(Pattern { start, steps })
        };
        let trailer = Start::Trailer;
        let root = [key(b"Root"), key(b"Pages")];
        for same in ["/Root/Pages", "Root/Pages", "trailer/Root/Pages"] {
            assert_eq!(parsed(same), of(trailer, &root), "{same}");
        }
        assert_eq!(parsed("trailer"), of(trailer, &[]));
        assert_eq!(parsed("/*"), of(trailer, &[Sought::Every]));
        let object = Start::Object(ObjRef::new(12, 1));
        assert_eq!(parsed("12 1 R"), of(object, &[]));
        let second = Sought::To(PathStep::Index(1));
        let steps = [key(b"Kids"), second.clone(), Sought::Every];
        assert_eq!(parsed("12 1 R/Kids/1/*"), of(object, &steps));
        assert_eq!(parsed("pages"), of(Start::Pages, &[]));
        assert_eq!(parsed("pages/1"), of(Start::Pages, &[second]));
        let every = [Sought::Every, key(b"Rotate")];
        assert_eq!(parsed("pages/*/Rotate"), of(Start::Pages, &every));
        // The trailer's own.
        let own = [key(b"pages"), key(b"*"), key(b"1")];
        assert_eq!(parsed("/pages/#2A/#31"), of(trailer, &own));
    }

    /// What is no path is told where it stops being one.
    #[test]
    fn what_is_no_path_is_told_by_where() {
        for (text, at) in [
            ("", 0),
            ("a 0 R/Kids", 0),
            ("/Root/A#4", 7),
            ("Root/A#4", 6),
            ("pages/0/Rotate", 6),
            ("pages/First", 6),
            ("pages/*/A#", 9),
        ] {
            assert_eq!(parsed(text), Err(at), "{text}");
        }
    }
}
