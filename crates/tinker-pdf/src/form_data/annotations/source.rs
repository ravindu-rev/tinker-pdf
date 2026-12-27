//! What annotations are taken out of, a document or a file, and what of it they do not take
//! along.
//!
//! An annotation leads to the whole of its document: to its page, to the pages and the fields
//! that its actions are about, to other annotations, to the structure tree. None of that is
//! its own, and in another file none of it is there to be referred to. Where the standard has
//! another way of saying what is meant, that stands in the place of the reference:
//!
//! - a page that a go-to action leads to is its number, as Table 251 has a file say the page
//!   that an annotation is on;
//! - a field that an action submits, resets or hides is its full name (Tables 236, 238 and
//!   210);
//! - an article and a bead of it are their places (Table 205), and a movie is its title (Table
//!   209);
//! - a 3D annotation that a comment is made for is its name (Table 313).
//!
//! Where it has none, nothing is said of it, which is counted ([`Source::cut`]). An annotation
//! that goes along is referred to as it was.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use tinker_pdf_cos::resolve::Looked;
use tinker_pdf_cos::{
    decode_text_string, encode_text_string, limits, Dict, DocumentEditor, Name, ObjRef, Object,
    PdfString, Resolve, StreamObj,
};

use super::LOOKED_AT;
use crate::annotations::{kind_of, AnnotationKind};
use crate::copies::Copies;
use crate::form_data::{FormDataError, MAX_FORM_DATA_BYTES};

/// What a dictionary is by its `/Type` that is of a document and of nothing in it: the nodes of
/// its trees and what they are of.
const OF_DOCUMENT: [&[u8]; 12] = [
    b"Annot",
    b"Bead",
    b"Catalog",
    b"DPart",
    b"DPartRoot",
    b"Outlines",
    b"Page",
    b"Pages",
    b"StructElem",
    b"StructTreeRoot",
    b"Template",
    b"Thread",
];

/// The entries by which what is drawn has a place in its document's structure tree (14.7.4.4)
/// and among its parts (ISO 32000-2, 14.12): numbers and names that say nothing elsewhere.
pub(super) const PLACES: [&[u8]; 3] = [b"StructParent", b"StructParents", b"DPart"];

/// How many items an explicit destination has at the most, the page among them: a rectangle to
/// fit (Table 151).
const DESTINATION: usize = 6;

/// The entries by which an annotation does something (12.6.2, 12.6.3).
pub(super) const ACTIONS: [&[u8]; 2] = [b"A", b"AA"];

/// The entry of a 3D stream that has the script which is run for its artwork (Table 300).
const ON_INSTANTIATE: &[u8] = b"OnInstantiate";

/// A document or a file that annotations are taken out of, and what has been found of it.
pub(super) struct Source<'d> {
    pub(super) editor: &'d DocumentEditor,
    /// Which page of the document each object is, by its number: none for a file, which has
    /// the numbers of pages and no pages.
    pages: Option<HashMap<u32, u32>>,
    /// The annotations that go along, by the numbers of their objects.
    pub(super) along: HashSet<u32>,
    /// Those of them that something names.
    pub(super) named: HashSet<u32>,
    /// What annotations are called in the file that have no name, by their pages and places,
    /// where that is not only for those that others answer.
    pub(super) called: HashMap<(u32, usize), String>,
    /// Whether each object that was asked about is the document's.
    known: HashMap<u32, bool>,
    /// Whether what is below each object that was asked about is in the structure tree.
    in_tree: HashMap<u32, bool>,
    /// The full names of the fields that were asked for.
    fields: HashMap<u32, Option<PdfString>>,
    articles: Option<Articles>,
    /// What is left of [`MAX_FORM_DATA_BYTES`], which all that is said again of the source is
    /// charged to: its annotations as they are listed, and the names of things.
    budget: Copies,
    /// Whether nothing goes along that does something: no action, and no script of artwork.
    pub(super) is_idle: bool,
    /// How much was named that nothing is said of.
    pub(super) cut: usize,
    /// Whether what was gone through since this was last taken leads to a page by its number.
    pub(super) is_paged: bool,
}

/// Where the articles of a document and the beads of each are, by the numbers of their objects
/// (12.4.3).
#[derive(Default)]
struct Articles {
    threads: HashMap<u32, i64>,
    beads: HashMap<u32, i64>,
}

