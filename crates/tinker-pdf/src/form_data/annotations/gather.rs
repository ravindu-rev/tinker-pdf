//! Which annotations of a document go into a file, or are had of one, and why the others do
//! not.
//!
//! A pop-up window goes where the annotation does that it is of, whether or not a list has it:
//! it "shall not appear alone" (12.5.6.14). What an annotation answers is what [`answers`] has
//! it answer on its page, and is said by a name (Table 170).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use tinker_pdf_cos::resolve::Looked;
use tinker_pdf_cos::{
    answers, encode_text_string, Answer, Dict, ObjRef, Object, PdfString, Resolve,
};

use super::names::Names;
use super::source::{page_of, Source};
use super::{is_in_files, AnnotationRefusal, RefusedAnnotation, LISTED};
use crate::annotations::{kind_of, AnnotationKind, Annots};
use crate::form_data::FormDataError;

/// What each annotation costs that is told of, beside its kind.
const TOLD: usize = 48;

/// An annotation that goes along.
pub(super) struct Item {
    /// The page it is on: its place among the document's, or the number that its file says.
    pub(super) page: u32,
    /// Its place in the list that has it, or `None` for a window that none has.
    pub(super) index: Option<usize>,
    pub(super) kind: AnnotationKind,
    /// The object that it is, or `None` for one that a list has in place.
    pub(super) own: Option<ObjRef>,
    /// One that a list has in place.
    held: Option<Object>,
    /// Which of those that go along a window is of. It is that one's place in their list until
    /// all are found.
    pub(super) owner: Option<usize>,
    /// The name that it is answered by, where it has none that is its own.
    pub(super) name: Option<String>,
    /// The name of what it answers.
    pub(super) answers: Option<PdfString>,
    /// Whether it says that it answers something, and does not.
    pub(super) is_untied: bool,
}

impl Item {
    fn new(page: u32, kind: AnnotationKind, own: Option<ObjRef>) -> Item {
        Item {
            page,
            index: None,
            kind,
            own,
            held: None,
            owner: None,
            name: None,
            answers: None,
            is_untied: false,
        }
    }

    /// What `read` makes of its dictionary.
    pub(super) fn read<T>(&self, doc: &dyn Resolve, read: impl FnOnce(&Dict) -> T) -> Option<T> {
        match (self.own, &self.held) {
            (Some(own), _) => doc.get(own).ok()?.as_dict().map(read),
            (None, held) => held.as_ref()?.as_dict().map(read),
        }
    }
}

/// Which annotations of a document go along, of those that a file may have.
#[derive(Clone, Copy)]
pub(super) enum Which<'w> {
    All,
    /// Those at the places that this has for a page.
    At(&'w BTreeMap<u32, Vec<usize>>),
    /// Its markup annotations (12.5.6.2), or those of them that the user of this name made.
    Markup(Option<&'w str>),
}

/// The annotations of a document or of a file that go along, in the order of its lists, and
/// those that do not.
#[derive(Default)]
pub(super) struct Gathered {
    pub(super) items: Vec<Item>,
    pub(super) left: Vec<RefusedAnnotation>,
    seen: HashSet<Id>,
}

/// What tells an annotation from every other: the number of its object, or its place in the
/// list that this object is, or has.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Id {
    Object(u32),
    Place(Option<u32>, usize),
}

/// A list of annotations.
struct List<'l> {
    entries: &'l [Object],
    /// The object that it is, or else the one that has it.
    holder: Option<ObjRef>,
    /// The page of each, where it is on one.
    pages: Vec<Option<u32>>,
}

impl List<'_> {
    fn id(&self, place: usize, own: Option<ObjRef>) -> Id {
        match own {
            Some(own) => Id::Object(own.num),
            None => Id::Place(self.holder.map(|holder| holder.num), place),
        }
    }

    fn page(&self, place: usize) -> Option<u32> {
        self.pages.get(place).copied().flatten()
    }

    /// The annotation at `place`, on `page`.
    fn item(&self, place: usize, page: u32, kind: AnnotationKind, own: Option<ObjRef>) -> Item {
        let held = self.entries.get(place).filter(|_| own.is_none());
        Item {
            index: Some(place),
            held: held.cloned(),
            ..Item::new(page, kind, own)
        }
    }
}

/// A pop-up window that a list has.
struct Window {
    place: usize,
    own: Option<ObjRef>,
    is_asked: bool,
}

