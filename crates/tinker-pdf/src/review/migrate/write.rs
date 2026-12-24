//! Writing the comments that a version of a document is given.
//!
//! Each annotation is copied with everything it reaches, and added to its page with the
//! others that go there, in the order the old version has them. Then each is made to answer
//! what it answered, is given its window, and only then is moved, by what changes an
//! annotation anywhere else ([`annotate::update`]): so what it draws is moved with it, or
//! drawn again where it is set over other quadrilaterals.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use tinker_pdf_cos::{Dict, DocumentEditor, GraftMap, ObjRef, Object, Resolve};

use super::anchor::Goes;
use super::{annotations_of, is_window, Became, Copied, Listing, Migrated, Onto, Place, Plan};
use crate::annotate::{self, AnnotateError};
use crate::annotations;
use crate::Document;

impl Plan<'_> {
    /// Gives the document of `editor` what it is to have, and answers with what became of
    /// each comment.
    pub(super) fn write(self, editor: &mut DocumentEditor) -> Vec<Migrated> {
        let [old, new] = self.versions;
        let mut writer = Writer {
            map: with_layers_of_both(old, new),
            editor,
            plan: &self,
            is: HashMap::new(),
            refused: HashMap::new(),
        };
        for (page, onto) in &self.onto {
            writer.add(*page, onto);
        }
        for (page, onto) in &self.onto {
            writer.tie(onto);
            writer.add_windows(*page, onto);
            for (from, copied) in onto {
                writer.place(*from, copied);
            }
        }
        writer.take_back();

        let (is, refused) = (writer.is, writer.refused);
        let became = self.became.iter().map(|became| {
            let (page, from, whole) = match became {
                Became::Is(migrated) => return migrated.clone(),
                Became::Copied { page, from, whole } => (*page, from, *whole),
            };
            let copied = self.onto.get(&page).and_then(|onto| onto.get(from));
            let why = copied.and_then(|copied| refused.get(&copied.thread));
            match (why, is.get(from)) {
                (None, Some(annotation)) => Migrated::Placed {
                    page,
                    annotation: *annotation,
                    whole,
                },
                (why, _) => Migrated::Refused(why.cloned().unwrap_or(AnnotateError::NoAnnotation)),
            }
        });
        became.collect()
    }
}

/// What copies from `old` into `new`, a layer that both have being one: one whose name is no
/// other layer's in either.
fn with_layers_of_both(old: &Document, new: &Document) -> GraftMap {
    let by_name = |document: &Document| {
        let mut layers: HashMap<String, Option<ObjRef>> = HashMap::new();
        for layer in document.layers() {
            let own = layers.entry(layer.name).or_insert(Some(layer.reference));
            *own = own.filter(|own| *own == layer.reference);
        }
        layers
    };
    let mut map = GraftMap::new(Arc::clone(&old.inner));
    let has = by_name(new);
    for (name, layer) in by_name(old) {
        if let Some((layer, own)) = layer.zip(has.get(&name).copied().flatten()) {
            map.set(layer, own);
        }
    }
    map
}

/// The new version as it is written.
struct Writer<'w> {
    editor: &'w mut DocumentEditor,
    plan: &'w Plan<'w>,
    map: GraftMap,
    /// What each annotation that was copied is now.
    is: HashMap<Place, ObjRef>,
    /// Why a thread is not to be there after all.
    refused: HashMap<usize, AnnotateError>,
}

impl<'w> Writer<'w> {
    /// What the old version lists where `place` is, and the entry that is it.
    fn listed(&self, place: Place) -> Option<(&'w Listing, &'w Object)> {
        let listing = self.plan.listings.get(&place.0)?;
        Some((listing, listing.entry(place.1)?))
    }

    /// Adds the annotations `onto` to page `page`, each saying nothing yet of the others.
    fn add(&mut self, page: u32, onto: &Onto) {
        let old = self.plan.versions[0].cos();
        let (mut places, mut copies) = (Vec::new(), Vec::new());
        for place in onto.keys() {
            let Some((listing, entry)) = self.listed(*place) else {
                continue;
            };
            let annotation = old.resolve(entry);
            let answers = listing.answers.get(place.1).copied().flatten();
            if let Some(annotation) = annotation.as_dict() {
                copies.push(self.copy_of(annotation, page, answers.is_some()));
                places.push(*place);
            }
        }
        let added = self.editor.add_annotations_stated(page, copies);
        self.is
            .extend(places.into_iter().zip(added.unwrap_or_default()));
    }

    /// `annotation`, one of the old version, as page `page` has it, but for what it says of
    /// other annotations. Of one that `answers` another it says how it does.
    fn copy_of(&mut self, annotation: &Dict, page: u32, answers: bool) -> Dict {
        let old = self.plan.versions[0].cos();
        let mut own = annotation.clone();
        for key in [b"P".as_slice(), b"IRT", b"Popup", b"Parent"] {
            annotations::remove(&mut own, old.intern(key));
        }
        if !answers {
            annotations::remove(&mut own, old.intern(b"RT"));
        }
        let copy = self.editor.graft(&mut self.map, &Object::Dict(own));
        let mut copy = copy.as_dict().cloned().unwrap_or_default();
        if let Some(page) = self.editor.page_ref(page) {
            copy.insert(self.editor.intern(b"P"), Object::Ref(page));
        }
        copy
    }

