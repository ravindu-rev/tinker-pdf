//! Which annotations of a document are not as a revision of it has them.
//!
//! An annotation is the one of that revision that an import would take it for, by what both are
//! called ([`Names`]). One that has no name is called by what it says, and that may have changed.
//! Then it is the one that is the same object there, whose number an update leaves as it was
//! (7.5.6), and the file, which has no numbers of its document, says what that was called. Where
//! others say the same, that may not be enough to find it by ([`Page::is_followed`]); it is
//! another one then, and the one that it was is gone.
//!
//! What an annotation says is compared with all that it reaches, but for what is the document's
//! ([`Source::is_apart`]): a page, a field or another annotation is the same where it is the same
//! object, whatever became of that, and a layer where it still has its name too, which is what a
//! file says of it. Its windows are part of it, and which one it answers is what [`answers`] has
//! it answer.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use tinker_pdf_cos::resolve::Looked;
use tinker_pdf_cos::{answers, Answer, Dict, DocumentEditor, HeldTo, ObjRef, Object, Resolve};

use super::gather::{Gathered, Item, Which};
use super::names::{is_same, nth, parted, Names};
use super::source::{type_of, Source, PLACES};
use super::AnnotationRefusal;
use crate::annotations::Annots;
use crate::copies::Copies;
use crate::form_data::FormDataError;

/// What comparing the annotations of two revisions may cost, as [`DocumentEditor::held_to`]
/// counts it, beside [`COMPARED_A_BYTE`] for each byte of the document: any number of them may
/// lead to the same objects, which are gone through again as long as they are not alike.
const COMPARED: u64 = 1 << 28;

/// What each byte of a document adds to [`COMPARED`]. A value costs eight, and one that is in a
/// compressed stream may take less than a byte.
const COMPARED_A_BYTE: u64 = 1 << 6;

/// Where an annotation is: its page, and its place in the list of that.
type Place = (u32, usize);

/// What became of the annotations of a document since a revision of it.
#[derive(Default)]
pub(super) struct Delta {
    /// Those that are new or were changed.
    changed: BTreeMap<u32, BTreeSet<usize>>,
    /// Those that are as they were, and their windows.
    unchanged: HashSet<Place>,
    /// What those are called that have no name: as the revision calls them, where it has them.
    pub(super) called: HashMap<Place, String>,
    /// Where the revision has those that are gone.
    pub(super) removed: BTreeMap<u32, Vec<usize>>,
}

impl Delta {
    /// What became of the annotations of `base`, a revision of the document that `editor` has.
    pub(super) fn of(
        editor: &DocumentEditor,
        base: &DocumentEditor,
    ) -> Result<Delta, FormDataError> {
        let (mut here, mut there) = (Source::document(editor), Source::document(base));
        let now = Listing::of(&mut here)?;
        let mut was = Listing::of(&mut there)?;
        let mut pairs = Pairs::default();
        for page in &now.pages {
            if let Some(before) = was.page_of(page) {
                pairs.find((editor, page), (base, before), here.budget());
            }
        }
        let mut delta = Delta::default();
        for page in &mut was.pages {
            let gone = pairs.take_out(&now, base, page, there.budget());
            if !gone.is_empty() {
                delta.removed.insert(page.index, gone);
            }
        }
        pairs.count(&now, &was);

        let newest = editor.document().revisions().first();
        let size = newest.map_or(0, |newest| newest.byte_range.end);
        let fuel = COMPARED.saturating_add(size.saturating_mul(COMPARED_A_BYTE));
        let mut compared = Compared {
            held: editor.held_to(base.document(), fuel),
            sources: [&mut here, &mut there],
            pairs: &pairs,
        };
        for page in &now.pages {
            for (place, one) in &page.all {
                let at = (page.index, *place);
                let is_as_it_was = match pairs.left(at) {
                    Some(before) => compared.are_alike((&now, at), (&was, before))?,
                    None => false,
                };
                if is_as_it_was {
                    let windows = one.windows.iter();
                    let windows = windows.filter_map(|at| now.items.get(*at)?.index);
                    let its = windows.chain([*place]).map(|place| (page.index, place));
                    delta.unchanged.extend(its);
                } else {
                    delta.changed.entry(page.index).or_default().insert(*place);
                }
            }
        }
        for page in &now.pages {
            delta.call(page, was.page_of(page), &pairs);
        }
        match here.is_spent() || there.is_spent() {
            true => Err(FormDataError::TooLarge),
            false => Ok(delta),
        }
    }