impl Gathered {
    /// Those of the document that `source` is that `which` means.
    pub(super) fn of_document(
        source: &mut Source<'_>,
        which: Which<'_>,
    ) -> Result<Gathered, FormDataError> {
        let pages = source.editor.page_refs();
        let mut gathered = Gathered::default();
        if let Which::At(places) = which {
            for (page, places) in places {
                let asked = places.iter().copied().collect();
                let reference = pages.get(*page as usize).copied();
                gathered.take_page(source, *page, reference, Some(&asked))?;
            }
            return Ok(gathered);
        }
        for (page, reference) in (0..=u32::MAX).zip(pages) {
            let asked = match which {
                Which::Markup(by) => Some(markup_of(source, reference, by)?),
                _ => None,
            };
            gathered.take_page(source, page, Some(reference), asked.as_ref())?;
        }
        Ok(gathered)
    }

    fn take_page(
        &mut self,
        source: &mut Source<'_>,
        page: u32,
        reference: Option<ObjRef>,
        asked: Option<&BTreeSet<usize>>,
    ) -> Result<(), FormDataError> {
        let annots = reference.map(|reference| Annots::of(source.doc(), reference));
        let entries = annots.as_ref().map(Annots::entries).unwrap_or_default();
        source.pay(entries.len().saturating_mul(LISTED))?;
        let list = List {
            entries,
            holder: annots.as_ref().and_then(Annots::object).or(reference),
            pages: vec![Some(page); entries.len()],
        };
        self.take(source, &list, asked)?;
        for place in asked
            .into_iter()
            .flat_map(|asked| asked.range(entries.len()..))
        {
            let why = AnnotationRefusal::NotThere;
            self.leave(source, Some(page), *place, AnnotationKind::Unreadable, why)?;
        }
        Ok(())
    }

    /// Those of `annots`, the list of the file that `source` is, or the ones that are `asked` for.
    pub(super) fn of_file(
        source: &mut Source<'_>,
        annots: &Annots,
        asked: Option<&BTreeSet<usize>>,
    ) -> Result<Gathered, FormDataError> {
        let (doc, entries) = (source.doc(), annots.entries());
        source.pay(entries.len().saturating_mul(LISTED))?;
        let page = doc.intern(b"Page");
        let pages = entries.iter().map(|entry| {
            let annotation = Looked::at(doc, entry);
            page_of(&Looked::key(doc, annotation.as_dict()?, page))
        });
        let list = List {
            entries,
            holder: annots.object(),
            pages: pages.collect(),
        };
        let mut gathered = Gathered::default();
        gathered.take(source, &list, asked)?;
        Ok(gathered)
    }

    /// Adds those of `list` that are `asked` for, or all of them, with their windows.
    fn take(
        &mut self,
        source: &mut Source<'_>,
        list: &List<'_>,
        asked: Option<&BTreeSet<usize>>,
    ) -> Result<(), FormDataError> {
        let doc = source.doc();
        let (mut items, mut windows) = (Vec::new(), Vec::new());
        for (place, entry) in list.entries.iter().enumerate() {
            let is_asked = asked.is_none_or(|asked| asked.contains(&place));
            let own = doc.object_named(entry);
            let annotation = Looked::at(doc, entry);
            let kind = annotation.as_dict().map(|dict| kind_of(doc, dict));
            let kind = kind.unwrap_or(AnnotationKind::Unreadable);
            if kind == AnnotationKind::Popup {
                windows.push(Window {
                    place,
                    own,
                    is_asked,
                });
                continue;
            }
            if !is_asked {
                continue;
            }
            let page = list.page(place);
            let why = match page {
                _ if kind == AnnotationKind::Unreadable => AnnotationRefusal::Unreadable,
                _ if !is_in_files(&kind) => AnnotationRefusal::Subtype,
                None => AnnotationRefusal::NoPage,
                Some(page) if self.seen.insert(list.id(place, own)) => {
                    items.push(list.item(place, page, kind, own));
                    continue;
                }
                Some(_) => AnnotationRefusal::Listed,
            };
            self.leave(source, page, place, kind, why)?;
        }

        let mut found = self.windows_of(doc, list, &items, &windows);
        items.append(&mut found);
        // One that the list does not have comes after the annotation it is of.
        crate::sort::by_key(&mut items, |item| {
            (item.index.or(item.owner), item.index.is_none())
        });
        let at: HashMap<usize, usize> = (items.iter().enumerate())
            .filter_map(|(at, item)| Some((item.index?, at)))
            .collect();
        for Window { place, own, .. } in windows.iter().filter(|window| window.is_asked) {
            if at.contains_key(place) {
                continue;
            }
            let why = match self.seen.contains(&list.id(*place, *own)) {
                true => AnnotationRefusal::Listed,
                false => AnnotationRefusal::Window,
            };
            self.leave(
                source,
                list.page(*place),
                *place,
                AnnotationKind::Popup,
                why,
            )?;
        }

        tie(source, list, &mut items, &at)?;
        let first = self.items.len();
        for item in &mut items {
            let owner = item.owner.and_then(|place| at.get(&place));
            item.owner = owner.map(|owner| first + owner);
        }
        self.items.append(&mut items);
        Ok(())
    }

