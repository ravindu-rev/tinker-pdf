//! What a document says of pages it has no longer, taken out of it.
//!
//! [`DocumentEditor::keep_pages`] and [`DocumentEditor::delete_page`] take a
//! page out of the page tree. Something else in the document may name it all
//! the same, and what is named a save writes: the page would go along in the
//! file, with everything on it, where nobody sees it. So a save writes the
//! document without what names one ([`DocumentEditor::without_removed_pages`]).
//! The editor keeps it: until it is saved a page may come back, by a rollback
//! or put among the page tree's kids again, and then it is the page it was,
//! and what led to it leads there.
//!
//! What names a page is taken out so that what is left is whole, each kind of
//! it in its own way:
//!
//! - An item of the outline (12.3.3) that goes to such a page is left out, and
//!   the items under it take its place. One that goes nowhere itself, a
//!   heading, is left out with the last item under it.
//! - The name of a destination there (12.3.2.3) is taken out of its table, and
//!   what goes by the name goes nowhere, as what names the page itself does. An
//!   action that is one of a chain (12.6.2) leaves the others.
//! - A link that has nowhere to go then is not there: one exists to be
//!   followed (12.5.6.5).
//! - A field (12.7.3) loses the widgets it has there and goes with the last of
//!   them, and the form goes with its last field.
//! - An article (12.4.3) goes on from the bead before to the one after, and
//!   goes with its last.
//! - A structure element (14.7.2) loses the content it has there, and goes with
//!   the last of it, out of the trees that find elements too (14.7.4.4) and from
//!   among the headers of a table's cell (14.8.5.7).
//! - A part of the document (ISO 32000-2, 14.12) begins and ends on pages there
//!   are, and goes with the last of them.
//! - Whatever else names the page, or something that went with it, names it no
//!   longer.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use super::save::refs_in;
use super::shared::SharedSet;
use super::{without, DocumentEditor};
use crate::limits;
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};
use crate::resolve::{behind, integer, integer_at, Resolve};
use crate::trees;

/// The kinds of view a destination may ask for (12.3.2.2).
const VIEWS: [&[u8]; 8] = [
    b"XYZ", b"Fit", b"FitH", b"FitV", b"FitR", b"FitB", b"FitBH", b"FitBV",
];

/// The entries by which an action names the one annotation or field it is
/// about, without which it does nothing (12.6.4).
const ABOUT: [&[u8]; 4] = [b"T", b"TA", b"AN", b"Annotation"];

/// The names this reads by, interned once.
struct Keys {
    views: [Name; 8],
    about: [Name; 4],
    kind: Name,
    to: Name,
    to_structure: Name,
    destination: Name,
    action: Name,
    next: Name,
    file: Name,
    go_to: Name,
    elsewhere: [Name; 2],
    thread: Name,
    kids: Name,
    page: Name,
    object: Name,
    link: Name,
    id: Name,
    owner: Name,
    table: Name,
    headers: Name,
}

impl Keys {
    fn new(of: &DocumentEditor) -> Keys {
        let name = |name: &[u8]| of.intern(name);
        Keys {
            views: VIEWS.map(name),
            about: ABOUT.map(name),
            kind: name(b"S"),
            to: name(b"D"),
            to_structure: name(b"SD"),
            destination: name(b"Dest"),
            action: name(b"A"),
            next: name(b"Next"),
            file: name(b"F"),
            go_to: name(b"GoTo"),
            elsewhere: [&b"GoToR"[..], b"GoToE"].map(name),
            thread: name(b"Thread"),
            kids: name(b"K"),
            page: name(b"Pg"),
            object: name(b"Obj"),
            link: name(b"Link"),
            id: name(b"ID"),
            owner: name(b"O"),
            table: name(b"Table"),
            headers: name(b"Headers"),
        }
    }
}

/// What is gone, and what went with it.
struct Gone {
    keys: Keys,
    /// The pages the document was opened with, in order: a destination may
    /// name one by its place.
    order: Vec<u32>,
    /// The pages it has no longer, and every other object there is no place
    /// for without them, by their numbers.
    objects: BTreeSet<u32>,
    /// The names of destinations on such a page.
    names: BTreeSet<Vec<u8>>,
    /// Where in the list of articles each one is by then.
    articles: Vec<Option<i64>>,
    /// The structure elements that stay, and the page what an element has in it
    /// is on where that names none itself.
    elements: BTreeMap<u32, Option<u32>>,
    /// The identifiers of elements that do not, and of none that does.
    ids: BTreeSet<Vec<u8>>,
    /// How many more actions are followed: a chain may lead back into itself.
    steps: Cell<usize>,
}

impl Gone {
    fn has(&self, value: &Object) -> bool {
        value
            .as_objref()
            .is_some_and(|at| self.objects.contains(&at.num))
    }
}

/// What a value is without what is gone.
enum Told {
    /// What it was.
    Same,
    /// Something else.
    Anew(Object),
    /// Nothing.
    Gone,
}

/// An item of the outline, with those under it.
struct Item {
    at: ObjRef,
    dict: Dict,
    under: Vec<Item>,
}

/// A structure element, before it is known whether it stays.
struct Element {
    at: u32,
    /// The page its content is on where that names none.
    page: Option<u32>,
    /// The element it is in, by its place in the list of them.
    above: Option<usize>,
    /// What it is identified by (`/ID`).
    id: Option<Vec<u8>>,
    /// Whether something in it stays, and whether something is gone.
    stays: bool,
    lost: bool,
}

impl DocumentEditor {
    /// This editor as a save writes it where a page operation took pages out
    /// of the document: one over the same document, holding the same edits,
    /// that has forgotten them ([`DocumentEditor::forget_removed_pages`]); and
    /// that has none of what nothing leads to, where it was asked for that
    /// ([`DocumentEditor::shed_loose`]). `None` where neither is, and a save
    /// writes this one.
    ///
    /// What it allocates it takes from this one's next number on, and this one
    /// does not know of it: the numbers are what a save writes and nothing
    /// an edit may name.
    ///
    /// Plumbing, hidden as [`DocumentEditor::record_copy`] is: the facade's
    /// append asks two things of the update of one editor, and settles it once
    /// for both.
    #[doc(hidden)]
    #[must_use]
    pub fn without_removed_pages(&self) -> Option<DocumentEditor> {
        if self.gone_pages().is_empty() && !self.sheds_loose {
            return None;
        }
        let mut settled = self.twin();
        settled.forget_removed_pages();
        if self.sheds_loose {
            settled.delete_loose();
        }
        Some(settled)
    }

    /// Another editor over the same document that holds the same edits, for a
    /// save to write what it makes of them. It keeps no journal, and what
    /// nothing leads to it leaves where it is.
    pub(super) fn twin(&self) -> DocumentEditor {
        DocumentEditor {
            doc: Arc::clone(&self.doc),
            overlay: self.overlay.clone(),
            deleted: self.deleted.clone(),
            next: self.next,
            page_order: self.page_order.clone(),
            removed_pages: self.removed_pages.clone(),
            sheds_loose: false,
            trailer: self.trailer.clone(),
            encrypted_source: self.encrypted_source,
            copies: self.copies.clone(),
            grafted: self.grafted.clone(),
            drawings: self.drawings.clone(),
            whereabouts: super::threads::Whereabouts::default(),
            segments: Vec::new(),
            work: self.work.clone(),
            revision: self.revision,
            left_out: self.left_out,
            stand_ins: self.stand_ins.clone(),
            rich_texts: self.rich_texts.clone(),
            note: None,
            journal: None,
        }
    }

    /// The pages a page operation took out that are not back, by their
    /// numbers. One that has been made a template since is out of the page
    /// tree on purpose, and stays in the document (12.7.6).
    fn gone_pages(&self) -> BTreeSet<u32> {
        if self.removed_pages.is_empty() {
            return BTreeSet::new();
        }
        let kept = crate::sort::set(self.page_refs().iter().map(|page| page.num));
        let template = self.intern(b"Template");
        let is_gone = |page: &u32| {
            let itself = || self.dict_of(ObjRef::new(*page, 0));
            !kept.contains(page)
                && itself().and_then(|page| self.resolve_key(&page, Name::TYPE).as_name())
                    != Some(template)
        };
        let removed = self.removed_pages.iter();
        crate::sort::set(removed.filter(is_gone))
    }

    /// Takes out of the document what it says of the pages that a page
    /// operation took out of it, so that nothing leads to one of them and a
    /// save that writes what is reached writes none. Returns whether there are
    /// any.
    ///
    /// Plumbing, hidden as [`DocumentEditor::record_copy`] is: the facade's
    /// pieces of a split document are made with it, and no page is put back
    /// into one.
    #[doc(hidden)]
    pub fn forget_removed_pages(&mut self) -> bool {
        let _entry = self.enter("forget_removed_pages");
        let had = crate::pages::index_or_walked(&self.doc);
        let order: Vec<u32> = had.pages().iter().map(|page| page.reference.num).collect();
        let mut gone = Gone {
            keys: Keys::new(self),
            objects: self.gone_pages(),
            order,
            names: BTreeSet::new(),
            articles: Vec::new(),
            elements: BTreeMap::new(),
            ids: BTreeSet::new(),
            steps: Cell::new(limits::MAX_TREE_ENTRIES),
        };
        self.removed_pages = SharedSet::default();
        if gone.objects.is_empty() {
            return false;
        }
        let mut places = self.what_is_on(&mut gone);
        self.forget_fields(&mut gone);
        self.forget_beads(&mut gone);
        self.forget_parts(&mut gone);
        self.empty_elements(&mut gone);
        self.forget_names(&mut gone);
        self.links_nowhere(&mut gone, &mut places);
        self.forget_elements(&gone, &places);
        self.forget_items(&gone);
        self.forget_mentions(&gone);
        true
    }