    /// Says what those of `page` are called that have no name: what `was` calls them, that page
    /// as it was without those that are gone, and one that is new what nothing is called there,
    /// before the import or after.
    fn call(&mut self, page: &Page, was: Option<&Page>, pairs: &Pairs) {
        let mut last: HashMap<&str, usize> = HashMap::new();
        let mut new = Vec::new();
        for (place, made) in page
            .all
            .keys()
            .filter_map(|at| Some((*at, page.made(*at)?)))
        {
            let at = (page.index, place);
            let before = pairs.left(at).map(|(_, before)| before);
            match before.and_then(|before| was?.names.at(before)) {
                Some(name) => {
                    if parted(name).is_none_or(|(before, _)| before != made) {
                        last.insert(made, 1);
                    }
                    self.called.insert(at, name.to_owned());
                }
                None => new.push((at, made)),
            }
        }
        let is_known = |name: &str| was.is_some_and(|was| was.names.place(name).is_some());
        for (at, made) in new {
            let last = last.entry(made).or_default();
            let name = loop {
                *last += 1;
                let name = nth(made, *last);
                if !is_known(&name) {
                    break name;
                }
            };
            self.called.insert(at, name);
        }
    }

    /// Where those are that are not as they were, or of these the ones that are `asked` for. A
    /// place that is asked for and has no annotation is among them, to be told of.
    pub(super) fn places(
        &self,
        asked: Option<&BTreeMap<u32, Vec<usize>>>,
    ) -> BTreeMap<u32, Vec<usize>> {
        let Some(asked) = asked else {
            let changed = self.changed.iter();
            return changed
                .map(|(page, places)| (*page, places.iter().copied().collect()))
                .collect();
        };
        let asked = asked.iter().map(|(page, places)| {
            let is_new = |place: &usize| !self.unchanged.contains(&(*page, *place));
            (*page, places.iter().copied().filter(is_new).collect())
        });
        asked.collect()
    }
}

/// The annotations that a document has, by the pages that list any.
struct Listing {
    items: Vec<Item>,
    pages: Vec<Page>,
    /// Which of those pages is the first that each object is, by its number.
    objects: HashMap<u32, usize>,
}

/// A page and the annotations that it lists.
struct Page {
    index: u32,
    own: ObjRef,
    list: Annots,
    /// Its annotations but for windows, each where it is listed first.
    all: BTreeMap<usize, One>,
    /// Where each of them is that is an object, by its number.
    objects: HashMap<u32, usize>,
    /// What those are called that a file may have.
    names: Names,
    /// What the others are called that it holds in place.
    others: Names,
    answers: Vec<Option<Answer>>,
}

/// An annotation that a page lists.
struct One {
    own: Option<ObjRef>,
    is_in_files: bool,
    /// Its windows, by their places among the items of the document.
    windows: Vec<usize>,
}

impl Listing {
    fn of(source: &mut Source<'_>) -> Result<Listing, FormDataError> {
        let Gathered { items, left, .. } = Gathered::of_document(source, Which::All)?;
        let mut listed: BTreeMap<u32, BTreeMap<usize, bool>> = BTreeMap::new();
        for item in items.iter().filter(|item| item.owner.is_none()) {
            let page = listed.entry(item.page).or_default();
            page.extend(item.index.map(|place| (place, true)));
        }
        for left in &left {
            if let (AnnotationRefusal::Subtype, Some(page)) = (left.why, left.page) {
                listed.entry(page).or_default().insert(left.index, false);
            }
        }
        let references = source.editor.page_refs();
        let mut listing = Listing {
            pages: Vec::with_capacity(listed.len()),
            objects: HashMap::new(),
            items,
        };
        for (index, places) in listed {
            if let Some(own) = references.get(index as usize) {
                let place = listing.pages.len();
                listing.objects.entry(own.num).or_insert(place);
                listing.pages.push(Page::of(source, index, *own, places));
            }
        }
        for (at, window) in listing.items.iter().enumerate() {
            let owner = window.owner.and_then(|owner| listing.items.get(owner));
            let page = listing
                .pages
                .binary_search_by_key(&window.page, |it| it.index);
            let page = page.ok().and_then(|page| listing.pages.get_mut(page));
            let owner = owner.and_then(|owner| page?.all.get_mut(&owner.index?));
            if let Some(owner) = owner {
                owner.windows.push(at);
            }
        }
        Ok(listing)
    }

    fn page(&self, index: u32) -> Option<&Page> {
        let at = self.pages.binary_search_by_key(&index, |page| page.index);
        self.pages.get(at.ok()?)
    }