    /// Has each of `onto` answer what it answers in the old version.
    fn tie(&mut self, onto: &Onto) {
        for place in onto.keys() {
            let answers = self.listed(*place).and_then(|(listing, _)| {
                let answer = listing.answers.get(place.1).copied().flatten()?;
                Some((place.0, answer.to))
            });
            let own = self.is.get(place).copied();
            let Some((own, to)) = own.zip(answers) else {
                continue;
            };
            // What answers one that was left behind answers the comment that it was a part of.
            let to = self.plan.left.get(&to).copied().unwrap_or(to);
            let to = match (self.is.get(&to), self.plan.there.get(&to)) {
                (Some(copy), _) => Some(*copy),
                (None, Some((page, index))) => annotate::reference_of(self.editor, *page, *index),
                (None, None) => None,
            };
            if let (Some(to), Some(Object::Dict(mut own_dict))) = (to, self.editor.get(own)) {
                own_dict.insert(self.editor.intern(b"IRT"), Object::Ref(to));
                self.editor.put_stated(own, Object::Dict(own_dict));
            }
        }
    }

    /// Adds the windows of `onto` to page `page`, each where it was beside its comment.
    fn add_windows(&mut self, page: u32, onto: &Onto) {
        let old = self.plan.versions[0].cos();
        let popup = old.intern(b"Popup");
        let (mut of, mut copies) = (Vec::new(), Vec::new());
        for (place, copied) in onto {
            let own = self.is.get(place).copied();
            let Some((own, (listing, entry))) = own.zip(self.listed(*place)) else {
                continue;
            };
            let annotation = old.resolve(entry);
            let named = annotation.as_dict().and_then(|it| it.get(popup)).cloned();
            let says_so = old
                .object_named(entry)
                .and_then(|own| listing.windows.get(&own));
            let either = [named, says_so.map(|window| Object::Ref(*window))];
            let window = either.iter().flatten().find_map(|window| {
                let window = old.resolve(window);
                let is_one = window.as_dict().is_some_and(|it| is_window(old, it));
                is_one.then_some(window)
            });
            if let Some(window) = window.as_ref().and_then(|window| window.as_dict()) {
                let mut copy = self.copy_of(window, page, false);
                copy.insert(self.editor.intern(b"Parent"), Object::Ref(own));
                copies.push(copy);
                of.push(copied);
            }
        }
        let added = self.editor.add_annotations_stated(page, copies);
        for (window, copied) in added.unwrap_or_default().into_iter().zip(of) {
            self.editor.tie(window, &Dict::new());
            self.stand(window, &Goes::With(copied.along), copied);
        }
    }

    /// Has the annotation that was at `from`, which was `copied`, stand where it goes.
    fn place(&mut self, from: Place, copied: &Copied) {
        if let Some(own) = self.is.get(&from).copied() {
            self.stand(own, &copied.goes, copied);
        }
    }

    /// Has `annotation`, which is what was `copied` or its window, stand where `goes` says.
    fn stand(&mut self, annotation: ObjRef, goes: &Goes, copied: &Copied) {
        let Some(mut stands) = annotate::read(self.editor, annotation) else {
            return;
        };
        if goes.apply(&mut stands, copied.pages) {
            if let Err(why) = annotate::update(self.editor, annotation, &stands) {
                self.refused.entry(copied.thread).or_insert(why);
            }
        }
    }

    /// Takes away again what was written of the threads that are not to be there after all,
    /// with what was copied for it alone.
    fn take_back(&mut self) {
        if self.refused.is_empty() {
            return;
        }
        let (mut places, mut loose) = (BTreeMap::new(), Vec::new());
        for (page, onto) in &self.plan.onto {
            let refused = onto
                .iter()
                .filter(|(_, copied)| self.refused.contains_key(&copied.thread));
            let refused = refused.filter_map(|(from, _)| self.is.get(from).copied());
            let refused: HashSet<ObjRef> = refused.collect();
            for annotation in &refused {
                loose.extend(self.editor.get(*annotation));
            }
            let Some(reference) = self.editor.page_ref(*page) else {
                continue;
            };
            let list = annotations_of(&*self.editor, reference);
            let entries = list.as_array().unwrap_or_default().iter().enumerate();
            let own = |entry: &Object| entry.as_objref().is_some_and(|own| refused.contains(&own));
            let of_page = entries.filter(|(_, entry)| own(entry)).map(|(at, _)| at);
            places.insert(*page, of_page.collect());
        }
        self.editor.remove_annotations(&places);
        let mut named = Vec::new();
        while let Some(object) = loose.pop() {
            match object {
                Object::Ref(r) => named.push(r),
                Object::Array(items) => loose.extend(items),
                Object::Dict(dict) => loose.extend(dict.iter().map(|(_, value)| value.clone())),
                _ => {}
            }
        }
        self.editor.delete_unreached(&named);
    }
}