    /// Labels each page, now one after another, as the page was that stood at
    /// the place said of it, where the document labels its pages (12.4.2).
    ///
    /// Plumbing, as [`DocumentEditor::forget_removed_pages`] is.
    #[doc(hidden)]
    pub fn label_as_at(&mut self, places: &[u32]) {
        let _entry = self.enter("label_as_at");
        let [labels, style, start] = [&b"PageLabels"[..], b"S", b"St"].map(|key| self.intern(key));
        let Some(had) = self
            .catalog()
            .and_then(|catalog| catalog.get(labels).cloned())
        else {
            return;
        };
        let ranges = crate::sort::map(trees::number_tree_of(self, &had));
        if ranges.is_empty() {
            return;
        }
        let mut now = Vec::new();
        // Of the page before, the range it was in and how far on in it.
        let mut before: Option<(Option<i64>, i64)> = None;
        for (place, was) in (0i64..).zip(places) {
            let was = i64::from(*was);
            let range = ranges.range(..=was).next_back();
            let on = range.map_or(0, |(first, _)| was.saturating_sub(*first));
            let first = range.map(|(first, _)| *first);
            let label = range.map(|(_, label)| self.resolve(label));
            let label = label.and_then(|label| label.as_dict().cloned());
            // One that has no number is the same all along.
            let counts = label
                .as_ref()
                .is_some_and(|label| label.contains_key(style));
            let goes_on = before.is_some_and(|(range, had)| {
                range == first && (!counts || had.saturating_add(1) == on)
            });
            before = Some((first, on));
            if goes_on {
                continue;
            }
            let mut label = label.unwrap_or_default();
            if counts && on > 0 {
                let number = self.resolve_key(&label, start).as_int();
                let number = number.unwrap_or(1).max(1);
                label.insert(start, Object::Int(number.saturating_add(on)));
            }
            if label.is_empty() {
                label.insert(Name::TYPE, self.name_object(b"PageLabel"));
            }
            now.push((place, Object::Dict(label)));
        }
        // Labels that are another page's are worse than none.
        let root = self.add_number_tree(now).ok();
        self.put_page_labels(root);
    }

    /// The entry `key` of the catalog, resolved, where it is a dictionary.
    fn under_catalog(&self, key: Name) -> Option<Dict> {
        let catalog = self.catalog()?;
        self.resolve_key(&catalog, key).as_dict().cloned()
    }

    /// Has the entry `key` of the catalog be `dict`, in the object it is in
    /// where it is one, or none.
    fn state_under_catalog(&mut self, key: Name, dict: Option<Dict>) {
        let Some(dict) = dict else {
            self.update_catalog(|catalog| *catalog = without(catalog, key));
            return;
        };
        let catalog = self.catalog();
        let at = catalog.and_then(|catalog| self.object_named(catalog.get(key)?));
        match at {
            Some(at) => {
                self.put_dict_stated(at, dict);
            }
            None => {
                self.update_catalog(|catalog| {
                    catalog.insert(key, Object::Dict(dict));
                });
            }
        }
    }

    /// Adds what is on the pages that are gone, and on no other, to what is:
    /// their annotations, and the beads of their articles. Returns the places
    /// all of that and the pages have in the structure's tree of parents.
    fn what_is_on(&self, gone: &mut Gone) -> BTreeSet<i64> {
        let [on, own] = [&b"StructParents"[..], b"StructParent"].map(|key| self.intern(key));
        let pages: Vec<ObjRef> = gone.objects.iter().map(|at| ObjRef::new(*at, 0)).collect();
        let mut places = BTreeSet::new();
        for page in &pages {
            let page = self.dict_of(*page).unwrap_or_default();
            places.extend(self.resolve_key(&page, on).as_int());
        }
        for key in [&b"Annots"[..], b"B"].map(|key| self.intern(key)) {
            let listed = |page: &ObjRef| -> Vec<ObjRef> {
                let page = self.dict_of(*page).unwrap_or_default();
                let listed = self.resolve_key(&page, key);
                let items = listed.as_array().into_iter().flatten();
                items.filter_map(Object::as_objref).collect()
            };
            let mut stay = BTreeSet::new();
            for page in self.page_refs() {
                stay.extend(listed(&page).iter().map(|at| at.num));
            }
            for at in pages.iter().flat_map(listed) {
                if !stay.contains(&at.num) {
                    let itself = self.dict_of(at).unwrap_or_default();
                    places.extend(self.resolve_key(&itself, own).as_int());
                    gone.objects.insert(at.num);
                }
            }
        }
        places
    }

    /// Adds the links of the pages there are to what is gone that go nowhere
    /// without it, and their places in the tree of parents to `places`.
    fn links_nowhere(&self, gone: &mut Gone, places: &mut BTreeSet<i64>) {
        let [listed, own] = [&b"Annots"[..], b"StructParent"].map(|key| self.intern(key));
        for page in self.page_refs() {
            let page = self.dict_of(page).unwrap_or_default();
            let listed = self.resolve_key(&page, listed);
            let items = listed.as_array().into_iter().flatten();
            for at in items.filter_map(Object::as_objref) {
                let link = self.dict_of(at).filter(|link| self.is_led_away(link, gone));
                if let Some(link) = link {
                    gone.objects.insert(at.num);
                    places.extend(self.resolve_key(&link, own).as_int());
                }
            }
        }
    }

    /// Whether `annotation` is a link that has nowhere to go without what is
    /// gone.
    fn is_led_away(&self, annotation: &Dict, gone: &Gone) -> bool {
        self.resolve_key(annotation, Name::SUBTYPE).as_name() == Some(gone.keys.link)
            && self.leads(annotation, gone) == Some(false)
    }

    /// Whether `dict`, an annotation or an item of the outline, goes anywhere
    /// without what is gone, where it went somewhere with it.
    fn leads(&self, dict: &Dict, gone: &Gone) -> Option<bool> {
        let to = dict.get(gone.keys.destination);
        let to = to.map(|to| !self.leads_there(to, gone));
        let action = dict.get(gone.keys.action);
        let action = action.map(|action| !matches!(self.told(action, gone, 0), Told::Gone));
        match (to, action) {
            (None, None) => None,
            (to, action) => Some(to == Some(true) || action == Some(true)),
        }
    }

    /// Adds the fields whose widgets are all gone to what is, and takes the
    /// form out of the catalog with the last of them.
    fn forget_fields(&mut self, gone: &mut Gone) {
        let [form_key, fields, packets] =
            [&b"AcroForm"[..], b"Fields", b"XFA"].map(|key| self.intern(key));
        let Some(form) = self.under_catalog(form_key) else {
            return;
        };
        let fields = self.resolve_key(&form, fields);
        let mut met = BTreeMap::new();
        let mut stay = false;
        for field in fields.as_array().into_iter().flatten() {
            stay |= !self.field_is_gone(field, gone, &mut met, 0);
        }
        if !met.values().any(|gone| *gone) {
            return;
        }
        // The packets of an XFA form (12.7.8) say every field over again, with
        // what is in it.
        match stay {
            false => self.state_under_catalog(form_key, None),
            true if form.contains_key(packets) => {
                self.state_under_catalog(form_key, Some(without(&form, packets)));
            }
            true => {}
        }
    }

    /// Whether `field` is gone: a widget that is, or a field all of whose
    /// widgets and fields are.
    fn field_is_gone(
        &self,
        field: &Object,
        gone: &mut Gone,
        met: &mut BTreeMap<u32, bool>,
        depth: u32,
    ) -> bool {
        let Some(at) = field.as_objref() else {
            return false;
        };
        if let Some(known) = met.get(&at.num) {
            return *known;
        }
        let mut is_gone = gone.objects.contains(&at.num);
        met.insert(at.num, is_gone);
        if is_gone || depth > limits::MAX_NEST_DEPTH {
            return is_gone;
        }
        let field = self.dict_of(at).unwrap_or_default();
        let kids = self.resolve_key(&field, Name::KIDS);
        for (index, kid) in kids.as_array().into_iter().flatten().enumerate() {
            let kid = self.field_is_gone(kid, gone, met, depth + 1);
            is_gone = kid && (index == 0 || is_gone);
        }
        if is_gone {
            gone.objects.insert(at.num);
            met.insert(at.num, true);
        }
        is_gone
    }

    /// Has the articles go on past the beads that are gone, which is what a
    /// bead on a page that is gone is too.
    fn forget_beads(&mut self, gone: &mut Gone) {
        let [threads, first, before, on, of] =
            [&b"Threads"[..], b"F", b"V", b"P", b"T"].map(|key| self.intern(key));
        let next = self.intern(b"N");
        let Some(catalog) = self.catalog() else {
            return;
        };
        let listed = self.resolve_key(&catalog, threads);
        let mut place = 0;
        for thread in listed.as_array().into_iter().flatten() {
            let itself = thread
                .as_objref()
                .and_then(|at| Some((at, self.dict_of(at)?)));
            let mut beads = Vec::new();
            let mut met = BTreeSet::new();
            let mut at = itself
                .as_ref()
                .and_then(|(_, thread)| thread.get_ref(first));
            while let Some(bead) = at.filter(|_| met.len() < limits::MAX_TREE_ENTRIES) {
                let dict = met.insert(bead.num).then(|| self.dict_of(bead)).flatten();
                let Some(dict) = dict else {
                    break;
                };
                at = dict.get_ref(next);
                beads.push((bead, dict));
            }
            let had = beads.len();
            beads.retain(|(at, bead)| {
                let page = bead.get(on);
                let is_gone = gone.objects.contains(&at.num) || page.is_some_and(|on| gone.has(on));
                if is_gone {
                    gone.objects.insert(at.num);
                }
                !is_gone
            });
            let (Some((thread, mut itself)), true) = (itself, beads.len() < had) else {
                gone.articles.push(Some(place));
                place += 1;
                continue;
            };
            let around: Vec<ObjRef> = beads.iter().map(|(at, _)| *at).collect();
            let (Some(head), Some(tail)) = (around.first(), around.last()) else {
                gone.objects.insert(thread.num);
                gone.articles.push(None);
                continue;
            };
            gone.articles.push(Some(place));
            place += 1;
            for (index, (at, mut bead)) in beads.into_iter().enumerate() {
                let follows = around.get(index + 1).unwrap_or(head);
                let led = index.checked_sub(1).and_then(|index| around.get(index));
                bead.insert(next, Object::Ref(*follows));
                bead.insert(before, Object::Ref(*led.unwrap_or(tail)));
                if index == 0 {
                    bead.insert(of, Object::Ref(thread));
                }
                self.put_dict_stated(at, bead);
            }
            itself.insert(first, Object::Ref(*head));
            self.put_dict_stated(thread, itself);
        }
    }