    /// The windows of `items`, which are of `list`, those among them that the list has too. One
    /// that says by its `/Parent` whose it is is that one's, and any other is of the first whose
    /// `/Popup` names it.
    fn windows_of(
        &mut self,
        doc: &dyn Resolve,
        list: &List<'_>,
        items: &[Item],
        listed: &[Window],
    ) -> Vec<Item> {
        let [parent, popup] = [&b"Parent"[..], b"Popup"].map(|key| doc.intern(key));
        let owners: HashMap<u32, &Item> = (items.iter())
            .filter_map(|item| Some((item.own?.num, item)))
            .collect();
        // Whose `window` says that it is, `None` within where that does not go along.
        let owner_of = |window: &Dict| {
            let owner = doc.object_named(window.get(parent)?)?;
            doc.get(owner).ok()?.as_dict()?;
            Some(owners.get(&owner.num).copied())
        };
        let mut places: HashMap<u32, usize> = HashMap::new();
        for Window { place, own, .. } in listed {
            if let Some(own) = own {
                places.entry(own.num).or_insert(*place);
            }
        }

        let mut found = Vec::new();
        let mut add = |place: Option<usize>, own: Option<ObjRef>, owner: &Item| {
            let kind = AnnotationKind::Popup;
            let (id, item) = match (place, own) {
                (Some(place), own) => {
                    (list.id(place, own), list.item(place, owner.page, kind, own))
                }
                (None, Some(own)) => (Id::Object(own.num), Item::new(owner.page, kind, Some(own))),
                (None, None) => return,
            };
            if self.seen.insert(id) {
                let owner = owner.index;
                found.push(Item { owner, ..item });
            }
        };
        for item in items {
            let named = item.read(doc, |dict| doc.object_named(dict.get(popup)?));
            let Some(own) = named.flatten() else {
                continue;
            };
            let Ok(window) = doc.get(own) else {
                continue;
            };
            let window = window.as_dict();
            let window = window.filter(|it| kind_of(doc, it) == AnnotationKind::Popup);
            if let Some(owner) = window.and_then(|it| owner_of(it).unwrap_or(Some(item))) {
                add(places.get(&own.num).copied(), Some(own), owner);
            }
        }
        for Window { place, own, .. } in listed {
            let window = list.entries.get(*place).map(|entry| Looked::at(doc, entry));
            let window = window.as_ref().and_then(|window| window.as_dict());
            if let Some(owner) = window.and_then(|it| owner_of(it).flatten()) {
                add(Some(*place), *own, owner);
            }
        }
        found
    }

    /// Tells of an annotation that does not go along.
    fn leave(
        &mut self,
        source: &mut Source<'_>,
        page: Option<u32>,
        index: usize,
        kind: AnnotationKind,
        why: AnnotationRefusal,
    ) -> Result<(), FormDataError> {
        source.pay(TOLD + kind.as_name().len())?;
        self.left.push(RefusedAnnotation {
            page,
            index,
            kind,
            why,
        });
        Ok(())
    }
}

/// Where `page` lists its markup annotations, or those of them that the user called `by` made.
/// Who that is their `/T` says (Table 170), and for all of a group the one of its primary: what
/// a subordinate has there "shall be ignored" (12.5.6.2).
fn markup_of(
    source: &mut Source<'_>,
    page: ObjRef,
    by: Option<&str>,
) -> Result<BTreeSet<usize>, FormDataError> {
    let doc = source.doc();
    let annots = Annots::of(doc, page);
    let entries = annots.entries();
    source.pay(entries.len().saturating_mul(LISTED))?;
    let is_markup = |entry: &Object| {
        let annotation = Looked::at(doc, entry);
        let kind = annotation.as_dict().map(|dict| kind_of(doc, dict));
        kind.is_some_and(|kind| kind.is_markup())
    };
    let markup = entries.iter().enumerate();
    let markup = markup.filter(|(_, entry)| is_markup(entry));
    let mut markup: BTreeSet<usize> = markup.map(|(place, _)| place).collect();
    if let Some(by) = by {
        let primaries = primaries(&answers(doc, entries));
        let mut is_by: HashMap<usize, bool> = HashMap::new();
        markup.retain(|place| {
            let primary = primaries.get(*place).copied().unwrap_or(*place);
            *is_by.entry(primary).or_insert_with(|| {
                let annotation = entries.get(primary).map(|entry| Looked::at(doc, entry));
                let annotation = annotation.as_ref().and_then(|it| it.as_dict());
                let user = annotation.and_then(|dict| source.budget().text(doc, dict, b"T"));
                user.as_deref() == Some(by)
            })
        });
    }
    Ok(markup)
}