impl<'d> Source<'d> {
    /// The document that `editor` has.
    pub(super) fn document(editor: &'d DocumentEditor) -> Source<'d> {
        let mut pages = HashMap::new();
        for (page, index) in editor.page_refs().into_iter().zip(0..) {
            pages.entry(page.num).or_insert(index);
        }
        Source {
            pages: Some(pages),
            ..Source::file(editor)
        }
    }

    /// The file of form data that `editor` has.
    pub(super) fn file(editor: &'d DocumentEditor) -> Source<'d> {
        Source {
            editor,
            pages: None,
            along: HashSet::new(),
            named: HashSet::new(),
            called: HashMap::new(),
            known: HashMap::new(),
            in_tree: HashMap::new(),
            fields: HashMap::new(),
            articles: None,
            budget: Copies::new(MAX_FORM_DATA_BYTES),
            is_idle: false,
            cut: 0,
            is_paged: false,
        }
    }

    /// The same, of which nothing goes along that does something. It is one that was written
    /// here, and as large as that may be.
    pub(super) fn idle(editor: &'d DocumentEditor) -> Source<'d> {
        Source {
            budget: Copies::new(usize::MAX),
            is_idle: true,
            ..Source::file(editor)
        }
    }

    pub(super) fn doc(&self) -> &'d dyn Resolve {
        self.editor
    }

    pub(super) fn is_document(&self) -> bool {
        self.pages.is_some()
    }

    /// Pays for `bytes` of what is said again.
    pub(super) fn pay(&mut self, bytes: usize) -> Result<(), FormDataError> {
        let paid = self.budget.charge(bytes);
        paid.then_some(()).ok_or(FormDataError::TooLarge)
    }

    pub(super) fn budget(&mut self) -> &mut Copies {
        &mut self.budget
    }

    /// Whether something was not said for want of what is left of the budget.
    pub(super) fn is_spent(&self) -> bool {
        self.budget.refused() > 0
    }

    /// `value`, one that an annotation has, as it goes along; `None` where that is as it
    /// stands, and null where nothing is said of it.
    pub(super) fn taken(&mut self, value: &Object) -> Option<Object> {
        self.taken_at(value, 1)
    }

    /// The entries of `dict`, an annotation, as they go along; `None` where that is as they
    /// stand. It is no action, whatever it says.
    pub(super) fn annotation(&mut self, dict: &Dict) -> Option<Dict> {
        self.entries_but(dict, &[], 0)
    }

    /// `object`, one that an annotation reaches and that goes along, as it does.
    pub(super) fn taken_whole(&mut self, object: &Object) -> Option<Object> {
        self.taken_at(object, 0)
    }

    fn taken_at(&mut self, value: &Object, depth: u32) -> Option<Object> {
        if depth > limits::MAX_NEST_DEPTH {
            return Some(Object::Null);
        }
        match value {
            Object::Ref(r) => self.is_apart(*r).then(|| self.unsaid()),
            Object::Array(items) => self.items(items, depth).map(Object::Array),
            Object::Dict(dict) if depth > 0 && self.is_of_document(dict) => Some(self.unsaid()),
            Object::Dict(dict) => self.entries(dict, depth).map(Object::Dict),
            Object::Stream(stream) => {
                let dict = self.entries(&stream.dict, depth)?;
                Some(Object::Stream(StreamObj {
                    dict,
                    data_start: stream.data_start,
                    len_hint: stream.len_hint,
                }))
            }
            _ => None,
        }
    }

    /// What stands in the place of something that nothing is said of.
    fn unsaid(&mut self) -> Object {
        self.cut += 1;
        Object::Null
    }

    fn items(&mut self, items: &[Object], depth: u32) -> Option<Vec<Object>> {
        let mut each = items.iter().enumerate();
        let (place, first) =
            each.find_map(|(place, item)| Some((place, self.taken_at(item, depth + 1)?)))?;
        let mut taken = items.get(..place)?.to_vec();
        taken.push(first);
        for (_, item) in each {
            let now = self.taken_at(item, depth + 1);
            taken.push(now.unwrap_or_else(|| item.clone()));
        }
        Some(taken)
    }

    fn entries(&mut self, dict: &Dict, depth: u32) -> Option<Dict> {
        let mut said = self.said(dict);
        let script = self.doc().intern(ON_INSTANTIATE);
        if self.is_idle && dict.contains_key(script) {
            said.push((script, Object::Null));
        }
        self.entries_but(dict, &said, depth)
    }

    /// The entries of `dict`, of which `said` has some in another way.
    fn entries_but(&mut self, dict: &Dict, said: &[(Name, Object)], depth: u32) -> Option<Dict> {
        let doc = self.doc();
        let places = PLACES.map(|key| doc.intern(key));
        let mut is_other = false;
        let mut now = Vec::with_capacity(dict.len());
        for (key, value) in dict.iter() {
            let other = match said.iter().find(|(said, _)| said == key) {
                Some((_, other)) => Some(other.clone()),
                None if places.contains(key) => Some(Object::Null),
                None => self.taken_at(value, depth + 1),
            };
            is_other |= other.is_some();
            now.push(other);
        }
        // One that is said by an entry it did not have.
        let more = said.iter().filter(|(key, _)| !dict.contains_key(*key));
        let more: Vec<(Name, Object)> = more.cloned().collect();
        if !is_other && more.is_empty() {
            return None;
        }
        let entries = dict.iter().zip(now);
        let entries =
            entries.map(|((key, value), now)| (*key, now.unwrap_or_else(|| value.clone())));
        let entries = entries.chain(more);
        Some(entries.filter(|(_, value)| !value.is_null()).collect())
    }

    // ---- what is the document's --------------------------------------------

    /// Whether what `r` names is the document's and does not go along.
    pub(super) fn is_apart(&mut self, r: ObjRef) -> bool {
        let doc = self.doc();
        let Some(own) = doc.object_named(&Object::Ref(r)) else {
            return false;
        };
        if self.along.contains(&own.num) {
            self.named.insert(own.num);
            return false;
        }
        if let Some(known) = self.known.get(&own.num) {
            return *known;
        }
        let is_page = self.page_at(own).is_some();
        let is_apart = is_page
            || !doc.is_stream(own)
                && doc
                    .get(own)
                    .is_ok_and(|object| object.as_dict().is_some_and(|it| self.is_of_document(it)));
        self.known.insert(own.num, is_apart);
        is_apart
    }

    /// The page of the document that the object `own` is.
    fn page_at(&self, own: ObjRef) -> Option<u32> {
        self.pages.as_ref()?.get(&own.num).copied()
    }

    /// Whether `dict` is of the document that it is in, and of nothing in it: a page or
    /// another node of its trees, a field, an annotation. The standard has most of them say
    /// which they are and does not require it of all.
    fn is_of_document(&mut self, dict: &Dict) -> bool {
        let doc = self.doc();
        if type_of(doc, dict).is_some_and(|own| OF_DOCUMENT.contains(&&*own)) {
            return true;
        }
        let has = |key: &[u8]| dict.contains_key(doc.intern(key));
        let is_annotation = has(b"Rect") && kind_of(doc, dict).is_covered();
        // 12.7.3.1: what has a type is a field at the end of a branch.
        let is_field = has(b"FT") || has(b"T") && (has(b"Kids") || has(b"Parent"));
        // Table 161: a bead is required to have all four.
        let is_bead = [b"N", b"V", b"P", b"R"].iter().all(|key| has(*key));
        is_annotation || is_field || is_bead || self.is_element(dict)
    }

    /// Whether `dict` is an element of the structure tree, which need not say that it is one
    /// (Table 323): what has a structure type and leads up to that tree.
    fn is_element(&mut self, dict: &Dict) -> bool {
        let doc = self.doc();
        let [kind, above] = [b"S", b"P"].map(|key| doc.intern(key));
        if !dict.contains_key(kind) {
            return false;
        }
        let mut next = dict.get(above).cloned();
        let mut gone_through = Vec::new();
        let is_one = loop {
            let own = next.as_ref().and_then(|above| doc.object_named(above));
            if let Some(known) = own.and_then(|own| self.in_tree.get(&own.num)) {
                break *known;
            }
            let object = next.take().map(|above| doc.resolve(&above));
            let Some(dict) = object.as_ref().and_then(|object| object.as_dict()) else {
                break false;
            };
            let own_type = type_of(doc, dict);
            if matches!(own_type.as_deref(), Some(b"StructTreeRoot" | b"StructElem")) {
                break true;
            }
            if !dict.contains_key(kind) || gone_through.len() > limits::MAX_NEST_DEPTH as usize {
                break false;
            }
            gone_through.extend(own.map(|own| own.num));
            next = dict.get(above).cloned();
        };
        // Any number of others may lead up through the same.
        let gone_through = gone_through.into_iter().map(|own| (own, is_one));
        self.in_tree.extend(gone_through);
        is_one
    }

    // ---- what is said in another way ----------------------------------------

    /// The entries of `dict` that name something of the document and say it here in another
    /// way, or not at all: null.
    fn said(&mut self, dict: &Dict) -> Vec<(Name, Object)> {
        let doc = self.doc();
        let name = |key: &[u8]| {
            let name = Looked::key(doc, dict, doc.intern(key)).as_name()?;
            doc.name_bytes(name)
        };
        if name(b"Subtype").as_deref() == Some(b"Markup3D") {
            let artwork = self.entry(dict, b"3DA", Source::artwork);
            return artwork.into_iter().collect();
        }
        let action = name(b"S");
        let said = match action.as_deref() {
            Some(b"GoTo") => {
                // ISO 32000-2, 12.6.4.2: a place in the structure tree, beside the one there is
                // on a page.
                let element = self.entry(dict, b"SD", |source, _| Some(source.unsaid()));
                [self.entry(dict, b"D", Source::destination), element]
            }
            Some(b"Thread") => [
                self.entry(dict, b"D", |source, to| {
                    source.article(to, |it| &it.threads)
                }),
                self.entry(dict, b"B", |source, to| source.article(to, |it| &it.beads)),
            ],
            Some(b"SubmitForm" | b"ResetForm") => {
                let fields = |source: &mut Self, list: &Object| source.named(list, Source::field);
                [self.entry(dict, b"Fields", fields), None]
            }
            Some(b"Hide") => {
                let hidden = |source: &mut Self, list: &Object| source.named(list, Source::widget);
                [self.entry(dict, b"T", hidden), None]
            }
            Some(b"Movie") => {
                let movie = dict.get(doc.intern(b"Annotation"));
                let title = movie.and_then(|movie| self.text_of(movie, b"T"));
                let is_said = title.is_some();
                let title = title.map(|title| (doc.intern(b"T"), Object::String(title)));
                let gone = self.entry(dict, b"Annotation", |source, _| {
                    Some(if is_said {
                        Object::Null
                    } else {
                        source.unsaid()
                    })
                });
                [gone, title]
            }
            _ => return Vec::new(),
        };
        said.into_iter().flatten().collect()
    }

    /// The entry `key` of `dict` with what `say` has in the place of its value, where it has it
    /// and `say` has something.
    fn entry(
        &mut self,
        dict: &Dict,
        key: &[u8],
        say: impl FnOnce(&mut Self, &Object) -> Option<Object>,
    ) -> Option<(Name, Object)> {
        let key = self.doc().intern(key);
        let value = dict.get(key)?;
        Some((key, say(self, value)?))
    }

    /// A destination that says its page by its number, where `to` is one of the document that
    /// refers to it (12.3.2.2).
    fn destination(&mut self, to: &Object) -> Option<Object> {
        let doc = self.doc();
        let place = Looked::at(doc, to);
        let (first, rest) = place.as_array()?.split_first()?;
        if Looked::at(doc, first).as_number().is_some() {
            self.is_paged = true;
            return None;
        }
        let page = doc.object_named(first).and_then(|page| self.page_at(page));
        let Some(page) = page else {
            return self.taken(first);
        };
        self.is_paged = true;
        Some(led_to(doc, Object::Int(i64::from(page)), rest))
    }

    /// The place of an article, or of a bead in its article, that `to` refers to.
    fn article(
        &mut self,
        to: &Object,
        places: fn(&Articles) -> &HashMap<u32, i64>,
    ) -> Option<Object> {
        let doc = self.doc();
        let own = doc.object_named(to)?;
        doc.get(own).ok()?.as_dict()?;
        let is_document = self.is_document();
        let known = self.articles.get_or_insert_with(|| match is_document {
            true => Articles::of(doc),
            false => Articles::default(),
        });
        let place = places(known).get(&own.num).copied();
        Some(place.map_or_else(|| self.unsaid(), Object::Int))
    }

    /// What `list`, one thing or an array of them, says by names where it says it by
    /// reference, each named by `name`: what goes along is referred to all the same, and one
    /// without a name is left out.
    fn named(
        &mut self,
        list: &Object,
        name: fn(&mut Self, ObjRef) -> Option<PdfString>,
    ) -> Option<Object> {
        let doc = self.doc();
        let is_named = |source: &Self, item: &Object| {
            let own = doc.object_named(item);
            own.filter(|own| !source.along.contains(&own.num))
                .filter(|own| doc.get(*own).is_ok_and(|it| it.as_dict().is_some()))
        };
        let has = Looked::at(doc, list);
        let Some(items) = has.as_array() else {
            let own = is_named(self, list)?;
            let said = name(self, own).map(Object::String);
            return Some(said.unwrap_or_else(|| self.unsaid()));
        };
        if !items.iter().any(|item| is_named(self, item).is_some()) {
            return None;
        }
        let mut said = Vec::new();
        for item in items {
            // Any number of actions may have one list.
            if !self.budget.charge(LOOKED_AT) {
                break;
            }
            if let Some(own) = is_named(self, item) {
                match name(self, own) {
                    Some(name) => said.push(Object::String(name)),
                    None => self.cut += 1,
                }
            } else if self
                .budget
                .charge(item.as_string().map_or(0, |name| name.bytes.len()))
            {
                // One that goes along, or a name.
                said.push(self.taken(item).unwrap_or_else(|| item.clone()));
            }
        }
        Some(Object::Array(said))
    }

    /// The full name of the field `field` (12.7.3.2), of a document that has it.
    fn field(&mut self, field: ObjRef) -> Option<PdfString> {
        self.is_document().then_some(())?;
        if !self.fields.contains_key(&field.num) {
            let name = self.name_of(field);
            self.fields.insert(field.num, name);
        }
        let name = self.fields.get(&field.num)?.as_ref()?;
        let is_paid = self.budget.charge(name.bytes.len());
        is_paid.then(|| name.clone())
    }

    /// [`Source::field`], put together of what it and those above it are called.
    fn name_of(&mut self, field: ObjRef) -> Option<PdfString> {
        let doc = self.doc();
        let [own, above] = [&b"T"[..], b"Parent"].map(|key| doc.intern(key));
        let (mut parts, mut at) = (Vec::new(), field);
        // One may be above itself.
        for _ in 0..limits::MAX_NEST_DEPTH {
            let object = doc.get(at).ok()?;
            let dict = object.as_dict()?;
            let part = Looked::key(doc, dict, own);
            let part = part.as_string();
            let size = part.map_or(0, |part| part.bytes.len());
            self.budget.charge(LOOKED_AT + size).then_some(())?;
            parts.extend(part.map(|part| decode_text_string(&part.bytes)));
            let Some(parent) = dict.get(above).and_then(|above| doc.object_named(above)) else {
                parts.reverse();
                let name = parts.join(".");
                let version = self.editor.text_version();
                return (!name.is_empty()).then(|| encode_text_string(&name, version));
            };
            at = parent;
        }
        None
    }

    /// The full name of the field that the annotation `widget` alone shows: what hides a field
    /// by its name hides all that show it (Table 210).
    fn widget(&mut self, widget: ObjRef) -> Option<PdfString> {
        let doc = self.doc();
        let object = doc.get(widget).ok()?;
        if kind_of(doc, object.as_dict()?) != AnnotationKind::Widget {
            return None;
        }
        let [own, above, kids] = [&b"T"[..], b"Parent", b"Kids"].map(|key| doc.intern(key));
        let mut at = object;
        for _ in 0..limits::MAX_NEST_DEPTH {
            self.budget.charge(LOOKED_AT).then_some(())?;
            let dict = at.as_dict()?;
            if Looked::key(doc, dict, own).as_string().is_some() {
                return self.field(widget);
            }
            let next = doc.resolve_key(dict, above);
            let shown = Looked::key(doc, next.as_dict()?, kids);
            (shown.as_array()?.len() == 1).then_some(())?;
            drop(shown);
            at = next;
        }
        None
    }

    /// The name of the 3D annotation that `to` refers to and that does not go along.
    fn artwork(&mut self, to: &Object) -> Option<Object> {
        let doc = self.doc();
        let own = doc.object_named(to)?;
        if self.along.contains(&own.num) || doc.get(own).ok()?.as_dict().is_none() {
            return None;
        }
        let name = self
            .text_of(to, b"NM")
            .filter(|name| !name.bytes.is_empty());
        Some(name.map_or_else(|| self.unsaid(), Object::String))
    }

    /// The text that what `object` refers to has under `key`.
    fn text_of(&mut self, object: &Object, key: &[u8]) -> Option<PdfString> {
        let doc = self.doc();
        let object = Looked::at(doc, object);
        let text = Looked::key(doc, object.as_dict()?, doc.intern(key));
        let text = text.as_string()?;
        let is_paid = self.budget.charge(text.bytes.len());
        is_paid.then(|| text.clone())
    }
}

impl Articles {
    fn of(doc: &dyn Resolve) -> Articles {
        let mut articles = Articles::default();
        let Some(catalogue) = doc.catalog() else {
            return articles;
        };
        let [threads, first, next] = [&b"Threads"[..], b"F", b"N"].map(|key| doc.intern(key));
        let listed = Looked::key(doc, &catalogue, threads);
        let most = doc.document().limits().model.max_tree_entries;
        let named = |r: ObjRef, key: Name| {
            let object = doc.get(r).ok()?;
            doc.object_named(object.as_dict()?.get(key)?)
        };
        for (thread, place) in listed.as_array().unwrap_or_default().iter().zip(0..) {
            let Some(thread) = doc.object_named(thread) else {
                continue;
            };
            if articles.threads.contains_key(&thread.num) {
                continue;
            }
            articles.threads.insert(thread.num, place);
            let (mut bead, mut place) = (named(thread, first), 0);
            while let Some(at) = bead {
                let beads = &mut articles.beads;
                if beads.len() >= most || beads.contains_key(&at.num) {
                    break;
                }
                beads.insert(at.num, place);
                place += 1;
                bead = named(at, next);
            }
        }
        articles
    }
}

/// The explicit destination on `page`, however that is said, whose other items are `rest`: as
/// many as one has, and of those what one may have, a name and numbers.
pub(super) fn led_to(doc: &dyn Resolve, page: Object, rest: &[Object]) -> Object {
    let rest = rest.iter().take(DESTINATION - 1).map(|item| {
        let item = Looked::at(doc, item);
        match &*item {
            Object::Int(_) | Object::Real(_) | Object::Name(_) => (*item).clone(),
            _ => Object::Null,
        }
    });
    Object::Array(std::iter::once(page).chain(rest).collect())
}

/// The page that `value` is the number of (Table 251).
pub(super) fn page_of(value: &Object) -> Option<u32> {
    let number = value.as_number().filter(|number| number.fract() == 0.0)?;
    let is_one = (0.0..=f64::from(u32::MAX)).contains(&number);
    is_one.then_some(number as u32)
}

/// Whether the annotation that `dict` is does something: it has an action, or artwork that a
/// script is run for, which its `/3DD` is or refers to (Table 298, 13.6.3.3).
pub(super) fn acts(doc: &dyn Resolve, dict: &Dict) -> bool {
    let has = |dict: &Dict, key: &[u8]| {
        let value = Looked::key(doc, dict, doc.intern(key));
        value.as_dict().is_some_and(|value| !value.is_empty())
    };
    let artwork = doc.intern(b"3DD");
    let named = Looked::key(doc, dict, artwork);
    let is_run = named.as_dict().is_some_and(|named| {
        let artwork = Looked::key(doc, named, artwork);
        let of = |artwork: &Dict| has(artwork, ON_INSTANTIATE);
        of(named) || artwork.as_dict().is_some_and(of)
    });
    is_run || ACTIONS.iter().any(|key| has(dict, key))
}

/// What `dict` says that it is.
pub(super) fn type_of(doc: &dyn Resolve, dict: &Dict) -> Option<Arc<[u8]>> {
    let own = Looked::key(doc, dict, Name::TYPE).as_name()?;
    doc.name_bytes(own)
}