    /// Takes the structure elements that are gone, and what stood at `places`,
    /// out of the trees elements are found by.
    fn forget_elements(&mut self, gone: &Gone, places: &BTreeSet<i64>) {
        let [root_key, parents, names] =
            [&b"StructTreeRoot"[..], b"ParentTree", b"IDTree"].map(|key| self.intern(key));
        let Some(mut root) = self.under_catalog(root_key) else {
            return;
        };
        let mut changed = false;
        if let Some(tree) = root.get(parents).cloned() {
            let mut had = trees::number_tree_of(self, &tree);
            // Of two for one place a lookup finds the first.
            had.dedup_by_key(|(place, _)| *place);
            let mut left = Vec::with_capacity(had.len());
            let mut same = true;
            for (place, value) in had {
                let told = match places.contains(&place) {
                    true => Told::Gone,
                    false => self.parents_left(&value, gone),
                };
                match (told, value) {
                    (Told::Same, value) => left.push((place, value)),
                    (Told::Anew(list), Object::Ref(at)) => {
                        self.put_stated(at, list);
                        left.push((place, Object::Ref(at)));
                    }
                    (Told::Anew(list), _) => {
                        left.push((place, list));
                        same = false;
                    }
                    (Told::Gone, _) => same = false,
                }
            }
            if !same {
                changed = true;
                root = without(&root, parents);
                let left = Some(left).filter(|left| !left.is_empty());
                if let Some(Ok(tree)) = left.map(|left| self.add_number_tree_stated(left)) {
                    root.insert(parents, Object::Ref(tree));
                }
            }
        }
        if let Some(tree) = root.get(names).cloned() {
            let mut left = trees::name_tree_of(self, &tree);
            let had = left.len();
            left.retain(|(_, element)| !gone.has(element));
            if left.len() < had {
                changed = true;
                root = without(&root, names);
                let left = Some(left).filter(|left| !left.is_empty());
                if let Some(Ok(tree)) = left.map(|left| self.rewrite_name_tree(left)) {
                    root.insert(names, Object::Ref(tree));
                }
            }
        }
        if changed {
            self.state_under_catalog(root_key, Some(root));
        }
    }

    /// What the tree of parents has for one place, which is an element or a
    /// list of them by the number of the content each has: a place in it stays
    /// where what it was for is gone (14.7.4.4).
    fn parents_left(&self, value: &Object, gone: &Gone) -> Told {
        if gone.has(value) {
            return Told::Gone;
        }
        let listed = self.resolve(value);
        let Some(items) = listed.as_array() else {
            return Told::Same;
        };
        if !items.iter().any(|item| gone.has(item)) {
            return Told::Same;
        }
        let left = items.iter().map(|item| match gone.has(item) {
            true => Object::Null,
            false => item.clone(),
        });
        let left: Vec<Object> = left.collect();
        match left.iter().all(Object::is_null) {
            true => Told::Gone,
            false => Told::Anew(Object::Array(left)),
        }
    }

    /// Adds the structure elements to what is gone that had something in them
    /// on a page that is, and have nothing in them any more.
    fn empty_elements(&self, gone: &mut Gone) {
        let Some(root) = self.under_catalog(self.intern(b"StructTreeRoot")) else {
            return;
        };
        let Keys {
            kind,
            kids,
            page,
            object,
            id,
            ..
        } = gone.keys;
        let mut elements: Vec<Element> = Vec::new();
        let mut met = BTreeSet::new();
        let under = |dict: &Dict, above: Option<usize>| dict.get(kids).cloned().map(|k| (k, above));
        let is_element = |dict: &Dict| self.resolve_key(dict, kind).as_name().is_some();
        let mut waiting: Vec<(Object, Option<usize>)> = under(&root, None).into_iter().collect();
        while let Some((item, above)) = waiting.pop() {
            let of = above.and_then(|above| elements.get(above));
            let on = of.and_then(|of| of.page);
            let itself = item.as_objref();
            let first = itself.is_none_or(|at| met.insert(at.num));
            let resolved = self.resolve(&item);
            let is_gone = match &*resolved {
                Object::Array(items) if first => {
                    waiting.extend(items.iter().map(|item| (item.clone(), above)));
                    continue;
                }
                Object::Dict(dict) if is_element(dict) => match itself {
                    Some(at) if first => {
                        waiting.extend(under(dict, Some(elements.len())));
                        let own = dict.get_ref(page).map(|page| page.num);
                        let id = self.resolve_key(dict, id);
                        elements.push(Element {
                            at: at.num,
                            page: own.or(on),
                            above,
                            id: id.as_string().map(|id| id.bytes.clone()),
                            stays: false,
                            lost: own.is_some_and(|page| gone.objects.contains(&page)),
                        });
                        continue;
                    }
                    Some(_) => false,
                    None => dict.get(page).is_some_and(|page| gone.has(page)),
                },
                // Content of the page, or an object on it (14.7.4).
                Object::Dict(dict) => {
                    let there = match dict.get(page) {
                        Some(page) => gone.has(page),
                        None => on.is_some_and(|page| gone.objects.contains(&page)),
                    };
                    there || dict.get(object).is_some_and(|object| gone.has(object))
                }
                Object::Int(_) => on.is_some_and(|page| gone.objects.contains(&page)),
                _ => continue,
            };
            if let Some(at) = itself.filter(|_| is_gone) {
                gone.objects.insert(at.num);
            }
            if let Some(of) = above.and_then(|above| elements.get_mut(above)) {
                of.stays |= !is_gone;
                of.lost |= is_gone;
            }
        }
        let mut ids = BTreeSet::new();
        // Each is in the list after the one it is in.
        while let Some(element) = elements.pop() {
            let is_gone = element.lost && !element.stays;
            match is_gone {
                true => {
                    gone.objects.insert(element.at);
                    gone.ids.extend(element.id);
                }
                false => {
                    gone.elements.insert(element.at, element.page);
                    ids.extend(element.id);
                }
            }
            let above = element.above.and_then(|above| elements.get_mut(above));
            if let Some(above) = above {
                above.stays |= !is_gone;
                above.lost |= is_gone;
            }
        }
        gone.ids.retain(|id| !ids.contains(id));
    }

    /// Has the parts of the document begin and end on pages it has: one that
    /// has none of its own is gone, and so is one whose parts all are.
    fn forget_parts(&mut self, gone: &mut Gone) {
        let [root, top, parts, part, start, end] = [
            &b"DPartRoot"[..],
            b"DPartRootNode",
            b"DParts",
            b"DPart",
            b"Start",
            b"End",
        ]
        .map(|key| self.intern(key));
        let top = self.under_catalog(root).and_then(|root| root.get_ref(top));
        let Some(top) = top else {
            return;
        };
        // The first page of each and its last, as they are now.
        let mut pages: BTreeMap<u32, (ObjRef, ObjRef)> = BTreeMap::new();
        for page in self.page_refs() {
            let of = self.dict_of(page).and_then(|page| page.get_ref(part));
            if let Some(of) = of {
                pages.entry(of.num).or_insert((page, page)).1 = page;
            }
        }
        // Each before those in it.
        let mut listed = Vec::new();
        let mut met = BTreeSet::new();
        let mut waiting = vec![top];
        while let Some(at) = waiting.pop() {
            let dict = met.insert(at.num).then(|| self.dict_of(at)).flatten();
            let Some(dict) = dict else {
                continue;
            };
            let mut under = Vec::new();
            refs_in(&self.resolve_key(&dict, parts), &mut under, 0);
            waiting.extend(&under);
            listed.push((at, dict, under));
        }
        while let Some((at, dict, under)) = listed.pop() {
            if dict.contains_key(start) {
                let Some((first, last)) = pages.get(&at.num) else {
                    gone.objects.insert(at.num);
                    continue;
                };
                let mut now = dict.clone();
                now.insert(start, Object::Ref(*first));
                if first != last || dict.contains_key(end) {
                    now.insert(end, Object::Ref(*last));
                }
                if now != dict {
                    self.put_dict_stated(at, now);
                }
                continue;
            }
            let had = under.len();
            let left = under
                .iter()
                .filter(|part| !gone.objects.contains(&part.num));
            match left.count() {
                0 if had > 0 => {
                    gone.objects.insert(at.num);
                }
                left if left < had => {
                    // They are listed in rows, and a row is not left empty.
                    let rows = self.resolve_key(&dict, parts);
                    let rows = rows.as_array().into_iter().flatten().filter_map(|row| {
                        let row = self.resolve(row);
                        let row = row.as_array().into_iter().flatten();
                        let row: Vec<Object> =
                            row.filter(|part| !gone.has(part)).cloned().collect();
                        (!row.is_empty()).then_some(Object::Array(row))
                    });
                    let rows = rows.collect();
                    let mut dict = dict;
                    dict.insert(parts, Object::Array(rows));
                    self.put_dict_stated(at, dict);
                }
                _ => {}
            }
        }
        if gone.objects.contains(&top.num) {
            self.state_under_catalog(root, None);
        }
    }