    /// The page that `page`, one of another revision, is here.
    fn page_of(&self, page: &Page) -> Option<&Page> {
        self.pages.get(*self.objects.get(&page.own.num)?)
    }

    fn one(&self, (page, place): Place) -> Option<&One> {
        self.page(page)?.all.get(&place)
    }

    /// What the annotation at `at` says of itself, and then what each of its windows does.
    fn said(&self, doc: &dyn Resolve, at: Place) -> Vec<Object> {
        let page = self.page(at.0);
        let own = page.and_then(|page| page.read(doc, at.1, |dict| said_by(doc, dict)));
        let windows = self.one(at).map(|one| one.windows.iter());
        let windows = windows.into_iter().flatten().filter_map(|at| {
            let window = self.items.get(*at)?;
            window.read(doc, |dict| said_by(doc, dict))
        });
        own.into_iter().chain(windows).collect()
    }

    /// Where the annotation is that the one at `at` answers.
    fn answered(&self, (page, place): Place) -> Option<Place> {
        let answer = self.page(page)?.answers.get(place).copied().flatten()?;
        Some((page, answer.to))
    }
}

impl Page {
    /// The page `index`, which is the object `own` and lists annotations at `places`, each with
    /// whether a file may have it.
    fn of(source: &mut Source<'_>, index: u32, own: ObjRef, places: BTreeMap<usize, bool>) -> Page {
        let doc = source.doc();
        let list = Annots::of(doc, own);
        let entries = list.entries();
        let all = places.into_iter().map(|(place, is_in_files)| {
            let own = entries.get(place).and_then(|entry| doc.object_named(entry));
            let one = One {
                own,
                is_in_files,
                windows: Vec::new(),
            };
            (place, one)
        });
        let all: BTreeMap<usize, One> = all.collect();
        let mut objects = HashMap::new();
        for (place, one) in &all {
            if let Some(own) = one.own {
                objects.entry(own.num).or_insert(*place);
            }
        }
        let is_held = |one: &One| !one.is_in_files && one.own.is_none();
        let held = all.iter().filter(|(_, one)| is_held(one));
        let held: Vec<usize> = held.map(|(place, _)| *place).collect();
        let every = 0..entries.len();
        Page {
            names: Names::of(doc, entries, every, |_, _, _| true, source.budget()),
            others: Names::of_others(doc, entries, held, source.budget()),
            answers: answers(doc, entries),
            index,
            own,
            all,
            objects,
            list,
        }
    }

    /// What `read` makes of the annotation at `place`.
    fn read<T>(&self, doc: &dyn Resolve, place: usize, read: impl FnOnce(&Dict) -> T) -> Option<T> {
        let annotation = Looked::at(doc, self.list.entries().get(place)?);
        annotation.as_dict().map(read)
    }

    /// What the annotation at `place` is called with all that say the same, where it has no name.
    fn made(&self, place: usize) -> Option<&str> {
        let name = self.names.at(place).filter(|_| self.names.is_made(place));
        Some(parted(name?)?.0)
    }

    /// Where `was` has the annotation at `place`, going by the object that it is.
    fn same_object(&self, place: usize, was: &Page) -> Option<usize> {
        was.objects.get(&self.all.get(&place)?.own?.num).copied()
    }

    /// The place after the last one where `was` has an annotation that still says the same, by
    /// what those are called that do. That is past them all where another one says so now.
    fn still_said(&self, was: &Page) -> HashMap<&str, usize> {
        let mut said: HashMap<&str, usize> = HashMap::new();
        for place in self.all.keys() {
            if let Some(made) = self.made(*place) {
                let there = self.same_object(*place, was);
                let there = there.filter(|there| was.made(*there) == Some(made));
                let last = said.entry(made).or_default();
                *last = (*last).max(there.map_or(usize::MAX, |there| there + 1));
            }
        }
        said
    }

    /// Whether an import can tell that an annotation here, which has no name and is called `now`
    /// by what it says, is the one that `was` has at `there` and that said something else. It
    /// has to be found by what it said as long as it is not there yet, and then by what it says
    /// now: so nothing there may say that, and here nothing else what it said, but for what
    /// `was` has before it, which is called there as it was when this one says something else.
    fn is_followed(now: &str, was: &Page, there: usize, still_said: &HashMap<&str, usize>) -> bool {
        let last = was.made(there).map(|before| still_said.get(before));
        let is_last = last.is_some_and(|last| last.is_none_or(|last| *last <= there));
        is_last && was.names.place(now).is_none()
    }
}