/// The primary of the group that each annotation of a list is in, or itself where it is in none,
/// by what they answer.
fn primaries(answers: &[Option<Answer>]) -> Vec<usize> {
    let mut primaries: Vec<Option<usize>> = vec![None; answers.len()];
    let mut way = Vec::new();
    for start in 0..answers.len() {
        let mut place = start;
        // None is gone over again, and there is no ring of them ([`answers`]).
        let primary = loop {
            if let Some(known) = primaries.get(place).copied().flatten() {
                break known;
            }
            way.push(place);
            match answers.get(place).copied().flatten() {
                Some(answer) if answer.in_group => place = answer.to,
                _ => break place,
            }
        };
        for place in way.drain(..) {
            if let Some(slot) = primaries.get_mut(place) {
                *slot = Some(primary);
            }
        }
    }
    let primaries = primaries.into_iter().enumerate();
    primaries
        .map(|(place, primary)| primary.unwrap_or(place))
        .collect()
}

/// Has each of `items`, those of `list` that go along, name what it answers, and has that be
/// called so. `at` has where each is among them by its place in the list.
fn tie(
    source: &mut Source<'_>,
    list: &List<'_>,
    items: &mut [Item],
    at: &HashMap<usize, usize>,
) -> Result<(), FormDataError> {
    let doc = source.doc();
    let [irt, nm] = [&b"IRT"[..], b"NM"].map(|key| doc.intern(key));
    // A file has the name of what is answered there, and a document has the annotation itself.
    let mut refer = Vec::new();
    for (at, item) in items.iter_mut().enumerate() {
        let called = item
            .index
            .and_then(|place| source.called.get(&(item.page, place)));
        item.name = called.cloned();
        let says = item.read(doc, |dict| {
            (*Looked::key(doc, dict, irt)).as_string().cloned()
        });
        let is_said = item.read(doc, |dict| dict.contains_key(irt));
        match says.flatten() {
            Some(name) => {
                source.pay(name.bytes.len())?;
                item.answers = Some(name);
            }
            None if is_said == Some(true) => refer.push(at),
            None => {}
        }
    }
    if refer.is_empty() {
        return Ok(());
    }

    let answers = answers(doc, list.entries);
    let mut of_page: HashMap<u32, Vec<usize>> = HashMap::new();
    for (place, page) in list.pages.iter().enumerate() {
        if let Some(page) = page {
            of_page.entry(*page).or_default().push(place);
        }
    }
    let mut names: HashMap<u32, Names> = HashMap::new();
    for item in refer {
        let Some(item) = items.get_mut(item) else {
            continue;
        };
        let answer = item.index.and_then(|place| *answers.get(place)?);
        // Both are on one page (Table 170).
        let to = answer.map(|answer| answer.to);
        let to = to.filter(|to| list.page(*to) == Some(item.page));
        let names = names.entry(item.page).or_insert_with(|| {
            let places = of_page.get(&item.page).into_iter().flatten().copied();
            Names::of(doc, list.entries, places, |_, _, _| true, source.budget())
        });
        let Some((to, name)) = to.and_then(|to| Some((to, names.at(to)?))) else {
            item.is_untied = true;
            continue;
        };
        source.pay(name.len())?;
        if names.is_made(to) {
            let version = source.editor.text_version();
            let called = source.called.get(&(item.page, to));
            let name = called.map_or(name, String::as_str);
            item.answers = Some(encode_text_string(name, version));
            if let Some(to) = at.get(&to).and_then(|to| items.get_mut(*to)) {
                to.name = Some(name.to_owned());
            }
        } else if let Some(entry) = list.entries.get(to) {
            let annotation = Looked::at(doc, entry);
            let name = annotation.as_dict().map(|dict| Looked::key(doc, dict, nm));
            item.answers = name.and_then(|name| name.as_string().cloned());
        }
    }
    Ok(())
}