    /// Takes the names of what is gone out of the tables under `/Names`
    /// (7.7.4), and out of the catalog's own table of destinations.
    fn forget_names(&mut self, gone: &mut Gone) {
        let destinations = self.intern(b"Dests");
        let mut known = BTreeSet::new();
        let (tables, _) = self.names_dictionary();
        for (key, tree) in tables.iter() {
            let mut left = trees::name_tree_of(self, tree);
            let had = left.len();
            left.retain(|(name, value)| {
                if *key != destinations {
                    return !matches!(self.told(value, gone, 0), Told::Gone);
                }
                let stays = !self.leads_there(value, gone);
                // Of two under one name a lookup finds the first.
                if known.insert(name.clone()) && !stays {
                    gone.names.insert(name.clone());
                }
                stays
            });
            if left.len() < had {
                let left = Some(left).filter(|left| !left.is_empty());
                let tree = left.map(|left| self.rewrite_name_tree(left));
                let tree = tree.and_then(Result::ok);
                self.set_names_entry(*key, tree.map(Object::Ref));
            }
        }
        let Some(table) = self.under_catalog(destinations) else {
            return;
        };
        let mut left = Dict::new();
        for (name, value) in table.iter() {
            if !self.leads_there(value, gone) {
                left.insert(*name, value.clone());
                continue;
            }
            // A name both have is the tree's (12.3.2.3).
            let name = self.doc.name_bytes(*name).map(|name| name.to_vec());
            gone.names.extend(name.filter(|name| !known.contains(name)));
        }
        if left.len() < table.len() {
            let left = Some(left).filter(|left| !left.is_empty());
            self.state_under_catalog(destinations, left);
        }
    }

    /// Takes the items out of the outline that lead to what is gone.
    fn forget_items(&mut self, gone: &Gone) {
        let [outlines, first, last] =
            [&b"Outlines"[..], b"First", b"Last"].map(|key| self.intern(key));
        let at = self.catalog().and_then(|catalog| catalog.get_ref(outlines));
        let Some((at, mut root)) = at.and_then(|at| self.dictionary_at(at)) else {
            return;
        };
        let items = self.items(root.get_ref(first), first, gone, &mut BTreeSet::new(), 0);
        let mut same = true;
        let left = self.items_left(items, gone, &mut same);
        if same {
            return;
        }
        let Some((head, tail, visible)) = self.link_items(left, at, gone) else {
            // Nor is a document opened with an outline it does not have.
            let [mode, with_outline] =
                [&b"PageMode"[..], b"UseOutlines"].map(|key| self.intern(key));
            let opens = self.catalog();
            let opens = opens.and_then(|catalog| self.resolve_key(&catalog, mode).as_name());
            self.update_catalog(|catalog| {
                *catalog = without(catalog, outlines);
                if opens == Some(with_outline) {
                    *catalog = without(catalog, mode);
                }
            });
            return;
        };
        root.insert(first, Object::Ref(head));
        root.insert(last, Object::Ref(tail));
        root.insert(Name::COUNT, Object::Int(visible));
        self.put_dict_stated(at, root);
    }

    /// The items from `next` on, each with those under it, as far as the
    /// outline is read.
    fn items(
        &self,
        mut next: Option<ObjRef>,
        first: Name,
        gone: &Gone,
        met: &mut BTreeSet<u32>,
        depth: u32,
    ) -> Vec<Item> {
        let mut items = Vec::new();
        while let Some(at) = next {
            let ends = depth > limits::MAX_NEST_DEPTH || items.len() >= limits::MAX_TREE_ENTRIES;
            if ends || !met.insert(at.num) {
                break;
            }
            let Some(dict) = self.dict_of(at) else {
                break;
            };
            next = dict.get_ref(gone.keys.next);
            let under = self.items(dict.get_ref(first), first, gone, met, depth + 1);
            items.push(Item { at, dict, under });
        }
        items
    }

    /// `items` without those that lead to what is gone.
    fn items_left(&self, items: Vec<Item>, gone: &Gone, same: &mut bool) -> Vec<Item> {
        let mut left = Vec::with_capacity(items.len());
        for mut item in items {
            let had = item.under.len();
            item.under = self.items_left(item.under, gone, same);
            let leads = self.leads(&item.dict, gone);
            match leads.unwrap_or(had == 0 || !item.under.is_empty()) {
                true => left.push(item),
                false => {
                    *same = false;
                    left.append(&mut item.under);
                }
            }
        }
        left
    }

    /// Has `items` be what is under `above`, one after another, and returns
    /// the first, the last and how many are seen of them and of what is under
    /// them (12.3.3 Table 153).
    fn link_items(
        &mut self,
        items: Vec<Item>,
        above: ObjRef,
        gone: &Gone,
    ) -> Option<(ObjRef, ObjRef, i64)> {
        let [first, last, before] = [&b"First"[..], b"Last", b"Prev"].map(|key| self.intern(key));
        let next = gone.keys.next;
        let at: Vec<ObjRef> = items.iter().map(|item| item.at).collect();
        let mut seen = 0;
        for (index, item) in items.into_iter().enumerate() {
            let had = item.dict;
            let is_open = integer_at(self, &had, Name::COUNT).is_some_and(|count| count > 0);
            let under = self.link_items(item.under, item.at, gone);
            let mut dict = had.clone();
            dict.insert(Name::PARENT, Object::Ref(above));
            let led = index
                .checked_sub(1)
                .and_then(|index| at.get(index))
                .copied();
            for (key, to) in [
                (before, led),
                (next, at.get(index + 1).copied()),
                (first, under.map(|(first, _, _)| first)),
                (last, under.map(|(_, last, _)| last)),
            ] {
                match to {
                    Some(to) => {
                        dict.insert(key, Object::Ref(to));
                    }
                    None if dict.contains_key(key) => dict = without(&dict, key),
                    None => {}
                }
            }
            seen += 1;
            match under {
                Some((_, _, under)) => {
                    let count = if is_open { under } else { -under };
                    dict.insert(Name::COUNT, Object::Int(count));
                    seen += if is_open { under } else { 0 };
                }
                None => dict = without(&dict, Name::COUNT),
            }
            if dict != had {
                self.put_dict_stated(item.at, dict);
            }
        }
        Some((*at.first()?, *at.last()?, seen))
    }

    /// Has every object that is reached without what is gone name none of it.
    fn forget_mentions(&mut self, gone: &Gone) {
        let pages = self.page_refs();
        let is_page = crate::sort::set(pages.iter().map(|page| page.num));
        // The page tree is written anew, over the pages there are.
        let tree = crate::sort::map(self.page_tree_updates());
        let mut waiting = pages;
        for (_, value) in self.merged_trailer().iter() {
            refs_in(value, &mut waiting, 0);
        }
        let mut met = BTreeSet::new();
        let mut told = Vec::new();
        while let Some(at) = waiting.pop() {
            if gone.objects.contains(&at.num) || !met.insert(at.num) {
                continue;
            }
            let Ok(object) = Resolve::get(self, at) else {
                continue;
            };
            let as_written = tree.get(&at.num);
            refs_in(as_written.unwrap_or(&object), &mut waiting, 0);
            if as_written.is_some() && !is_page.contains(&at.num) {
                continue;
            }
            // A destination and an action that leads away are told where they
            // are named, and only there is it known in which document they go;
            // and so is what a reference leads to.
            let itself = match (&*object, gone.elements.get(&at.num)) {
                (Object::Ref(_), _) => Told::Same,
                (Object::Array(items), _) if self.is_destination(items, gone) => Told::Same,
                (object, page) => match object.as_dict() {
                    Some(action) if page.is_none() && self.goes_there(action, gone) => Told::Same,
                    Some(dict) => self.told_entries(dict, page.copied(), gone, 0),
                    None => self.told(object, gone, 0),
                },
            };
            if let Told::Anew(object) = itself {
                told.push((at, object));
            }
        }
        for (at, object) in told {
            match object {
                Object::Dict(dict) => {
                    self.put_dict_stated(at, dict);
                }
                other => self.put_stated(at, other),
            }
        }
    }

    /// Whether `target`, what a destination names first, is gone: a page, a
    /// structure element (ISO 32000-2, 12.3.2.3), or, as some writers have it
    /// where the standard does not, a page by its place.
    fn is_there(&self, target: &Object, gone: &Gone) -> bool {
        let place = || integer(self, target).and_then(|place| Self::page_at(place, gone));
        gone.has(target) || place().is_some_and(|page| gone.objects.contains(&page))
    }

    /// The page that stood at `place`.
    fn page_at(place: i64, gone: &Gone) -> Option<u32> {
        gone.order.get(usize::try_from(place).ok()?).copied()
    }

    /// Whether `value`, a destination (12.3.2) or what a name of one stands
    /// for, leads to what is gone.
    fn leads_there(&self, value: &Object, gone: &Gone) -> bool {
        let mut value = self.resolve(value);
        if let Some(named) = value.as_dict() {
            value = self.resolve_key(named, gone.keys.to);
        }
        match &*value {
            Object::Array(items) => items
                .first()
                .is_some_and(|target| self.is_there(target, gone)),
            Object::String(name) => gone.names.contains(&name.bytes),
            Object::Name(name) => {
                let name = self.doc.name_bytes(*name);
                name.is_some_and(|name| gone.names.contains(&*name))
            }
            _ => false,
        }
    }