/// Which annotation of a revision each of a document is, where it is one.
#[derive(Default)]
struct Pairs {
    was: HashMap<Place, Place>,
    is: HashMap<Place, Place>,
    /// Those of the revision that are taken out of it with the ones that are gone.
    out: HashSet<Place>,
    /// The number of the object that each of the document is in the revision without those, or
    /// `None` where it is none there, by the number that it has here.
    numbers: HashMap<u32, Option<u32>>,
}

impl Pairs {
    /// Finds which annotations of `was` those of `page` are, each the same page and what it is
    /// read from.
    fn find(
        &mut self,
        (doc, page): (&dyn Resolve, &Page),
        (base, was): (&dyn Resolve, &Page),
        budget: &mut Copies,
    ) {
        let mut is_one = |place: usize, there: usize| {
            let one = page.read(doc, place, |now| {
                was.read(base, there, |was| is_same((doc, now), (base, was), budget))
            });
            one.flatten() == Some(true)
        };
        let mut rest = Vec::new();
        let still_said = page.still_said(was);
        // What those say now that said something else, no two of them the same.
        let mut said: HashSet<&str> = HashSet::new();
        for (place, one) in &page.all {
            let own = page.same_object(*place, was);
            let has_name = one.is_in_files && !page.names.is_made(*place);
            let there = match one.is_in_files {
                true if has_name => {
                    let name = page.names.at(*place);
                    let there = name.and_then(|name| was.names.place(name));
                    there.filter(|there| !was.names.is_made(*there))
                }
                true => own.filter(|there| {
                    let now = page.made(*place);
                    let is_new = now != was.made(*there);
                    let mut is_followed =
                        |now| Page::is_followed(now, was, *there, &still_said) && said.insert(now);
                    !is_new || now.is_some_and(&mut is_followed)
                }),
                false => own.filter(|there| was.all.get(there).is_some_and(|it| !it.is_in_files)),
            };
            match there.filter(|there| !one.is_in_files || is_one(*place, *there)) {
                Some(there) => self.join((page.index, *place), (was.index, there)),
                None if !has_name => rest.push((*place, one.is_in_files)),
                None => {}
            }
        }
        // What is no object, or another one, is known by its name or by what it says, those that
        // say the same in their order.
        let mut last: HashMap<(bool, &str), usize> = HashMap::new();
        for (place, is_in_files) in rest {
            let (names, known) = match is_in_files {
                true => (&page.names, &was.names),
                false => (&page.others, &was.others),
            };
            let Some(name) = names.at(place) else {
                continue;
            };
            let first = parted(name).filter(|_| names.is_made(place));
            let first = first.map(|(first, _)| (first, last.entry((is_in_files, first))));
            let there = match first {
                None => known.place(name).filter(|there| !known.is_made(*there)),
                Some((first, last)) => {
                    let last = last.or_default();
                    loop {
                        *last += 1;
                        let there = known.place(&nth(first, *last));
                        let is_taken = |there| self.is.contains_key(&(was.index, there));
                        match there {
                            Some(there) if !known.is_made(there) || is_taken(there) => {}
                            there => break there,
                        }
                    }
                }
            };
            if let Some(there) = there.filter(|there| is_one(place, *there)) {
                self.join((page.index, place), (was.index, there));
            }
        }
    }

    fn join(&mut self, now: Place, before: Place) {
        self.was.insert(now, before);
        self.is.insert(before, now);
    }

    /// Takes those out of `page`, one of the revision that `base` has, that are gone, with what
    /// goes along with them, and says where they are.
    fn take_out(
        &mut self,
        now: &Listing,
        base: &DocumentEditor,
        page: &mut Page,
        budget: &mut Copies,
    ) -> Vec<usize> {
        let is_gone = |place: usize| !self.is.contains_key(&(page.index, place));
        let gone = (page.all.iter()).filter(|(place, one)| one.is_in_files && is_gone(**place));
        let mut gone: Vec<usize> = gone.map(|(place, _)| *place).collect();
        if gone.is_empty() {
            return gone;
        }
        let mut out = base.places_with(page.own, &gone);
        // What goes along and is still there comes again, after all that stays. It would not be
        // found there by what it is called if one that said the same says something else by then.
        let made = |at: Place| now.page(at.0).and_then(|page| page.made(at.1));
        let stays = |place: &usize| self.is.get(&(page.index, *place)).copied();
        let again = out.iter().filter(|place| stays(place).is_some());
        let again: HashSet<&str> = again.filter_map(|place| page.made(*place)).collect();
        let is_changed =
            |place: &usize| stays(place).is_some_and(|at| made(at) != page.made(*place));
        let changed: Vec<usize> = page.all.keys().copied().filter(is_changed).collect();
        let mut said = changed.iter().filter_map(|place| page.made(*place));
        if said.any(|said| again.contains(said)) {
            for place in changed {
                if let Some(now) = self.is.remove(&(page.index, place)) {
                    self.was.remove(&now);
                    gone.push(place);
                }
            }
            gone.sort_unstable();
            out = base.places_with(page.own, &gone);
        }

        let out: BTreeSet<usize> = out.into_iter().collect();
        let entries = page.list.entries();
        let stay = (0..entries.len()).filter(|place| !out.contains(place));
        page.names = Names::of(base, entries, stay, |_, _, _| true, budget);
        self.out
            .extend(out.into_iter().map(|place| (page.index, place)));
        gone
    }