    /// Whether `dict` is an action that leads to what is gone or is about it
    /// alone.
    fn goes_there(&self, dict: &Dict, gone: &Gone) -> bool {
        let keys = &gone.keys;
        let Some(kind) = self.resolve_key(dict, keys.kind).as_name() else {
            return false;
        };
        if kind == keys.go_to {
            // The place in the structure counts before the one on a page (ISO
            // 32000-2, 12.6.4.2).
            let leads = [keys.to_structure, keys.to].map(|key| dict.get(key));
            let mut leads = leads.into_iter().flatten();
            let there = |to: &Object| self.leads_there(to, gone);
            return leads.next().is_some_and(there) && leads.all(there);
        }
        if kind == keys.thread && !dict.contains_key(keys.file) {
            let Some(to) = dict.get(keys.to) else {
                return false;
            };
            return match integer(self, to) {
                Some(place) => usize::try_from(place)
                    .ok()
                    .and_then(|place| gone.articles.get(place))
                    .is_some_and(Option::is_none),
                None => gone.has(to),
            };
        }
        let about = keys.about.iter().filter_map(|key| dict.get(*key));
        about.into_iter().any(|about| gone.has(about))
    }

    /// What is left of an action that leads to what is gone: what follows it.
    /// The first of several takes its place, and the others follow what that
    /// one is followed by, which is the order they were in (12.6.2).
    fn followed(&self, action: &Dict, gone: &Gone, depth: u32) -> Told {
        let Some(steps) = gone.steps.get().checked_sub(1) else {
            return Told::Gone;
        };
        gone.steps.set(steps);
        let next = gone.keys.next;
        let after = |action: &Dict| -> Vec<Object> {
            let listed = self.resolve_key(action, next);
            let items = match listed.as_array() {
                Some(items) => items.to_vec(),
                None => action.get(next).cloned().into_iter().collect(),
            };
            let left = items.into_iter();
            let left = left.filter_map(|item| match self.told(&item, gone, depth + 1) {
                Told::Same => Some(item),
                Told::Anew(item) => Some(item),
                Told::Gone => None,
            });
            left.collect()
        };
        let mut left = after(action).into_iter();
        let Some(first) = left.next() else {
            return Told::Gone;
        };
        let others: Vec<Object> = left.collect();
        if others.is_empty() {
            return Told::Anew(first);
        }
        let Some(mut first) = self.resolve(&first).as_dict().cloned() else {
            return Told::Gone;
        };
        let mut then = after(&first);
        then.extend(others);
        first.insert(next, Object::Array(then));
        Told::Anew(Object::Dict(first))
    }

    /// `value` without what is gone.
    fn told(&self, value: &Object, gone: &Gone, depth: u32) -> Told {
        if depth > limits::MAX_NEST_DEPTH {
            return Told::Same;
        }
        match value {
            Object::Ref(_) if gone.has(value) => Told::Gone,
            // What is an object of its own is told where it is, but for a
            // destination and an action, which go where they are named.
            Object::Ref(_) => match &*self.resolve(value) {
                Object::Array(items) if self.is_destination(items, gone) => {
                    self.told_items(items, gone, depth)
                }
                Object::Dict(action) if self.goes_there(action, gone) => {
                    self.followed(action, gone, depth)
                }
                _ => Told::Same,
            },
            Object::Array(items) => self.told_items(items, gone, depth),
            Object::Dict(action) if self.goes_there(action, gone) => {
                self.followed(action, gone, depth)
            }
            Object::Dict(link) if self.is_led_away(link, gone) => Told::Gone,
            Object::Dict(dict) => self.told_entries(dict, None, gone, depth),
            _ => Told::Same,
        }
    }

    /// Whether `items` are a destination as one is written (12.3.2.2).
    fn is_destination(&self, items: &[Object], gone: &Gone) -> bool {
        let [Object::Ref(_) | Object::Int(_), kind, ..] = items else {
            return false;
        };
        let kind = behind(self, kind, Object::as_name);
        kind.is_some_and(|kind| gone.keys.views.contains(&kind))
    }

    fn told_items(&self, items: &[Object], gone: &Gone, depth: u32) -> Told {
        if self.is_destination(items, gone) {
            let Some(target) = items.first() else {
                return Told::Same;
            };
            if self.is_there(target, gone) {
                return Told::Gone;
            }
            // A place is another page's by now, so the page is named itself.
            let page = integer(self, target).and_then(|place| Self::page_at(place, gone));
            let Some(page) = page else {
                return Told::Same;
            };
            let named = Object::Ref(ObjRef::new(page, 0));
            let rest = items.iter().skip(1).cloned();
            return Told::Anew(Object::Array(std::iter::once(named).chain(rest).collect()));
        }
        let mut left = Vec::with_capacity(items.len());
        let mut same = true;
        for item in items {
            match self.told(item, gone, depth + 1) {
                Told::Same => left.push(item.clone()),
                Told::Anew(item) => {
                    left.push(item);
                    same = false;
                }
                Told::Gone => same = false,
            }
        }
        match same {
            true => Told::Same,
            false => Told::Anew(Object::Array(left)),
        }
    }

    /// `dict` without what is gone: an entry for each it has something left
    /// of. `element` is said of a structure element: the page what is in it is
    /// on where that names none.
    fn told_entries(
        &self,
        dict: &Dict,
        element: Option<Option<u32>>,
        gone: &Gone,
        depth: u32,
    ) -> Told {
        let keys = &gone.keys;
        let kind = self.resolve_key(dict, keys.kind).as_name();
        // Where an action goes in another document is no place in this one
        // (12.6.4.3, 12.6.4.4).
        let elsewhere = kind.is_some_and(|kind| keys.elsewhere.contains(&kind));
        let thread = kind == Some(keys.thread) && !dict.contains_key(keys.file);
        let mut left = Dict::with_capacity(dict.len());
        let mut same = true;
        for (key, value) in dict.iter() {
            let told = match (*key, element) {
                (key, _) if elsewhere && key == keys.to => Told::Same,
                (key, _) if thread && key == keys.to => integer(self, value)
                    .and_then(|place| {
                        let now = gone.articles.get(usize::try_from(place).ok()?);
                        now.copied().flatten().filter(|now| *now != place)
                    })
                    .map_or(Told::Same, |now| Told::Anew(Object::Int(now))),
                (key, _) if key == keys.destination && self.leads_there(value, gone) => Told::Gone,
                (key, Some(page)) if key == keys.kids => {
                    self.told_content(value, page, gone, depth)
                }
                (key, _)
                    if key == keys.headers
                        && self.resolve_key(dict, keys.owner).as_name() == Some(keys.table) =>
                {
                    self.told_headers(value, gone)
                }
                _ => self.told(value, gone, depth + 1),
            };
            match told {
                Told::Same => {
                    left.insert(*key, value.clone());
                }
                Told::Anew(value) => {
                    left.insert(*key, value);
                    same = false;
                }
                Told::Gone => same = false,
            }
        }
        match same {
            true => Told::Same,
            false => Told::Anew(Object::Dict(left)),
        }
    }

    /// The headers of a table's cell, which it has by their identifiers
    /// (14.8.5.7), without those that are gone.
    fn told_headers(&self, headers: &Object, gone: &Gone) -> Told {
        let listed = self.resolve(headers);
        let Some(items) = listed.as_array() else {
            return Told::Same;
        };
        let stays = |item: &&Object| {
            let id = self.resolve(item);
            !id.as_string()
                .is_some_and(|id| gone.ids.contains(&id.bytes))
        };
        let left: Vec<Object> = items.iter().filter(stays).cloned().collect();
        match (left.len() == items.len(), left.is_empty()) {
            (true, _) => Told::Same,
            (false, true) => Told::Gone,
            (false, false) => Told::Anew(Object::Array(left)),
        }
    }

    /// What a structure element has in it without what is gone, where `page` is
    /// the page of what names none itself.
    fn told_content(&self, kids: &Object, page: Option<u32>, gone: &Gone, depth: u32) -> Told {
        let keys = &gone.keys;
        let away = page.is_some_and(|page| gone.objects.contains(&page));
        let told = |item: &Object| match &*self.resolve(item) {
            Object::Int(_) if away => Told::Gone,
            Object::Dict(dict) if self.resolve_key(dict, keys.kind).as_name().is_none() => {
                let there = match dict.get(keys.page) {
                    Some(page) => gone.has(page),
                    None => away,
                };
                let object = dict.get(keys.object);
                match there || object.is_some_and(|object| gone.has(object)) {
                    true => Told::Gone,
                    false => self.told(item, gone, depth + 1),
                }
            }
            _ => self.told(item, gone, depth + 1),
        };
        let listed = self.resolve(kids);
        let Some(items) = listed.as_array() else {
            return told(kids);
        };
        let mut left = Vec::with_capacity(items.len());
        let mut same = true;
        for item in items {
            match told(item) {
                Told::Same => left.push(item.clone()),
                Told::Anew(item) => {
                    left.push(item);
                    same = false;
                }
                Told::Gone => same = false,
            }
        }
        match (same, left.is_empty()) {
            (true, _) => Told::Same,
            (false, true) => Told::Gone,
            (false, false) => Told::Anew(Object::Array(left)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::space::tests::{at, editor, holds};
    use super::*;

    /// A document of four pages, objects 3 to 6, with `catalog` in its catalog
    /// and `more` objects, which has the first and the third page left and has
    /// forgotten the others.
    fn left(catalog: &str, more: &[(u32, &str)]) -> DocumentEditor {
        let catalog = format!("<< /Type /Catalog /Pages 2 0 R {catalog} >>");
        let mut objects = vec![
            (1, catalog.as_str()),
            (
                2,
                "<< /Type /Pages /Count 4 /Kids [3 0 R 4 0 R 5 0 R 6 0 R] \
                 /MediaBox [0 0 100 100] >>",
            ),
        ];
        for page in 3..=6 {
            if more.iter().all(|(number, _)| *number != page) {
                objects.push((page, "<< /Type /Page /Parent 2 0 R >>"));
            }
        }
        objects.extend_from_slice(more);
        let mut editor = editor(&objects);
        assert!(editor.keep_pages(&[0, 2]));
        assert!(editor.forget_removed_pages());
        let reached = reached(&editor);
        assert!(
            !reached.contains(&4) && !reached.contains(&6),
            "{reached:?}"
        );
        editor
    }

    /// The numbers of the objects a save that drops the others writes.
    fn reached(editor: &DocumentEditor) -> BTreeSet<u32> {
        let tree = crate::sort::map(editor.page_tree_updates());
        let mut waiting = Vec::new();
        for (_, value) in editor.merged_trailer().iter() {
            refs_in(value, &mut waiting, 0);
        }
        let mut met = BTreeSet::new();
        while let Some(at) = waiting.pop() {
            if met.insert(at.num) {
                let object = tree.get(&at.num).cloned().or_else(|| editor.get(at));
                refs_in(&object.unwrap_or(Object::Null), &mut waiting, 0);
            }
        }
        met
    }

    #[test]
    fn a_link_goes_with_the_page_it_goes_to() {
        let link = |does: &str| format!("<< /Subtype /Link /Rect [0 0 9 9] {does} >>");
        // What each does, and what it does then, which is nothing for one that
        // is not on its page any more.
        let cases = [
            ("/Dest [4 0 R /Fit]", ""),
            ("/Dest [5 0 R /Fit]", "/Dest [5 0 R /Fit]"),
            ("/Dest (there)", ""),
            ("/Dest (here)", "/Dest (here)"),
            ("/Dest /Old", ""),
            // A page by its place is another's now, so it is named itself.
            ("/Dest [2 /Fit]", "/Dest [5 0 R /Fit]"),
            ("/Dest [3 /Fit]", ""),
            ("/Dest 30 0 R", "/Dest [5 0 R /FitH 9]"),
            // One that went nowhere before is as it was.
            ("/H /N", "/H /N"),
            // In another document it is no place in this one.
            (
                "/A << /S /GoToR /F (other.pdf) /D [3 /Fit] >>",
                "/A << /S /GoToR /F (other.pdf) /D [3 /Fit] >>",
            ),
            (
                "/A << /S /GoToR /F (other.pdf) /D 30 0 R >>",
                "/A << /S /GoToR /F (other.pdf) /D 30 0 R >>",
            ),
            ("/A << /S /GoTo /D [6 0 R /XYZ 0 0 0] >>", ""),
            (
                "/A << /S /GoTo /D (there) /Next << /S /URI /URI (x) >> >>",
                "/A << /S /URI /URI (x) >>",
            ),
            // The others follow what the first of them is followed by.
            (
                "/A << /S /GoTo /D (there) /Next [31 0 R << /S /GoTo /D [5 0 R /Fit] >>] >>",
                "/A << /S /URI /URI (y) /Next [<< /S /Named /N /Print >> \
                 << /S /GoTo /D [5 0 R /Fit] >>] >>",
            ),
            (
                "/A << /S /URI /URI (z) /Next [<< /S /GoTo /D [4 0 R /Fit] >> 31 0 R] >>",
                "/A << /S /URI /URI (z) /Next [31 0 R] >>",
            ),
        ];
        let numbers = 10u32..;
        let links: Vec<(u32, String)> = numbers
            .clone()
            .zip(cases.iter().map(|(does, _)| link(does)))
            .collect();
        let annotations: Vec<String> = links.iter().map(|(at, _)| format!("{at} 0 R")).collect();
        let page = format!(
            "<< /Type /Page /Parent 2 0 R /Annots [{}] >>",
            annotations.join(" ")
        );
        let mut more = vec![
            (3, page.as_str()),
            (30, "[2 /FitH 9]"),
            (31, "<< /S /URI /URI (y) /Next << /S /Named /N /Print >> >>"),
        ];
        more.extend(links.iter().map(|(at, link)| (*at, link.as_str())));
        let editor = left(
            "/OpenAction [4 0 R /Fit] /Dests << /Old [6 0 R /Fit] /Kept [3 0 R /Fit] >> \
             /Names << /Dests << /Names [(here) [3 0 R /Fit] (there) << /D [4 0 R /Fit] >>] >> >>",
            &more,
        );
        let mut stay = String::new();
        for (number, (_, does)) in numbers.zip(cases).filter(|(_, (_, does))| !does.is_empty()) {
            holds(&editor, number, &link(does));
            stay.push_str(&format!("{number} 0 R "));
        }
        holds(
            &editor,
            3,
            &format!("<< /Type /Page /Parent 2 0 R /Annots [{stay}] >>"),
        );
        let catalog = editor.catalog().expect("a catalog");
        assert!(!catalog.contains_key(editor.intern(b"OpenAction")));
        let old = catalog
            .get_dict(editor.intern(b"Dests"))
            .expect("the old table");
        assert_eq!(old.len(), 1);
        assert!(old.contains_key(editor.intern(b"Kept")));
        let names = catalog
            .get_dict(editor.intern(b"Names"))
            .expect("the tables");
        let names = names
            .get_ref(editor.intern(b"Dests"))
            .expect("a tree of its own");
        let names: Vec<_> = trees::name_tree_in(&editor, names);
        assert_eq!(names.len(), 1);
        assert_eq!(names[0].0, b"here");
    }

    /// Of two entries under one name a lookup finds the first, and by that one it is
    /// judged whether what goes by the name goes anywhere. Each of them stays or goes
    /// by itself, in the numbers of the file.
    #[test]
    fn a_name_given_twice_is_what_its_first_entry_says() {
        let link = |to: &str| format!("<< /Subtype /Link /Rect [0 0 9 9] /Dest ({to}) >>");
        let [here, there] = ["here", "there"].map(link);
        let editor = left(
            "/Names << /Dests << /Names [(here) [3 0 R /XYZ 1.23456789 2.5 null] \
             (here) [4 0 R /Fit] (there) [6 0 R /Fit] (there) [5 0 R /FitH 9.87654321]] >> >>",
            &[
                (3, "<< /Type /Page /Parent 2 0 R /Annots [10 0 R 11 0 R] >>"),
                (10, &here),
                (11, &there),
            ],
        );
        holds(
            &editor,
            3,
            "<< /Type /Page /Parent 2 0 R /Annots [10 0 R] >>",
        );
        holds(&editor, 10, &here);
        let names = editor.under_catalog(editor.intern(b"Names"));
        let tree = names.and_then(|names| names.get_ref(editor.intern(b"Dests")));
        holds(
            &editor,
            tree.expect("a tree of its own").num,
            "<< /Names [(here) [3 0 R /XYZ 1.23456789 2.5 null] \
             (there) [5 0 R /FitH 9.87654321]] >>",
        );
    }

    /// As it is with the names of elements, and with what the content of a page is
    /// for.
    #[test]
    fn an_element_found_twice_is_the_first() {
        let editor = left(
            "/StructTreeRoot 20 0 R",
            &[
                (3, "<< /Type /Page /Parent 2 0 R /StructParents 0 >>"),
                (4, "<< /Type /Page /Parent 2 0 R /StructParents 1 >>"),
                (
                    20,
                    "<< /Type /StructTreeRoot /K [22 0 R 23 0 R] \
                      /ParentTree << /Nums [0 [22 0 R] 0 [23 0 R] 1 [23 0 R]] >> \
                      /IDTree << /Names [(one) 22 0 R (one) 23 0 R] >> >>",
                ),
                (22, "<< /S /P /P 20 0 R /Pg 3 0 R /K 0 >>"),
                (23, "<< /S /P /P 20 0 R /Pg 4 0 R /K 0 >>"),
            ],
        );
        let root = editor.dict_of(at(20)).expect("the root");
        for (tree, says) in [
            (&b"ParentTree"[..], "<< /Nums [0 [22 0 R]] >>"),
            (b"IDTree", "<< /Names [(one) 22 0 R] >>"),
        ] {
            let tree = root.get_ref(editor.intern(tree)).expect("the tree");
            holds(&editor, tree.num, says);
        }
    }

    #[test]
    fn an_outline_closes_over_an_item_that_is_gone() {
        let editor = left(
            "/Outlines 10 0 R",
            &[
                (10, "<< /First 11 0 R /Last 14 0 R /Count 6 >>"),
                (
                    11,
                    "<< /Title (a) /Parent 10 0 R /Next 12 0 R /Dest [3 0 R /Fit] \
                      /First 15 0 R /Last 15 0 R /Count 1 >>",
                ),
                (
                    12,
                    "<< /Title (b) /Parent 10 0 R /Prev 11 0 R /Next 13 0 R \
                      /First 17 0 R /Last 17 0 R /Count 1 >>",
                ),
                (
                    13,
                    "<< /Title (c) /Parent 10 0 R /Prev 12 0 R /Next 14 0 R \
                      /Dest [4 0 R /Fit] /First 18 0 R /Last 19 0 R /Count -2 >>",
                ),
                (
                    14,
                    "<< /Title (d) /Parent 10 0 R /Prev 13 0 R /A << /S /URI /URI (x) >> >>",
                ),
                (
                    15,
                    "<< /Title (e) /Parent 11 0 R /Dest [4 0 R /Fit] /First 16 0 R /Last 16 0 R \
                      /Count -1 >>",
                ),
                (16, "<< /Title (f) /Parent 15 0 R /Dest [5 0 R /Fit] >>"),
                (17, "<< /Title (g) /Parent 12 0 R /Dest [6 0 R /Fit] >>"),
                (
                    18,
                    "<< /Title (h) /Parent 13 0 R /Next 19 0 R /Dest [5 0 R /Fit] >>",
                ),
                (
                    19,
                    "<< /Title (i) /Parent 13 0 R /Prev 18 0 R /Dest [6 0 R /Fit] >>",
                ),
            ],
        );
        holds(&editor, 10, "<< /First 11 0 R /Last 14 0 R /Count 4 >>");
        holds(
            &editor,
            11,
            "<< /Title (a) /Parent 10 0 R /Next 18 0 R /Dest [3 0 R /Fit] \
             /First 16 0 R /Last 16 0 R /Count 1 >>",
        );
        holds(
            &editor,
            16,
            "<< /Title (f) /Parent 11 0 R /Dest [5 0 R /Fit] >>",
        );
        holds(
            &editor,
            18,
            "<< /Title (h) /Parent 10 0 R /Prev 11 0 R /Next 14 0 R /Dest [5 0 R /Fit] >>",
        );
        holds(
            &editor,
            14,
            "<< /Title (d) /Parent 10 0 R /Prev 18 0 R /A << /S /URI /URI (x) >> >>",
        );
        for gone in [12, 13, 15, 17, 19] {
            assert!(!reached(&editor).contains(&gone), "{gone}");
        }

        // An outline of which nothing is left is none.
        let editor = left(
            "/Outlines 10 0 R /PageMode /UseOutlines",
            &[
                (10, "<< /First 11 0 R /Last 11 0 R /Count 1 >>"),
                (11, "<< /Title (a) /Parent 10 0 R /Dest [4 0 R /Fit] >>"),
            ],
        );
        holds(&editor, 1, "<< /Type /Catalog /Pages 2 0 R >>");
    }

    #[test]
    fn a_field_goes_with_the_last_of_its_widgets() {
        let widgets = [
            (4, "<< /Type /Page /Parent 2 0 R /Annots [20 0 R 25 0 R] >>"),
            (6, "<< /Type /Page /Parent 2 0 R /Annots [24 0 R 26 0 R] >>"),
            (20, "<< /FT /Tx /T (a) /Subtype /Widget /Rect [0 0 9 9] >>"),
            (22, "<< /FT /Tx /T (c) /Kids [25 0 R 26 0 R] >>"),
            (24, "<< /Parent 21 0 R /Subtype /Widget /Rect [0 0 9 9] >>"),
            (25, "<< /Parent 22 0 R /Subtype /Widget /Rect [0 0 9 9] >>"),
            (26, "<< /Parent 22 0 R /Subtype /Widget /Rect [0 0 9 9] >>"),
        ];
        let mut more = widgets.to_vec();
        more.extend([
            (3, "<< /Type /Page /Parent 2 0 R /Annots [23 0 R] >>"),
            (
                10,
                "<< /Fields [20 0 R 21 0 R 22 0 R] /CO [20 0 R 21 0 R] /XFA (all of them) >>",
            ),
            (21, "<< /FT /Tx /T (b) /Kids [23 0 R 24 0 R] >>"),
            (23, "<< /Parent 21 0 R /Subtype /Widget /Rect [0 0 9 9] >>"),
        ]);
        let editor = left("/AcroForm 10 0 R", &more);
        holds(&editor, 10, "<< /Fields [21 0 R] /CO [21 0 R] >>");
        holds(&editor, 21, "<< /FT /Tx /T (b) /Kids [23 0 R] >>");

        let mut more = widgets.to_vec();
        more.push((21, "null"));
        let editor = left("/AcroForm << /Fields [20 0 R 22 0 R] >>", &more);
        holds(&editor, 1, "<< /Type /Catalog /Pages 2 0 R >>");
    }

    #[test]
    fn an_article_goes_on_past_a_bead_that_is_gone() {
        let editor = left(
            "/Threads [20 0 R 21 0 R 22 0 R]",
            &[
                (
                    3,
                    "<< /Type /Page /Parent 2 0 R /B [23 0 R] /Annots [30 0 R 31 0 R 32 0 R] >>",
                ),
                (
                    4,
                    "<< /Type /Page /Parent 2 0 R /B [24 0 R 26 0 R 27 0 R] >>",
                ),
                (5, "<< /Type /Page /Parent 2 0 R /B [25 0 R 28 0 R] >>"),
                (20, "<< /F 23 0 R >>"),
                (21, "<< /F 26 0 R >>"),
                (22, "<< /F 27 0 R >>"),
                (
                    23,
                    "<< /T 20 0 R /N 24 0 R /V 25 0 R /P 3 0 R /R [0 0 9 9] >>",
                ),
                (24, "<< /N 25 0 R /V 23 0 R /P 4 0 R /R [0 0 9 9] >>"),
                (25, "<< /N 23 0 R /V 24 0 R /P 5 0 R /R [0 0 9 9] >>"),
                (
                    26,
                    "<< /T 21 0 R /N 26 0 R /V 26 0 R /P 4 0 R /R [0 0 9 9] >>",
                ),
                (
                    27,
                    "<< /T 22 0 R /N 28 0 R /V 28 0 R /P 4 0 R /R [0 0 9 9] >>",
                ),
                (28, "<< /N 27 0 R /V 27 0 R /P 5 0 R /R [0 0 9 9] >>"),
                (
                    30,
                    "<< /Subtype /Link /Rect [0 0 9 9] /A << /S /Thread /D 2 >> >>",
                ),
                (
                    31,
                    "<< /Subtype /Link /Rect [0 0 9 9] /A << /S /Thread /D 1 >> >>",
                ),
                (
                    32,
                    "<< /Subtype /Link /Rect [0 0 9 9] /A << /S /Thread /D 21 0 R >> >>",
                ),
            ],
        );
        holds(
            &editor,
            1,
            "<< /Type /Catalog /Pages 2 0 R /Threads [20 0 R 22 0 R] >>",
        );
        holds(
            &editor,
            23,
            "<< /T 20 0 R /N 25 0 R /V 25 0 R /P 3 0 R /R [0 0 9 9] >>",
        );
        holds(
            &editor,
            25,
            "<< /N 23 0 R /V 23 0 R /P 5 0 R /R [0 0 9 9] >>",
        );
        holds(&editor, 22, "<< /F 28 0 R >>");
        holds(
            &editor,
            28,
            "<< /T 22 0 R /N 28 0 R /V 28 0 R /P 5 0 R /R [0 0 9 9] >>",
        );
        holds(
            &editor,
            30,
            "<< /Subtype /Link /Rect [0 0 9 9] /A << /S /Thread /D 1 >> >>",
        );
        holds(
            &editor,
            3,
            "<< /Type /Page /Parent 2 0 R /B [23 0 R] /Annots [30 0 R] >>",
        );
    }

    /// A cell has the headers that are left, however it states them, and one with
    /// none left states none. An identifier that an element has that stays is its
    /// own, and only a table's headers are.
    #[test]
    fn a_cell_names_no_header_that_is_gone() {
        let editor = left(
            "/StructTreeRoot 20 0 R",
            &[
                (
                    20,
                    "<< /Type /StructTreeRoot /K 21 0 R /ClassMap \
                      << /c << /O /Table /Headers [(top) (left)] >> \
                         /d << /O /List /Headers [(top)] >> >> >>",
                ),
                (
                    21,
                    "<< /S /Table /P 20 0 R \
                      /K [22 0 R 23 0 R 24 0 R 25 0 R 26 0 R 27 0 R 28 0 R] >>",
                ),
                (22, "<< /S /TH /P 21 0 R /Pg 4 0 R /ID (top) /K 0 >>"),
                (23, "<< /S /TH /P 21 0 R /Pg 3 0 R /ID (left) /K 0 >>"),
                // Two of one identifier, one on each page.
                (24, "<< /S /TH /P 21 0 R /Pg 4 0 R /ID (both) /K 1 >>"),
                (25, "<< /S /TH /P 21 0 R /Pg 3 0 R /ID (both) /K 1 >>"),
                (
                    26,
                    "<< /S /TD /P 21 0 R /Pg 3 0 R /K 2 /C /c \
                      /A << /O /Table /Headers [(top) (left) (both) (none)] >> >>",
                ),
                (
                    27,
                    "<< /S /TD /P 21 0 R /Pg 3 0 R /K 3 \
                      /A [<< /O /Table /Headers 30 0 R /ColSpan 2 >> 1 31 0 R 2] >>",
                ),
                (28, "<< /S /TD /P 21 0 R /Pg 3 0 R /K 4 /A 32 0 R >>"),
                (30, "[(top)]"),
                (31, "<< /O /Layout /Headers [(top)] >>"),
                (32, "<< /O /Table /Headers [33 0 R (left)] >>"),
                (33, "(top)"),
            ],
        );
        for (at, says) in [
            (
                20,
                "<< /Type /StructTreeRoot /K 21 0 R /ClassMap \
                  << /c << /O /Table /Headers [(left)] >> \
                     /d << /O /List /Headers [(top)] >> >> >>",
            ),
            (
                21,
                "<< /S /Table /P 20 0 R /K [23 0 R 25 0 R 26 0 R 27 0 R 28 0 R] >>",
            ),
            (
                26,
                "<< /S /TD /P 21 0 R /Pg 3 0 R /K 2 /C /c \
                  /A << /O /Table /Headers [(left) (both) (none)] >> >>",
            ),
            (
                27,
                "<< /S /TD /P 21 0 R /Pg 3 0 R /K 3 \
                  /A [<< /O /Table /ColSpan 2 >> 1 31 0 R 2] >>",
            ),
            (31, "<< /O /Layout /Headers [(top)] >>"),
            (32, "<< /O /Table /Headers [(left)] >>"),
        ] {
            holds(&editor, at, says);
        }
    }

    #[test]
    fn a_structure_loses_what_was_on_a_page_that_is_gone() {
        let editor = left(
            "/StructTreeRoot 20 0 R",
            &[
                (
                    3,
                    "<< /Type /Page /Parent 2 0 R /StructParents 0 /Annots [34 0 R] >>",
                ),
                (
                    4,
                    "<< /Type /Page /Parent 2 0 R /StructParents 1 /Annots [33 0 R] >>",
                ),
                (
                    20,
                    "<< /Type /StructTreeRoot /K 21 0 R /ParentTree 30 0 R \
                      /IDTree << /Names [(one) 22 0 R (two) 23 0 R] >> >>",
                ),
                (
                    21,
                    "<< /S /Document /P 20 0 R \
                      /K [22 0 R 23 0 R 24 0 R 25 0 R 27 0 R 28 0 R] >>",
                ),
                (22, "<< /S /P /P 21 0 R /Pg 3 0 R /K 0 >>"),
                (23, "<< /S /P /P 21 0 R /Pg 4 0 R /K [0] >>"),
                // On both pages, with a link on the one that is gone.
                (
                    24,
                    "<< /S /P /P 21 0 R /Pg 3 0 R /K [1 << /Type /MCR /Pg 4 0 R /MCID 1 >> \
                      << /Type /OBJR /Pg 4 0 R /Obj 33 0 R >>] >>",
                ),
                // Of which all is on that page, by what it says itself.
                (25, "<< /S /Sect /P 21 0 R /Pg 4 0 R /K 26 0 R >>"),
                (26, "<< /S /P /P 25 0 R /K 2 >>"),
                // With nothing in it to lose.
                (27, "<< /S /Figure /P 21 0 R /Alt (nothing) >>"),
                // A link from the one page to the other, whose words stay.
                (
                    28,
                    "<< /S /Link /P 21 0 R /Pg 3 0 R \
                      /K [2 << /Type /OBJR /Pg 3 0 R /Obj 34 0 R >>] >>",
                ),
                (30, "<< /Kids [31 0 R 32 0 R] >>"),
                (
                    31,
                    "<< /Limits [0 1] /Nums [0 [22 0 R 24 0 R] 1 [23 0 R 24 0 R 26 0 R]] >>",
                ),
                (
                    32,
                    "<< /Limits [2 4] /Nums [2 24 0 R 3 [22 0 R 26 0 R] 4 28 0 R] >>",
                ),
                (
                    33,
                    "<< /Subtype /Link /Rect [0 0 9 9] /StructParent 2 /Dest [3 0 R /Fit] >>",
                ),
                (
                    34,
                    "<< /Subtype /Link /Rect [0 0 9 9] /StructParent 4 /Dest [23 0 R /Fit] >>",
                ),
            ],
        );
        holds(
            &editor,
            21,
            "<< /S /Document /P 20 0 R /K [22 0 R 24 0 R 27 0 R 28 0 R] >>",
        );
        holds(&editor, 28, "<< /S /Link /P 21 0 R /Pg 3 0 R /K [2] >>");
        holds(&editor, 22, "<< /S /P /P 21 0 R /Pg 3 0 R /K 0 >>");
        holds(&editor, 24, "<< /S /P /P 21 0 R /Pg 3 0 R /K [1] >>");
        let root = editor.dict_of(at(20)).expect("the root");
        let parents = root.get(editor.intern(b"ParentTree")).expect("the tree");
        let parents = trees::number_tree_of(&editor, parents);
        assert_eq!(
            parents,
            [
                (
                    0,
                    Object::Array(vec![Object::Ref(at(22)), Object::Ref(at(24))])
                ),
                (3, Object::Array(vec![Object::Ref(at(22)), Object::Null])),
            ]
        );
        let names = root.get_ref(editor.intern(b"IDTree")).expect("the tree");
        let names = trees::name_tree_in(&editor, names);
        assert_eq!(names, [(b"one".to_vec(), Object::Ref(at(22)))]);
    }

    /// The place a page, an annotation on it and a link to it have in the tree of
    /// parents may each be an object of its own (7.3.10).
    #[test]
    fn a_place_in_the_tree_of_parents_may_be_named() {
        let editor = left(
            "/StructTreeRoot 20 0 R",
            &[
                (
                    3,
                    "<< /Type /Page /Parent 2 0 R /StructParents 0 /Annots [34 0 R] >>",
                ),
                (
                    4,
                    "<< /Type /Page /Parent 2 0 R /StructParents 41 0 R /Annots [33 0 R] >>",
                ),
                (
                    20,
                    "<< /Type /StructTreeRoot /K [22 0 R] /ParentTree << /Nums \
                      [0 [22 0 R] 1 [22 0 R] 2 22 0 R 3 22 0 R] >> >>",
                ),
                (22, "<< /S /P /P 20 0 R /Pg 3 0 R /K 0 >>"),
                (
                    33,
                    "<< /Subtype /Stamp /Rect [0 0 9 9] /StructParent 42 0 R >>",
                ),
                (
                    34,
                    "<< /Subtype /Link /Rect [0 0 9 9] /StructParent 43 0 R /Dest [4 0 R /Fit] >>",
                ),
                (41, "1"),
                (42, "2"),
                (43, "3"),
            ],
        );
        let root = editor.dict_of(at(20)).expect("the root");
        let tree = root.get_ref(editor.intern(b"ParentTree"));
        let tree = tree.expect("a tree of its own");
        holds(&editor, tree.num, "<< /Nums [0 [22 0 R]] >>");
    }

    #[test]
    fn a_part_begins_and_ends_on_a_page_there_is() {
        let editor = left(
            "/DPartRoot 20 0 R",
            &[
                (3, "<< /Type /Page /Parent 2 0 R /DPart 22 0 R >>"),
                (4, "<< /Type /Page /Parent 2 0 R /DPart 22 0 R >>"),
                (5, "<< /Type /Page /Parent 2 0 R /DPart 23 0 R >>"),
                (6, "<< /Type /Page /Parent 2 0 R /DPart 25 0 R >>"),
                (20, "<< /DPartRootNode 21 0 R >>"),
                (
                    21,
                    "<< /Parent 20 0 R /DParts [[22 0 R 23 0 R] [24 0 R]] >>",
                ),
                (22, "<< /Parent 21 0 R /Start 3 0 R /End 4 0 R >>"),
                (23, "<< /Parent 21 0 R /Start 5 0 R >>"),
                (24, "<< /Parent 21 0 R /DParts [[25 0 R]] >>"),
                (25, "<< /Parent 24 0 R /Start 6 0 R >>"),
            ],
        );
        holds(
            &editor,
            21,
            "<< /Parent 20 0 R /DParts [[22 0 R 23 0 R]] >>",
        );
        holds(&editor, 22, "<< /Parent 21 0 R /Start 3 0 R /End 3 0 R >>");
        holds(&editor, 23, "<< /Parent 21 0 R /Start 5 0 R >>");
        assert!(!reached(&editor).contains(&24));
    }

    #[test]
    fn a_page_keeps_the_label_it_had() {
        let labels = "/PageLabels << /Nums [0 << /S /D /P (A-) /St 8 >> 2 << /P (cover) >> \
                      3 << /S /r >>] >>";
        let labelled_by = |labels: &str, places: &[u32]| {
            let mut editor = left(labels, &[(30, "7")]);
            editor.label_as_at(places);
            let catalog = editor.catalog().expect("a catalog");
            let tree = catalog.get(editor.intern(b"PageLabels")).cloned();
            let tree = trees::number_tree_of(&editor, &tree.expect("the labels"));
            let said = tree.iter().map(|(at, label)| {
                let label = label.as_dict().expect("a label");
                let text = |key: &[u8]| {
                    label
                        .get_string(editor.intern(key))
                        .map(|text| text.bytes.clone())
                };
                (*at, text(b"P"), label.get_int(editor.intern(b"St")))
            });
            said.collect::<Vec<_>>()
        };
        let labelled = |places: &[u32]| labelled_by(labels, places);
        let (a, cover) = (Some(b"A-".to_vec()), Some(b"cover".to_vec()));
        assert_eq!(
            labelled(&[0, 1, 2]),
            [(0, a.clone(), Some(8)), (2, cover.clone(), None)]
        );
        assert_eq!(
            labelled(&[1, 2]),
            [(0, a.clone(), Some(9)), (1, cover.clone(), None)]
        );
        assert_eq!(
            labelled(&[1, 0]),
            [(0, a.clone(), Some(9)), (1, a, Some(8))]
        );
        // One without a number says the same again.
        assert_eq!(labelled(&[2, 2]), [(0, cover, None)]);
        assert_eq!(labelled(&[3, 3]), [(0, None, None), (1, None, None)]);
        // The first number of a range may be an object of its own (7.3.10).
        let named = "/PageLabels << /Nums [0 << /S /D /St 30 0 R >>] >>";
        assert_eq!(labelled_by(named, &[2, 3]), [(0, None, Some(9))]);
    }

    #[test]
    fn a_document_with_all_its_pages_has_nothing_to_forget() {
        let mut editor = editor(&[
            (
                1,
                "<< /Type /Catalog /Pages 2 0 R /OpenAction [4 0 R /Fit] >>",
            ),
            (
                2,
                "<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] /MediaBox [0 0 100 100] >>",
            ),
            (3, "<< /Type /Page /Parent 2 0 R >>"),
            (4, "<< /Type /Page /Parent 2 0 R >>"),
        ]);
        assert!(!editor.forget_removed_pages());
        assert!(editor.keep_pages(&[1, 0]));
        assert!(!editor.forget_removed_pages());
        holds(
            &editor,
            1,
            "<< /Type /Catalog /Pages 2 0 R /OpenAction [4 0 R /Fit] >>",
        );
    }
}