    /// Where the revision has the annotation at `at` when those that are gone are taken out.
    fn left(&self, at: Place) -> Option<Place> {
        let before = self.was.get(&at).copied();
        before.filter(|before| !self.out.contains(before))
    }

    /// Notes which objects the annotations of the document are in the revision.
    fn count(&mut self, now: &Listing, was: &Listing) {
        for page in &now.pages {
            for (place, one) in &page.all {
                let before = self.left((page.index, *place));
                let before = before.and_then(|before| was.one(before)?.own);
                if let Some(own) = one.own {
                    self.numbers.insert(own.num, before.map(|own| own.num));
                }
            }
        }
    }
}

/// The annotations of a document held against those of a revision of it.
struct Compared<'c, 'd> {
    held: HeldTo<'c>,
    /// The document's, and the revision's.
    sources: [&'c mut Source<'d>; 2],
    pairs: &'c Pairs,
}

impl Compared<'_, '_> {
    /// Whether the annotation at a place of the one says what the one of the other does.
    fn are_alike(
        &mut self,
        (now, place): (&Listing, Place),
        (was, before): (&Listing, Place),
    ) -> Result<bool, FormDataError> {
        let [here, there] = &self.sources;
        let answered = now.answered(place).map(|to| self.pairs.left(to));
        let ours = now.said(here.doc(), place);
        let theirs = was.said(there.doc(), before);
        if answered != was.answered(before).map(Some) || ours.len() != theirs.len() {
            return Ok(false);
        }
        for (one, other) in ours.iter().zip(&theirs) {
            if !self.is_one(one, other)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Whether two values say the same, with all that they reach and that is not the document's.
    fn is_one(&mut self, ours: &Object, theirs: &Object) -> Result<bool, FormDataError> {
        let [here, there] = &mut self.sources;
        let numbers = &self.pairs.numbers;
        let known = |one: Option<ObjRef>, other: Option<ObjRef>| {
            let is_apart = one.is_some_and(|one| here.is_apart(one));
            let is_apart = other.is_some_and(|other| there.is_apart(other)) || is_apart;
            let was = one.and_then(|one| numbers.get(&one.num).copied().unwrap_or(Some(one.num)));
            let is_one = was.is_some() && was == other.map(|other| other.num);
            if is_apart {
                return Some(is_one);
            }
            let (ours, theirs) = (layer_of(here, one?)?, layer_of(there, other?)?);
            Some(is_one && ours == theirs)
        };
        let is_one = self.held.are_alike(ours, theirs, known);
        is_one.ok_or(FormDataError::TooLarge)
    }
}

/// What `dict`, an annotation's, says of itself: not which page it is on and where it is in the
/// structure tree, and not which others it answers or is the window of.
fn said_by(doc: &dyn Resolve, dict: &Dict) -> Object {
    let others = [&b"IRT"[..], b"P", b"Parent", b"Popup"].map(|key| doc.intern(key));
    let places = PLACES.map(|key| doc.intern(key));
    let entries = dict.iter().filter(|(key, value)| {
        let names_other = others.contains(key) && value.as_objref().is_some();
        !names_other && !places.contains(key)
    });
    Object::Dict(entries.cloned().collect())
}

/// The name of the layer that `own` is, which may have none; `None` where it is no layer.
fn layer_of(source: &mut Source<'_>, own: ObjRef) -> Option<Option<String>> {
    let doc = source.doc();
    let object = doc.get(own).ok()?;
    let dict = object.as_dict()?;
    let is_layer = type_of(doc, dict).as_deref() == Some(b"OCG");
    is_layer.then(|| source.budget().text(doc, dict, b"Name"))
}
