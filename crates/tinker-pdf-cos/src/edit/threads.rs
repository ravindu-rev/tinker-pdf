//! How the annotations of a page belong together, and taking one away with what is only
//! there for it.
//!
//! A markup annotation is answered by others, whose `/IRT` names it: replies, or, where
//! their `/RT` is `Group`, the subordinates of the group it is the primary of (Table 170).
//! It is read in a pop-up window, which its `/Popup` names and whose `/Parent` names it
//! back (12.5.6.14). A markup can be made for a view of a 3D annotation, which its
//! `/ExData` names, and is seen in that alone (13.6.6). All of them are on its page.

use std::collections::{BTreeMap, HashMap, HashSet};

use super::fields::Fields;
use super::structure::{Gone, Now};
use super::{without, DocumentEditor};
use crate::appearance::MARKUP;
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};
use crate::on_page;
use crate::resolve::Resolve;
use crate::text_string::decode_text_string;

/// The longest name of a 3D annotation that a markup made for a view of it is found by.
const LONGEST_NAME: usize = 1 << 12;

/// What an annotation is to the others on its page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Kind {
    /// One that answers others and has a window.
    Markup,
    /// A pop-up window.
    Window,
    /// A form's.
    Widget,
    #[default]
    Other,
}

/// What an annotation says of the others on its page. What refers to nothing says
/// nothing (7.3.10).
#[derive(Clone, Debug, Default)]
pub(super) struct Ties {
    /// The object it is.
    pub(super) own: Option<ObjRef>,
    pub(super) kind: Kind,
    /// The number of the annotation that a markup annotation answers.
    answers: Option<u32>,
    /// Whether it does as a subordinate of a group.
    pub(super) in_group: bool,
    /// A markup annotation's window.
    window: Option<ObjRef>,
    /// Whose window a window is.
    parent: Option<ObjRef>,
    /// What a markup annotation is made for a view of.
    view_of: Option<Artwork>,
    /// A 3D annotation's name (`/NM`).
    name: Option<String>,
    /// Whether an element of the structure tree may have it, by the parent tree.
    pub(super) is_tagged: bool,
}

/// The 3D annotation of the page that a markup is made for a view of.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Artwork {
    Object(u32),
    /// The first that has this name.
    Named(String),
}

/// What tells one annotation of a page from another: the number of the object it is, or,
/// of one the page holds in place, which nothing can refer to, where in the list it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Id {
    Object(u32),
    Entry(usize),
}

impl From<ObjRef> for Id {
    fn from(r: ObjRef) -> Id {
        Id::Object(r.num)
    }
}

/// The names the ties of an annotation are read by.
struct Keys {
    subtype: Name,
    irt: Name,
    rt: Name,
    group: Name,
    popup: Name,
    parent: Name,
    struct_parent: Name,
    widget: Name,
    artwork: Name,
    name: Name,
    markup: [Name; 18],
}

/// Where the annotations of a document are, as far as was asked of it.
///
/// An operation asks for one, which a page's list is gone through for as far as that. A
/// caller may ask for each that it has, so a list that is asked again while nothing has
/// changed is read whole, once.
#[derive(Default)]
pub(super) struct Whereabouts {
    /// The page each was on when the pages were last looked through for one, or was put on
    /// since. A hint, which is looked at before it is believed, and so is no edit and is not
    /// restored by a rollback.
    noted: HashMap<u32, ObjRef>,
    /// The revision at which the pages were looked through.
    looked: Option<u64>,
    /// The revision that the rest is of.
    revision: u64,
    /// The object that the list of each page is in, which is the page or an array that others
    /// may share, and `None` for what is no page.
    pages: HashMap<ObjRef, Option<ObjRef>>,
    /// What each list has, from the second time that it is asked.
    lists: HashMap<ObjRef, Option<HashSet<u32>>>,
}

impl Whereabouts {
    /// Notes that the annotation `r` is put on `page`.
    pub(super) fn note(&mut self, r: ObjRef, page: ObjRef) {
        self.noted.insert(r.num, page);
    }
}

/// What a removal took from a page: the objects, the places of the page's list that it
/// emptied, and what they had the files they attached by, which nothing may have now.
#[derive(Default)]
struct Removed {
    objects: Vec<ObjRef>,
    places: Vec<usize>,
    files: Vec<ObjRef>,
    /// Those that the structure tree may have.
    tagged: Vec<Gone>,
}

/// Which of `members` go when `asked` do: they, what answers them, what is made for a view
/// of them, what answers that, as far as it goes `along`, and the windows that are then
/// nobody's.
pub(super) fn threads(
    members: &[(Id, Ties)],
    asked: &[Id],
    along: impl Fn(Id) -> bool,
) -> HashSet<Id> {
    // An annotation the page lists twice is one.
    let known: HashMap<Id, &Ties> = members.iter().map(|(id, ties)| (*id, ties)).collect();
    let mut named: HashMap<&str, Id> = HashMap::new();
    for (id, ties) in members {
        if let Some(name) = &ties.name {
            named.entry(name).or_insert(*id);
        }
    }
    let mut answers: HashMap<Id, Vec<Id>> = HashMap::new();
    // The windows of each, and how many each window is of.
    let mut windows: HashMap<Id, Vec<Id>> = HashMap::new();
    let mut owners: HashMap<Id, usize> = HashMap::new();
    for (id, ties) in &known {
        let view_of = match &ties.view_of {
            Some(Artwork::Object(num)) => Some(Id::Object(*num)),
            Some(Artwork::Named(name)) => named.get(name.as_str()).copied(),
            None => None,
        };
        for to in ties.answers.map(Id::Object).into_iter().chain(view_of) {
            answers.entry(to).or_default().push(*id);
        }
        // Its `/Parent` says whose a window is, and where it has none, whoever names it.
        let owned = match ties.kind {
            Kind::Window => ties.parent.map(|parent| (parent.into(), *id)),
            _ => ties.window.map(Id::from).and_then(|window| {
                let named = known.get(&window)?;
                let loose = named.kind == Kind::Window && named.parent.is_none();
                loose.then_some((*id, window))
            }),
        };
        if let Some((owner, window)) = owned {
            windows.entry(owner).or_default().push(window);
            *owners.entry(window).or_default() += 1;
        }
    }

    let mut gone = HashSet::new();
    let mut going = asked.to_vec();
    while let Some(id) = going.pop() {
        if !gone.insert(id) {
            continue;
        }
        let answers = answers.get(&id).into_iter().flatten().copied();
        going.extend(answers.filter(|answer| along(*answer)));
        for window in windows.get(&id).into_iter().flatten() {
            let left = owners.entry(*window).or_default();
            *left = left.saturating_sub(1);
            if *left == 0 {
                going.push(*window);
            }
        }
    }
    gone
}

impl DocumentEditor {
    /// Removes the annotation `r` from its page and from the document, with what is there
    /// only for it: what answers it — its replies, and, where it is the primary of a group,
    /// the subordinates — what is made for a view of it, where it is a 3D annotation
    /// (13.6.6), and what answers that, and the pop-up window of each (12.5.6.2,
    /// 12.5.6.14). Returns the objects those were, `r` the first; one that its page held in
    /// place goes with them, and was none.
    ///
    /// One that answers another leaves that and the other answers to it as they are, and a
    /// window leaves the annotation it is of, which then says it has none. An annotation of
    /// a tagged document leaves the structure tree too: the element that had it no longer
    /// has it, and goes where it was an `Annot`, a `Link` or a `Form` with nothing else in
    /// it, as does one of those above it that is then left with nothing.
    ///
    /// The look this editor drew for one goes with it, and so does a file it attached that
    /// nothing else has. What else it referred to — the appearance the document came with, a
    /// sound — is no longer reached by anything, and a save that collects garbage leaves it
    /// out ([`crate::WriteOptions::garbage_collect`]).
    ///
    /// `None`, with nothing changed, for an `r` that is no annotation of a page, and for a
    /// widget, which is a field's.
    ///
    /// A note goes with the answers to it:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{annot, CosDocument, DocumentBuilder, DocumentEditor, Object, Rect};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// # let rect = Rect { x0: 10.0, y0: 70.0, x1: 30.0, y1: 90.0 };
    /// let note = annot::text_note(editor.document(), rect, "Is this right?", false);
    /// let note = editor.add_annotation(0, note).ok_or("no page")?;
    /// let mut answer = annot::text_note(editor.document(), rect, "It is.", false);
    /// answer.insert(editor.intern(b"IRT"), Object::Ref(note));
    /// let answer = editor.add_annotation(0, answer).ok_or("no page")?;
    ///
    /// assert_eq!(editor.remove_annotation(note), Some(vec![note, answer]));
    /// assert!(editor.object_at("/Root/Pages/Kids/0/Annots/0").is_err());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn remove_annotation(&mut self, r: ObjRef) -> Option<Vec<ObjRef>> {
        let _entry = self.enter("remove_annotation");
        let (r, own) = self.dictionary_at(r)?;
        let own = self.ties(Some(r), &own, &self.keys());
        // A window that no page lists is where whoever it is of is.
        let page = match self.page_of_annotation(r) {
            Some(page) => page,
            None => self.page_of_annotation(own.parent?)?,
        };
        let asked = |_: usize, members: &[(Id, Ties)]| {
            let first = Id::from(r);
            let listed = members.iter().any(|(id, _)| *id == first);
            (listed && own.kind != Kind::Widget).then(|| vec![first])
        };
        let removed = self.take_from(page, asked, |_| false)?;
        self.leave_structure(self.elements_of(&removed.tagged));
        self.let_go_of(removed.files);
        Some(removed.objects)
    }

    /// Removes the annotations at places of the lists of pages, `which` having those of each
    /// page, as [`DocumentEditor::remove_annotation`] does each, one a page holds in place
    /// too. A page, and the document, are read once however many they are. Returns the
    /// places, in order, of all that left each page's list: those asked for, and what went
    /// with them.
    ///
    /// An entry of a list that is no annotation is taken off it, and what it refers to
    /// stays. `None`, with nothing changed, for a page or a place there is not, and where
    /// one of them is a widget.
    ///
    /// Every highlight of a document goes, and what else is on its pages stays:
    ///
    /// ```
    /// # use std::collections::BTreeMap;
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{annot, CosDocument, DocumentBuilder, DocumentEditor, Object, Rect};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// # let rect = Rect { x0: 10.0, y0: 70.0, x1: 30.0, y1: 90.0 };
    /// # let words = [20.0, 72.0, 120.0, 72.0, 20.0, 60.0, 120.0, 60.0];
    /// # let color = annot::Color { r: 1.0, g: 0.9, b: 0.2 };
    /// # for page in 0..2 {
    /// #     let note = annot::text_note(editor.document(), rect, "A note", false);
    /// #     editor.add_annotation(page, note).ok_or("no page")?;
    /// #     let mark = annot::highlight(editor.document(), &[words], color);
    /// #     editor.add_annotation(page, mark).ok_or("no page")?;
    /// # }
    /// let highlight = Object::Name(editor.intern(b"Highlight"));
    /// let mut which = BTreeMap::new();
    /// for page in 0..editor.page_count() {
    ///     let subtype = |at: usize| {
    ///         editor.object_at(&format!("/Root/Pages/Kids/{page}/Annots/{at}/Subtype")).ok()
    ///     };
    ///     let all = (0..).map_while(subtype).enumerate();
    ///     which.insert(page, all.filter(|(_, is)| *is == highlight).map(|(at, _)| at).collect());
    /// }
    /// let gone = editor.remove_annotations(&which).ok_or("a place that is not there")?;
    /// assert_eq!(gone, BTreeMap::from([(0, vec![1]), (1, vec![1])]));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn remove_annotations(
        &mut self,
        which: &BTreeMap<u32, Vec<usize>>,
    ) -> Option<BTreeMap<u32, Vec<usize>>> {
        let _entry = self.enter("remove_annotations");
        // A page that the document has twice is one, whichever its annotations are asked of.
        let mut pages: BTreeMap<ObjRef, (Vec<u32>, Vec<usize>)> = BTreeMap::new();
        for (index, places) in which {
            let (indices, all) = pages.entry(self.page_ref(*index)?).or_default();
            indices.push(*index);
            all.extend(places);
        }
        let mut asked = Vec::with_capacity(pages.len());
        for (page, (indices, places)) in pages {
            let (_, dict) = self.dictionary_at(page)?;
            let list = self.annotations_of(&dict);
            let members = self.members(&list);
            let at = |at: usize| {
                let (id, ties) = members.get(at).filter(|_| at < list.len())?;
                (ties.kind != Kind::Widget).then_some(*id)
            };
            let ids: Option<Vec<Id>> = places.into_iter().map(at).collect();
            asked.push((page, indices, ids?));
        }

        let (mut gone, mut files, mut tagged) = (BTreeMap::new(), Vec::new(), Vec::new());
        for (page, indices, ids) in asked {
            let removed = self.take_from(page, |_, _| Some(ids), |_| false);
            let mut removed = removed.unwrap_or_default();
            files.append(&mut removed.files);
            tagged.append(&mut removed.tagged);
            gone.extend(indices.into_iter().map(|at| (at, removed.places.clone())));
        }
        self.leave_structure(self.elements_of(&tagged));
        self.let_go_of(files);
        Some(gone)
    }

    /// The objects of the annotations that go where those at `places` of the list of the page
    /// `page` do ([`DocumentEditor::take_annotations`]).
    #[doc(hidden)]
    #[must_use]
    pub fn annotations_with(&self, page: ObjRef, places: &[usize]) -> Vec<ObjRef> {
        let going = self.going_with(page, places).into_iter();
        going.filter_map(|(_, own)| own).collect()
    }

    /// The places of that list that they leave, in order, which are the ones that
    /// [`DocumentEditor::remove_annotations`] answers with.
    #[doc(hidden)]
    #[must_use]
    pub fn places_with(&self, page: ObjRef, places: &[usize]) -> Vec<usize> {
        let going = self.going_with(page, places).into_iter();
        going.filter_map(|(place, _)| place).collect()
    }

    /// Those that go where the ones at `places` of the list of the page `page` do: the place
    /// that each has there, where it is not a window that the list is without, and the object
    /// that it is.
    fn going_with(&self, page: ObjRef, places: &[usize]) -> Vec<(Option<usize>, Option<ObjRef>)> {
        let Some((_, dict)) = self.dictionary_at(page) else {
            return Vec::new();
        };
        let list = self.annotations_of(&dict);
        let members = self.members(&list);
        let asked = places.iter().filter_map(|at| members.get(*at));
        let asked: Vec<Id> = asked.map(|(id, _)| *id).collect();
        let gone = threads(&members, &asked, |_| true);
        let its = members.iter().enumerate();
        its.filter(|(_, (id, _))| gone.contains(id))
            .map(|(at, (_, ties))| ((at < list.len()).then_some(at), ties.own))
            .collect()
    }

    /// Removes the annotations at `places` of the list of the page `page` as
    /// [`DocumentEditor::remove_annotations`] does, and widgets with them, as one is where it
    /// is flattened ([`DocumentEditor::flatten`]): its field goes out of the form with the last
    /// that is on a page, and with that an `/XFA`. Returns how many have left the page, the
    /// windows of others not among them.
    ///
    /// Plumbing, hidden as [`DocumentEditor::record_copy`] is and for its reason: a redaction
    /// asks for whatever is under a rectangle.
    #[doc(hidden)]
    pub fn take_annotations(&mut self, page: ObjRef, places: &[usize]) -> usize {
        let _entry = self.enter("take_annotations");
        let Some((_, dict)) = self.dictionary_at(page) else {
            return 0;
        };
        let list = self.annotations_of(&dict);
        let members = self.members(&list);
        let asked = places.iter().filter_map(|at| members.get(*at));
        let widgets = asked.clone().filter(|(_, ties)| ties.kind == Kind::Widget);
        let widgets: HashSet<u32> = widgets
            .filter_map(|(_, ties)| Some(ties.own?.num))
            .collect();
        let asked: Vec<Id> = asked.map(|(id, _)| *id).collect();
        let fields = match widgets.is_empty() {
            true => Fields::default(),
            false => self.fields_of_the_form(),
        };
        let is_field = |num: u32| widgets.contains(&num) && fields.has_more(num);
        let Some(removed) = self.take_from(page, |_, _| Some(asked), is_field) else {
            return 0;
        };
        self.leave_structure(self.elements_of(&removed.tagged));
        self.let_go_of(removed.files);
        if !widgets.is_empty() {
            self.leave_form(&fields, &widgets);
        }
        let is_window = |ties: &Ties| ties.kind == Kind::Window;
        let gone = removed.places.iter().filter_map(|at| members.get(*at));
        gone.filter(|(_, ties)| !is_window(ties)).count()
    }

    /// Deletes those of `files`, which annotations that are no more attached, that nothing
    /// else in the document has. It is read only where there are any.
    fn let_go_of(&mut self, files: Vec<ObjRef>) {
        if !files.is_empty() {
            self.let_go(files);
        }
    }

    /// Removes from the page `page` those that `asked` has of how many it lists and of its
    /// annotations, and what goes with them. The object of one that `is_more` has is
    /// something else as well, and stays that.
    fn take_from(
        &mut self,
        page: ObjRef,
        asked: impl FnOnce(usize, &[(Id, Ties)]) -> Option<Vec<Id>>,
        is_more: impl Fn(u32) -> bool,
    ) -> Option<Removed> {
        let (page, dict) = self.dictionary_at(page)?;
        let list = self.annotations_of(&dict);
        let members = self.members(&list);
        let asked = asked(list.len(), &members)?;
        let mut removed = Removed::default();
        if asked.is_empty() {
            return Some(removed);
        }

        let gone = threads(&members, &asked, |_| true);
        for (at, (entry, (id, ties))) in list.iter().zip(&members).enumerate() {
            if gone.contains(id) {
                removed.places.push(at);
                let held = Resolve::resolve(self, entry);
                if let Some(annotation) = held.as_dict() {
                    let holder = ties.own.unwrap_or(page);
                    let files = self.files_of(annotation, holder, |_| false);
                    removed.files.extend(files);
                    let own = ties.own.filter(|_| ties.is_tagged);
                    let gone = own.and_then(|r| self.as_gone(r, annotation, Now::Nothing));
                    removed.tagged.extend(gone);
                }
            }
        }
        let leaves = |at: usize| members.get(at).is_some_and(|(id, _)| gone.contains(id));
        self.take_off(page, &members, &gone, leaves);

        let mut going: HashMap<Id, &Ties> = members
            .iter()
            .filter(|(id, _)| gone.contains(id))
            .map(|(id, ties)| (*id, ties))
            .collect();
        for id in asked.iter().chain(members.iter().map(|(id, _)| id)) {
            let Some(ties) = going.remove(id) else {
                continue;
            };
            let Some(r) = ties.own else {
                continue;
            };
            self.remove_look(r);
            if !is_more(r.num) {
                self.delete(r);
            }
            removed.objects.push(r);
        }
        Some(removed)
    }

    /// Writes the list of the page `page`, whose annotations are `members`, without the
    /// entries at the places that `leaves` has. Those that stay say nothing any more of
    /// `gone`, which are on the page no longer: one whose window that is has none, and one
    /// that answers one of them answers nothing.
    pub(super) fn take_off(
        &mut self,
        page: ObjRef,
        members: &[(Id, Ties)],
        gone: &HashSet<Id>,
        leaves: impl Fn(usize) -> bool,
    ) {
        let Some((page, mut dict)) = self.dictionary_at(page) else {
            return;
        };
        let keys = self.keys();
        let list = self.annotations_of(&dict);
        let mut left = Vec::with_capacity(list.len());
        for (at, (mut entry, (_, ties))) in list.into_iter().zip(members).enumerate() {
            if leaves(at) {
                continue;
            }
            let window = ties.window.map(Id::from);
            let window = window.filter(|window| gone.contains(window));
            let answered = ties.answers.map(Id::Object);
            let answered = answered.filter(|answered| gone.contains(answered));
            let said = window.map(|_| keys.popup).into_iter();
            for key in said.chain(answered.into_iter().flat_map(|_| [keys.irt, keys.rt])) {
                match (ties.own, &mut entry) {
                    (Some(r), _) => self.drop_entry(r, key),
                    (None, Object::Dict(held)) => *held = without(held, key),
                    (None, _) => {}
                }
            }
            left.push(entry);
        }
        let annots = self.intern(b"Annots");
        if left.is_empty() {
            dict = without(&dict, annots);
        } else {
            dict.insert(annots, Object::Array(left));
        }
        self.put_stated(page, Object::Dict(dict));
    }

    /// Which entry of `annotation`, a dictionary to be added to page `page`, says something
    /// of the page's other annotations that cannot be: its `/IRT`, its `/Popup` or its
    /// `/Parent`. `None` where none does.
    ///
    /// What an annotation answers is on its page (Table 170), is not itself nor what
    /// answers it, however far down, and, where the annotation is one of its group, answers
    /// nothing: a group has one primary, which has no `/IRT`. A window is one that is
    /// nobody else's, and whoever it is of has no other (12.5.6.14).
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{annot, CosDocument, DocumentBuilder, DocumentEditor, Object, Rect};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// # let rect = Rect { x0: 10.0, y0: 70.0, x1: 30.0, y1: 90.0 };
    /// # let note = annot::text_note(editor.document(), rect, "Is this right?", false);
    /// let note = editor.add_annotation(0, note).ok_or("no page")?;
    /// let mut answer = annot::text_note(editor.document(), rect, "It is.", false);
    /// answer.insert(editor.intern(b"IRT"), Object::Ref(note));
    /// let pages = editor.page_refs();
    /// assert_eq!(editor.unfit_tie(pages[0], &answer), None);
    /// // What a note answers is on the same page.
    /// assert_eq!(editor.unfit_tie(pages[1], &answer), Some("IRT"));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn unfit_tie(&self, page: ObjRef, annotation: &Dict) -> Option<&'static str> {
        self.unfit(page, None, &Ties::default(), annotation)
    }

    /// [`DocumentEditor::unfit_tie`] of what the annotation `r`, which is `was`, is to be
    /// made: of the ties that `annotation` changes.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{annot, CosDocument, DocumentBuilder, DocumentEditor, Object, Rect};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// # let rect = Rect { x0: 10.0, y0: 70.0, x1: 30.0, y1: 90.0 };
    /// # let note = annot::text_note(editor.document(), rect, "Is this right?", false);
    /// # let note = editor.add_annotation(0, note).ok_or("no page")?;
    /// # let mut answer = annot::text_note(editor.document(), rect, "It is.", false);
    /// # answer.insert(editor.intern(b"IRT"), Object::Ref(note));
    /// # let answer = editor.add_annotation(0, answer).ok_or("no page")?;
    /// let Some(Object::Dict(was)) = editor.get(note) else { return Err("no dictionary".into()) };
    /// // A note cannot answer the one that answers it.
    /// let mut changed = was.clone();
    /// changed.insert(editor.intern(b"IRT"), Object::Ref(answer));
    /// assert_eq!(editor.unfit_change(note, &was, &changed), Some("IRT"));
    /// assert_eq!(editor.unfit_change(note, &was, &was), None);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn unfit_change(
        &mut self,
        r: ObjRef,
        was: &Dict,
        annotation: &Dict,
    ) -> Option<&'static str> {
        let keys = self.keys();
        let [before, now] = [was, annotation].map(|dict| self.ties(None, dict, &keys));
        let changed = if (now.answers, now.in_group) != (before.answers, before.in_group) {
            "IRT"
        } else if now.window != before.window {
            "Popup"
        } else if now.parent != before.parent {
            "Parent"
        } else {
            return None;
        };
        let r = self.object_behind(r).map_or(r, |(r, _)| r);
        match self.page_of_annotation(r) {
            Some(page) => self.unfit(page, Some(r), &before, annotation),
            None => Some(changed),
        }
    }

    fn unfit(
        &self,
        page: ObjRef,
        own: Option<ObjRef>,
        before: &Ties,
        annotation: &Dict,
    ) -> Option<&'static str> {
        let now = self.ties(own, annotation, &self.keys());
        let own = own.map(|own| own.num);
        let list = self.dictionary_at(page);
        let list = list.map(|(_, page)| self.annotations_of(&page));
        let members = self.members(&list.unwrap_or_default());
        let known: HashMap<u32, &Ties> = members
            .iter()
            .filter_map(|(_, ties)| Some((ties.own?.num, ties)))
            .collect();

        if let Some(to) = now.answers {
            let same = (Some(to), now.in_group) == (before.answers, before.in_group);
            let primary = members
                .iter()
                .any(|(_, ties)| ties.in_group && own.is_some() && ties.answers == own);
            let fits = known
                .get(&to)
                .is_some_and(|answered| !primary && !(now.in_group && answered.answers.is_some()));
            let mut above = Some(to);
            let mut seen = HashSet::new();
            while let Some(r) = above.filter(|r| own != Some(*r) && seen.insert(*r)) {
                above = known.get(&r).and_then(|ties| ties.answers);
            }
            let circle = above.is_some() && above == own;
            if !same && (!fits || circle) {
                return Some("IRT");
            }
        }
        if let Some(window) = now.window.filter(|_| now.window != before.window) {
            let fits = known.get(&window.num).is_some_and(|ties| {
                let others = members.iter().any(|(_, ties)| {
                    ties.window.is_some_and(|other| other.num == window.num)
                        && (own.is_none() || ties.own.map(|r| r.num) != own)
                });
                ties.kind == Kind::Window
                    && match ties.parent {
                        Some(parent) => Some(parent.num) == own,
                        None => !others,
                    }
            });
            if !fits {
                return Some("Popup");
            }
        }
        if let Some(parent) = now.parent.filter(|_| now.parent != before.parent) {
            let fits = known.get(&parent.num).is_some_and(|ties| {
                let another = ties.window.filter(|window| Some(window.num) != own);
                let another = another.and_then(|window| known.get(&window.num));
                ties.kind == Kind::Markup
                    && another.is_none_or(|window| window.kind != Kind::Window)
            });
            if !fits {
                return Some("Parent");
            }
        }
        None
    }

    /// Has the other annotations of its page say what the annotation `r`, which was `was`
    /// and is new where that is empty, now says of them: a window's `/Parent` is whoever
    /// has it, and that one's `/Popup` is the window. A window that nobody has any more
    /// goes, since one "shall not appear alone" (12.5.6.14).
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     annot, CosDocument, Dict, DocumentBuilder, DocumentEditor, Name, Object, Rect,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// # let rect = Rect { x0: 10.0, y0: 70.0, x1: 30.0, y1: 90.0 };
    /// # let note = annot::text_note(editor.document(), rect, "Is this right?", false);
    /// # let note = editor.add_annotation(0, note).ok_or("no page")?;
    /// // A window for a note that is there says whose it is.
    /// let window = Dict::from_entries([
    ///     (Name::SUBTYPE, Object::Name(editor.intern(b"Popup"))),
    ///     (editor.intern(b"Rect"), Object::Array([40, 10, 190, 90].map(Object::Int).to_vec())),
    ///     (Name::PARENT, Object::Ref(note)),
    /// ]);
    /// let window = editor.add_annotation(0, window).ok_or("no page")?;
    /// editor.tie(window, &Dict::new());
    /// // And the note says which window it has.
    /// assert_eq!(editor.entry_at("/Root/Pages/Kids/0/Annots/0/Popup")?, Object::Ref(window));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn tie(&mut self, r: ObjRef, was: &Dict) {
        let _entry = self.enter("tie");
        let Some((r, now)) = self.dictionary_at(r) else {
            return;
        };
        let keys = self.keys();
        let [before, now] = [was, &now].map(|dict| self.ties(Some(r), dict, &keys));
        if now.window != before.window {
            if let Some(window) = now.window {
                self.put_entry(window, keys.parent, Object::Ref(r));
            }
            if let Some(window) = before.window.filter(|window| self.is_left_by(*window, r)) {
                self.remove_annotation(window);
            }
        }
        if now.parent != before.parent {
            if let Some(parent) = now.parent {
                self.put_entry(parent, keys.popup, Object::Ref(r));
            }
            if let Some((parent, above)) = before.parent.and_then(|r| self.dictionary_at(r)) {
                let window = self.ties(Some(parent), &above, &keys).window;
                if window.is_some_and(|window| window.num == r.num) {
                    self.drop_entry(parent, keys.popup);
                }
            }
        }
    }

    /// Whether `window`, which `r` has no more, is nobody's.
    fn is_left_by(&mut self, window: ObjRef, r: ObjRef) -> bool {
        let Some(page) = self.page_of_annotation(r) else {
            return false;
        };
        let list = self.dictionary_at(page);
        let list = list.map(|(_, page)| self.annotations_of(&page));
        let mut members = self.members(&list.unwrap_or_default()).into_iter();
        let Some((window, own)) = self.dictionary_at(window) else {
            return false;
        };
        let own = self.ties(Some(window), &own, &self.keys());
        own.kind == Kind::Window
            && match own.parent {
                Some(parent) => parent.num == r.num,
                None => !members
                    .any(|(_, ties)| ties.window.is_some_and(|other| other.num == window.num)),
            }
    }

    fn keys(&self) -> Keys {
        Keys {
            subtype: self.intern(b"Subtype"),
            irt: self.intern(b"IRT"),
            rt: self.intern(b"RT"),
            group: self.intern(b"Group"),
            popup: self.intern(b"Popup"),
            parent: self.intern(b"Parent"),
            struct_parent: self.intern(b"StructParent"),
            widget: self.intern(b"Widget"),
            artwork: self.intern(b"3D"),
            name: self.intern(b"NM"),
            markup: MARKUP.map(|name| self.intern(name)),
        }
    }

    /// The ties of `annotation`, which is `own` where it is an object.
    fn ties(&self, own: Option<ObjRef>, annotation: &Dict, keys: &Keys) -> Ties {
        let name = |key: Name| Resolve::resolve_key(self, annotation, key).as_name();
        let referred = |key: Name| {
            let (r, object) = self.object_behind(annotation.get_ref(key)?)?;
            (!object.is_null()).then_some(r)
        };
        let kind = match name(keys.subtype) {
            Some(kind) if keys.markup.contains(&kind) => Kind::Markup,
            Some(kind) if kind == keys.popup => Kind::Window,
            Some(kind) if kind == keys.widget => Kind::Widget,
            _ => Kind::Other,
        };
        let markup = kind == Kind::Markup;
        let answers = referred(keys.irt).filter(|_| markup).map(|r| r.num);
        let text = |value: &Object| {
            let text = value.as_string()?;
            (text.bytes.len() <= LONGEST_NAME).then(|| decode_text_string(&text.bytes))
        };
        let is_artwork = name(keys.subtype) == Some(keys.artwork);
        let view_of = on_page::marked_artwork(self, annotation).and_then(|artwork| {
            let behind = artwork.as_objref().and_then(|r| self.object_behind(r));
            match behind {
                Some((r, object)) if object.as_dict().is_some() => Some(Artwork::Object(r.num)),
                Some((_, object)) => text(&object).map(Artwork::Named),
                None => text(&artwork).map(Artwork::Named),
            }
        });
        Ties {
            own,
            kind,
            answers,
            in_group: answers.is_some() && name(keys.rt) == Some(keys.group),
            window: referred(keys.popup).filter(|_| markup),
            parent: referred(keys.parent).filter(|_| kind == Kind::Window),
            view_of,
            name: is_artwork
                .then(|| text(&Resolve::resolve_key(self, annotation, keys.name)))
                .flatten(),
            is_tagged: annotation.contains_key(keys.struct_parent),
        }
    }

    /// The annotations that are `list`, a page's, each in its place, and after them the
    /// windows of theirs that it does not have.
    pub(super) fn members(&self, list: &[Object]) -> Vec<(Id, Ties)> {
        let keys = self.keys();
        // What is no dictionary is no annotation, whatever object it is.
        let read = |own: Option<ObjRef>, object: &Object| {
            let ties = object.as_dict().map(|dict| self.ties(own, dict, &keys));
            ties.unwrap_or_default()
        };
        let mut members: Vec<(Id, Ties)> = list
            .iter()
            .enumerate()
            .map(
                |(i, entry)| match entry.as_objref().map(|r| self.object_behind(r)) {
                    Some(Some((r, object))) => (r.into(), read(Some(r), &object)),
                    Some(None) => (Id::Entry(i), Ties::default()),
                    None => (Id::Entry(i), read(None, entry)),
                },
            )
            .collect();
        let listed: HashSet<Id> = members.iter().map(|(id, _)| *id).collect();
        let mut others: Vec<ObjRef> = members
            .iter()
            .filter_map(|(_, ties)| ties.window)
            .filter(|window| !listed.contains(&(*window).into()))
            .collect();
        others.sort_unstable();
        others.dedup();
        for window in others {
            if let Some((r, object)) = self.object_behind(window) {
                let ties = read(Some(r), &object);
                if ties.kind == Kind::Window {
                    members.push((r.into(), ties));
                }
            }
        }
        members
    }

    /// The page whose `/Annots` has the annotation `r`: the one its `/P` names, where that
    /// is so, and otherwise the first that does. `None` where no page has it.
    ///
    /// Which page has which is noted the first time it has to be looked for, and looked for
    /// again where the note is wrong. Any number may be asked for: while nothing changes, no
    /// page is read more than twice for them all.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{annot, CosDocument, DocumentBuilder, DocumentEditor, Rect};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// # let rect = Rect { x0: 10.0, y0: 70.0, x1: 30.0, y1: 90.0 };
    /// # let note = annot::text_note(editor.document(), rect, "Is this right?", false);
    /// let note = editor.add_annotation(1, note).ok_or("no page")?;
    /// editor.move_page(1, 0);
    /// let page = editor.page_of_annotation(note);
    /// assert_eq!(page, editor.page_ref(0));
    /// let place = editor.page_refs().iter().position(|one| Some(*one) == page);
    /// assert_eq!(place, Some(0), "the page that was the second is the first");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn page_of_annotation(&mut self, r: ObjRef) -> Option<ObjRef> {
        let (r, object) = self.object_behind(r)?;
        let own = object.as_dict()?.get_ref(self.intern(b"P"));
        if own.is_some_and(|page| self.lists(page, r)) {
            return own;
        }
        if self.whereabouts.looked != Some(self.revision) {
            let last = self.whereabouts.noted.get(&r.num).copied();
            if last.is_some_and(|page| self.lists(page, r)) {
                return last;
            }
            self.look_through();
        }
        self.whereabouts.noted.get(&r.num).copied()
    }

    /// Whether `page` is a page of the document that has the annotation `r`.
    fn lists(&mut self, page: ObjRef, r: ObjRef) -> bool {
        if self.whereabouts.revision != self.revision {
            self.whereabouts.revision = self.revision;
            self.whereabouts.pages.clear();
            self.whereabouts.lists.clear();
        }
        let at = match self.whereabouts.pages.get(&page) {
            Some(at) => *at,
            None => {
                let at = self.list_of(page);
                self.whereabouts.pages.insert(page, at);
                at
            }
        };
        let Some(at) = at else {
            return false;
        };
        let asked = self.whereabouts.lists.get(&at);
        if let Some(Some(list)) = asked {
            return list.contains(&r.num);
        }
        let is_asked_again = asked.is_some();
        let Some((_, object)) = self.object_behind(at) else {
            return false;
        };
        let entry = object
            .as_dict()
            .and_then(|page| page.get(self.intern(b"Annots")));
        let list = entry.unwrap_or(&object).as_array().unwrap_or_default();
        let mut numbers = list.iter().filter_map(|entry| self.number_of(entry));
        let read: Option<HashSet<u32>> = is_asked_again.then(|| numbers.by_ref().collect());
        let is_there = match &read {
            Some(read) => read.contains(&r.num),
            None => list.contains(&Object::Ref(r)) || numbers.any(|num| num == r.num),
        };
        self.whereabouts.lists.insert(at, read);
        is_there
    }

    /// The object that the annotations of `page` are listed in, where that is a page of the
    /// document: an array of its own, or the page.
    fn list_of(&self, page: ObjRef) -> Option<ObjRef> {
        if !self.has_page(page) {
            return None;
        }
        let (at, object) = self.object_behind(page)?;
        let list = object.as_dict()?.get_ref(self.intern(b"Annots"));
        list.map_or(Some(at), |list| Some(self.object_behind(list)?.0))
    }

    /// Notes which page each annotation is on.
    fn look_through(&mut self) {
        let annots = self.intern(b"Annots");
        let mut found = HashMap::new();
        let mut read = HashSet::new();
        for page in self.page_refs() {
            let Some((_, object)) = self.object_behind(page) else {
                continue;
            };
            let Some(dict) = object.as_dict() else {
                continue;
            };
            // An array that many pages share is read for the first of them.
            let shared = dict.get_ref(annots);
            if shared.is_some_and(|array| !read.insert(array)) {
                continue;
            }
            let list = Resolve::resolve_key(self, dict, annots);
            for entry in list.as_array().unwrap_or_default() {
                if let Some(num) = self.number_of(entry) {
                    found.entry(num).or_insert(page);
                }
            }
        }
        self.whereabouts.noted = found;
        self.whereabouts.looked = Some(self.revision);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::appearance::tests::parsed;
    use crate::doc::CosDocument;

    /// A document of two pages, objects 3 and 4, whose `/Annots` are these, with `objects`
    /// from the fifth on.
    fn editor(annots: [&str; 2], objects: &[&str]) -> DocumentEditor {
        let mut file = String::from(
            "%PDF-2.0\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
             2 0 obj\n<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 \
             /MediaBox [0 0 200 200] >>\nendobj\n",
        );
        let pages = annots
            .map(|annots| format!("<< /Type /Page /Parent 2 0 R /Annots [{annots}] /Tabs /S >>"));
        let objects = objects.iter().map(|object| (*object).to_string());
        for (i, object) in pages.into_iter().chain(objects).enumerate() {
            file.push_str(&format!("{} 0 obj\n{object}\nendobj\n", i + 3));
        }
        file.push_str("trailer\n<< /Size 40 /Root 1 0 R >>\n%%EOF\n");
        DocumentEditor::new(Arc::new(
            CosDocument::open(file.into_bytes()).expect("it opens"),
        ))
    }

    const FIRST: ObjRef = ObjRef { num: 3, gen: 0 };
    const SECOND: ObjRef = ObjRef { num: 4, gen: 0 };

    fn r(num: u32) -> ObjRef {
        ObjRef::new(num, 0)
    }

    /// The numbers of what `page` lists, zero for one it holds in place.
    fn listed(editor: &DocumentEditor, page: ObjRef) -> Vec<u32> {
        let (_, page) = editor.dictionary_at(page).expect("a page");
        let list = editor.annotations_of(&page);
        list.iter()
            .map(|entry| entry.as_objref().map_or(0, |r| r.num))
            .collect()
    }

    /// The places `places` of page `page`'s list, as they are asked for and answered with.
    fn on(page: u32, places: &[usize]) -> BTreeMap<u32, Vec<usize>> {
        BTreeMap::from([(page, places.to_vec())])
    }

    fn entry(editor: &DocumentEditor, of: u32, key: &[u8]) -> Option<u32> {
        let (_, dict) = editor.dictionary_at(r(of))?;
        dict.get_ref(editor.intern(key)).map(|r| r.num)
    }

    const THREAD: [&str; 9] = [
        // 5 to 13.
        "<< /Subtype /Text /Popup 6 0 R /P 3 0 R >>",
        "<< /Subtype /Popup /Parent 5 0 R >>",
        "<< /Subtype /Text /IRT 5 0 R /RT /R /Popup 8 0 R >>",
        "<< /Subtype /Popup /Parent 7 0 R >>",
        "<< /Subtype /Text /IRT 7 0 R >>",
        "<< /Subtype /Square /IRT 5 0 R /RT /Group >>",
        "<< /Subtype /Circle /Popup 12 0 R >>",
        "<< /Subtype /Popup >>",
        "<< /Subtype /Text /IRT 11 0 R >>",
    ];

    /// What goes with an annotation is what is there only for it, and what stays says
    /// nothing of what has gone.
    #[test]
    fn an_annotation_goes_with_its_thread() {
        let held = "<< /Subtype /Text /IRT 9 0 R >>";
        let list = format!("5 0 R 6 0 R 7 0 R 8 0 R 9 0 R {held} 10 0 R 11 0 R 12 0 R 13 0 R");
        let all = [5, 6, 7, 8, 9, 0, 10, 11, 12, 13];
        for (removed, gone, left) in [
            (5, &[5, 6, 7, 8, 9, 10][..], &[11, 12, 13][..]),
            (6, &[6], &[5, 7, 8, 9, 0, 10, 11, 12, 13]),
            (7, &[7, 8, 9], &[5, 6, 10, 11, 12, 13]),
            (9, &[9], &[5, 6, 7, 8, 10, 11, 12, 13]),
            (10, &[10], &[5, 6, 7, 8, 9, 0, 11, 12, 13]),
            // One whose window does not say whose it is.
            (11, &[11, 12, 13], &[5, 6, 7, 8, 9, 0, 10]),
            (12, &[12], &[5, 6, 7, 8, 9, 0, 10, 11, 13]),
        ] {
            let mut editor = editor([&list, ""], &THREAD);
            assert_eq!(listed(&editor, FIRST), all);
            let went = editor.remove_annotation(r(removed)).expect("it is there");
            let went: Vec<u32> = went.iter().map(|r| r.num).collect();
            assert_eq!(went, gone, "with {removed}");
            assert_eq!(listed(&editor, FIRST), left, "without {removed}");
            for num in 5..14 {
                let there = editor.dictionary_at(r(num)).is_some();
                assert_eq!(there, !gone.contains(&num), "{num} without {removed}");
                for key in [&b"IRT"[..], b"Popup", b"Parent"] {
                    let named = entry(&editor, num, key);
                    let named = named.filter(|named| gone.contains(named));
                    assert_eq!(named, None, "{num} without {removed}");
                }
            }
            assert!(editor.remove_annotation(r(removed)).is_none());
        }
    }

    /// Some annotations leave a page while what is tied to them stays, and what stays says
    /// nothing of them: it has no window that is not there, and is no answer to one.
    #[test]
    fn what_stays_is_tied_to_nothing_that_is_gone() {
        let held = "<< /Subtype /Text /IRT 5 0 R /RT /R /Popup 6 0 R /NM (held) >>";
        let list = format!("5 0 R 6 0 R 7 0 R 8 0 R 9 0 R {held} 10 0 R 11 0 R 12 0 R 13 0 R");
        let mut editor = editor([&list, ""], &THREAD);
        let (_, page) = editor.dictionary_at(FIRST).expect("the page");
        let members = editor.members(&editor.annotations_of(&page));
        let (asked, along) = ([Id::Object(5), Id::Object(9)], |id| id != Id::Object(7));
        let gone = threads(&members, &asked, |id| along(id) && id != Id::Entry(5));
        let expected = [5, 6, 9, 10].map(Id::Object);
        assert_eq!(
            gone,
            HashSet::from(expected),
            "7 stays, and what is asked for goes"
        );

        let leaves = |at: usize| members.get(at).is_some_and(|(id, _)| gone.contains(id));
        editor.take_off(FIRST, &members, &gone, leaves);
        assert_eq!(listed(&editor, FIRST), [7, 8, 0, 11, 12, 13]);
        let (_, page) = editor.dictionary_at(FIRST).expect("the page");
        let held = editor.annotations_of(&page)[2].clone();
        let held = held.as_dict().expect("it is held in place");
        let says = |of: &Dict| {
            let keys = [&b"IRT"[..], b"RT", b"Popup"].map(|key| editor.intern(key));
            keys.map(|key| of.contains_key(key))
        };
        assert_eq!(says(held), [false; 3]);
        assert!(held.contains_key(editor.intern(b"NM")));
        for (num, expected) in [
            (7, [false, false, true]),
            (11, [false, false, true]),
            (13, [true, false, false]),
        ] {
            let (_, dict) = editor.dictionary_at(r(num)).expect("it stays");
            assert_eq!(says(&dict), expected, "{num}");
        }
        // They are off the page, and are objects of the document still.
        assert!(editor.dictionary_at(r(5)).is_some());
    }

    /// With a 3D annotation goes what is made for a view of it, by whichever of the two
    /// ways that says which one it is, and what answers that.
    #[test]
    fn what_is_made_for_a_view_goes_with_its_artwork() {
        let objects = [
            // 5 to 15.
            "<< /Subtype /3D /NM (part) >>",
            "<< /Subtype /3D /NM (part) >>",
            "<< /Subtype /Text /ExData << /Subtype /Markup3D /3DA 5 0 R /3DV << >> >> >>",
            "<< /Subtype /Text /IRT 7 0 R >>",
            "<< /Subtype /Square /ExData << /Subtype /Markup3D /3DA 12 0 R /3DV 13 0 R >> >>",
            "<< /Subtype /Circle /ExData << /Subtype /Markup3D /3DA (other) /3DV << >> >> >>",
            // One that names an artwork and no view of it is seen without either.
            "<< /Subtype /Text /ExData << /Subtype /Markup3D /3DA 5 0 R >> >>",
            "<FEFF0070006100720074>",
            "<< /Type /3DView >>",
            "<< /Subtype /3D /NM (alone) >>",
            "<< /Subtype /Text /ExData << /Subtype /Markup3D /3DA (alone) /3DV << >> >> >>",
        ];
        let list = "5 0 R 6 0 R 7 0 R 8 0 R 9 0 R 10 0 R 11 0 R 14 0 R 15 0 R";
        for (removed, gone) in [
            // The first of the two with the name is the one it is of.
            (5, &[5, 7, 8, 9][..]),
            (6, &[6]),
            (7, &[7, 8]),
            (14, &[14, 15]),
        ] {
            let mut editor = editor([list, ""], &objects);
            let went = editor.remove_annotation(r(removed)).expect("it is there");
            let mut went: Vec<u32> = went.iter().map(|r| r.num).collect();
            went.sort_unstable();
            assert_eq!(went, gone, "{removed}");
        }
    }

    /// A page that is left with none has no list, and one that lists an annotation twice
    /// lists it no more.
    #[test]
    fn nothing_is_left_of_the_last() {
        let square = "<< /Subtype /Square >>";
        let mut editor = editor(["5 0 R 5 0 R", "6 0 R"], &[square, square]);
        assert_eq!(editor.remove_annotation(r(5)), Some(vec![r(5)]));
        let (_, page) = editor.dictionary_at(FIRST).expect("the page");
        assert!(!page.contains_key(editor.intern(b"Annots")));
        assert!(page.contains_key(editor.intern(b"Tabs")));
        assert_eq!(listed(&editor, SECOND), [6]);
    }

    /// Of what no page has, or is a field's, or is no annotation, nothing is taken away.
    #[test]
    fn what_is_no_pages_is_not_removed() {
        let mut editor = editor(
            ["5 0 R 7 0 R", ""],
            &[
                "<< /Subtype /Widget /FT /Tx /T (a) >>",
                "<< /Subtype /Square >>",
                "(no annotation)",
                "<< /Subtype /Popup /Parent 6 0 R >>",
            ],
        );
        for num in [5, 6, 7, 8, 9, 3, 1] {
            assert_eq!(editor.remove_annotation(r(num)), None, "{num}");
        }
        assert!(!editor.is_dirty());
    }

    /// Those that go together leave the page and the document as they do one after another.
    #[test]
    fn several_annotations_go_as_each_does() {
        let held = "<< /Subtype /Text /IRT 9 0 R >>";
        let list = format!("5 0 R 6 0 R 7 0 R 8 0 R 9 0 R {held} 10 0 R 11 0 R 12 0 R 13 0 R");
        // The number of the object at each place, and zero for the one held in place.
        let numbers = [5, 6, 7, 8, 9, 0, 10, 11, 12, 13];
        let state = |editor: &DocumentEditor| {
            let each = (3..14).map(|num| editor.dictionary_at(r(num)));
            (listed(editor, FIRST), each.collect::<Vec<_>>())
        };
        for (a, b) in (0..100).map(|pair| (pair / 10, pair % 10)) {
            let mut each = editor([&list, ""], &THREAD);
            for num in [numbers[a], numbers[b]] {
                // What went with the first is not there to be asked for.
                let there = listed(&each, FIRST).iter().position(|n| *n == num);
                if let Some(at) = there {
                    let gone = each.remove_annotations(&on(0, &[at]));
                    gone.expect("it is there");
                }
            }

            let mut together = editor([&list, ""], &THREAD);
            let going = together.places_with(FIRST, &[b, a]);
            let gone = together.remove_annotations(&on(0, &[b, a]));
            assert_eq!(state(&together), state(&each), "without {a} and {b}");
            let left = listed(&each, FIRST);
            let went = (0..10).filter(|at| !left.contains(&numbers[*at]));
            let went: Vec<usize> = went.collect();
            assert_eq!(gone, Some(on(0, &went)), "with {a} and {b}");
            assert_eq!(going, went, "before {a} and {b}");
        }
        // A window that the list does not have is no place of it.
        let one = editor(["5 0 R", ""], &THREAD);
        assert_eq!(one.places_with(FIRST, &[0]), [0]);
        assert_eq!(one.annotations_with(FIRST, &[0]), [r(5), r(6)]);
    }

    /// A window of two goes when both do, and what is no annotation is only taken off the
    /// list.
    #[test]
    fn a_page_is_rid_of_what_is_asked_for() {
        let objects = [
            "<< /Subtype /Text /Popup 7 0 R >>",
            "<< /Subtype /Square /Popup 7 0 R >>",
            "<< /Subtype /Popup >>",
            "(no annotation)",
            "<< /Subtype /Widget /FT /Tx /T (a) >>",
        ];
        let list = ["5 0 R 6 0 R 7 0 R 8 0 R 30 0 R 12 9 0 R", ""];
        let mut one = editor(list, &objects);
        for asked in [
            on(0, &[6]),
            on(0, &[0, 6]),
            on(0, &[7]),
            on(1, &[0]),
            on(2, &[]),
            BTreeMap::from([(0, vec![0]), (1, vec![0])]),
        ] {
            assert_eq!(one.remove_annotations(&asked), None, "{asked:?}");
        }
        assert_eq!(one.remove_annotations(&on(0, &[])), Some(on(0, &[])));
        assert!(!one.is_dirty());

        let gone = one.remove_annotations(&on(0, &[1, 0]));
        assert_eq!(gone, Some(on(0, &[0, 1, 2])));
        assert_eq!(listed(&one, FIRST), [8, 30, 0, 9]);
        let gone = one.remove_annotations(&on(0, &[2, 0, 1]));
        assert_eq!(gone, Some(on(0, &[0, 1, 2])));
        assert_eq!(listed(&one, FIRST), [9]);
        let left = one.get(r(8)).expect("the string stays");
        assert!(left.as_string().is_some(), "{left:?}");
    }

    /// The annotations of several pages go together, one that two of them list from both, and
    /// a page that the document has twice is one page.
    #[test]
    fn several_pages_are_rid_of_theirs_at_once() {
        let square = "<< /Subtype /Square >>";
        let circle = "<< /Subtype /Circle >>";
        let list = ["5 0 R 6 0 R 7 0 R", "7 0 R 8 0 R"];
        let objects = [square, circle, square, circle];
        let mut two = editor(list, &objects);
        let asked = BTreeMap::from([(0, vec![2, 0]), (1, vec![1])]);
        let gone = BTreeMap::from([(0, vec![0, 2]), (1, vec![1])]);
        assert_eq!(two.remove_annotations(&asked), Some(gone));
        // What the first page had of it is gone from there, and from the document.
        assert_eq!(listed(&two, FIRST), [6]);
        assert_eq!(listed(&two, SECOND), [7]);
        assert_eq!(two.dictionary_at(r(7)), None);

        let mut same = editor(list, &objects);
        let kids = [FIRST, SECOND, FIRST].map(Object::Ref).to_vec();
        let mut root = same.dictionary_at(r(2)).expect("the root").1;
        root.insert(Name::KIDS, Object::Array(kids));
        root.insert(same.intern(b"Count"), Object::Int(3));
        same.put(r(2), Object::Dict(root));
        let doc = same.view().expect("it opens");
        let mut same = DocumentEditor::new(doc);
        let asked = BTreeMap::from([(0, vec![0]), (2, vec![1])]);
        let gone = BTreeMap::from([(0, vec![0, 1]), (2, vec![0, 1])]);
        assert_eq!(same.remove_annotations(&asked), Some(gone));
        assert_eq!(listed(&same, FIRST), [7]);
    }

    /// Where a page is not the one `/P` names, and where it was is not where it is.
    #[test]
    fn an_annotation_is_found_where_it_is() {
        let square = "<< /Subtype /Square /P 3 0 R >>";
        let bare = "<< /Subtype /Square >>";
        let list = ["7 0 R 8 0 R", "5 0 R 6 0 R 9 0 R"];
        let objects = [square, bare, bare, square, "8 0 R"];
        let mut editor = editor(list, &objects);
        // Object 9 is a reference to 8, which the first page has as well.
        for (num, page) in [(5, SECOND), (6, SECOND), (7, FIRST), (8, FIRST), (9, FIRST)] {
            assert_eq!(editor.page_of_annotation(r(num)), Some(page), "{num}");
        }
        assert!(editor.delete_page(0));
        assert_eq!(editor.page_of_annotation(r(7)), None);
        assert_eq!(editor.page_of_annotation(r(8)), Some(SECOND));
        assert_eq!(editor.remove_annotation(r(7)), None);
        assert_eq!(editor.remove_annotation(r(6)), Some(vec![r(6)]));
        assert_eq!(listed(&editor, SECOND), [5, 9]);
    }

    /// A window is its `/Parent`'s, whoever else names it, and one that has none is
    /// everybody's who does.
    #[test]
    fn a_window_that_two_name() {
        let named = "<< /Subtype /Text /Popup 7 0 R >>";
        let list = ["5 0 R 6 0 R 7 0 R", ""];
        let mut one = editor(list, &[named, named, "<< /Subtype /Popup /Parent 6 0 R >>"]);
        assert_eq!(one.remove_annotation(r(5)), Some(vec![r(5)]));
        assert_eq!(one.remove_annotation(r(6)), Some(vec![r(6), r(7)]));

        let mut one = editor(list, &[named, named, "<< /Subtype /Popup /Parent 6 0 R >>"]);
        assert_eq!(one.remove_annotation(r(6)), Some(vec![r(6), r(7)]));
        assert_eq!(listed(&one, FIRST), [5]);
        assert_eq!(entry(&one, 5, b"Popup"), None);

        let mut one = editor(list, &[named, named, "<< /Subtype /Popup >>"]);
        assert_eq!(one.remove_annotation(r(5)), Some(vec![r(5)]));
        assert_eq!(entry(&one, 6, b"Popup"), Some(7));
        assert_eq!(one.remove_annotation(r(6)), Some(vec![r(6), r(7)]));
    }

    /// A window that its page does not list goes with whoever has it, and by itself.
    #[test]
    fn a_window_no_page_lists_goes_too() {
        let objects = [
            "<< /Subtype /Text /Popup 6 0 R >>",
            "<< /Subtype /Popup /Parent 5 0 R >>",
        ];
        let mut one = editor(["5 0 R", ""], &objects);
        assert_eq!(one.remove_annotation(r(5)), Some(vec![r(5), r(6)]));
        let mut one = editor(["5 0 R", ""], &objects);
        assert_eq!(one.remove_annotation(r(6)), Some(vec![r(6)]));
        assert_eq!(entry(&one, 5, b"Popup"), None);
        assert_eq!(listed(&one, FIRST), [5]);
    }

    /// Annotations that answer each other in a circle, and windows of each other, are
    /// gone round once.
    #[test]
    fn a_circle_ends() {
        let mut editor = editor(
            ["5 0 R 6 0 R 7 0 R 8 0 R", ""],
            &[
                "<< /Subtype /Text /IRT 6 0 R >>",
                "<< /Subtype /Text /IRT 5 0 R >>",
                "<< /Subtype /Popup /Parent 8 0 R >>",
                "<< /Subtype /Popup /Parent 7 0 R >>",
            ],
        );
        assert_eq!(editor.remove_annotation(r(5)), Some(vec![r(5), r(6)]));
        assert_eq!(editor.remove_annotation(r(8)), Some(vec![r(8), r(7)]));
        assert_eq!(listed(&editor, FIRST), []);
    }

    /// The look that was drawn for an annotation is nowhere once it is gone, and what is
    /// drawn next is written where it was.
    #[test]
    fn a_look_goes_with_its_annotation() {
        let mut editor = editor(["", ""], &[]);
        let square = "<< /Type /Annot /Subtype /Square /Rect [10 10 90 60] /C [1 0 0] >>";
        let square = parsed(&editor.doc, square);
        let added = editor.add_annotation(1, square.clone()).expect("added");
        let (_, dict) = editor.dictionary_at(added).expect("the annotation");
        let form = crate::appearance::normal_form(&editor, &dict).expect("a look");
        assert_eq!(editor.remove_annotation(added), Some(vec![added]));
        assert!(!editor.changed_numbers().contains(&form.num));
        assert!(editor.get(form).is_none_or(|object| object.is_null()));

        let next = editor.add_annotation(0, square).expect("added");
        let (_, dict) = editor.dictionary_at(next).expect("the annotation");
        let look = crate::appearance::normal_form(&editor, &dict);
        assert_eq!(look, Some(form));
    }

    /// Which ties an annotation cannot have, and that those it had are nobody's concern.
    #[test]
    fn a_tie_that_cannot_be_is_told_by_its_entry() {
        let list = "5 0 R 6 0 R 7 0 R 8 0 R 9 0 R 10 0 R 11 0 R 12 0 R 13 0 R 14 0 R";
        let mut objects = THREAD.to_vec();
        objects.push("<< /Subtype /Link >>");
        objects.push("<< /Subtype /Text >>");
        let mut editor = editor([list, "15 0 R"], &objects);
        let text = |entries: &str| format!("<< /Subtype /Text {entries} >>");
        let window = |parent: u32| format!("<< /Subtype /Popup /Parent {parent} 0 R >>");
        for (annotation, refused) in [
            (text("/IRT 5 0 R"), None),
            (text("/IRT 5 0 R /RT /Group"), None),
            (text("/IRT 10 0 R"), None),
            (text("/IRT 10 0 R /RT /Group"), Some("IRT")),
            // On the other page, and on none.
            (text("/IRT 15 0 R"), Some("IRT")),
            (text("/IRT 1 0 R"), Some("IRT")),
            (text("/Popup 6 0 R"), Some("Popup")),
            (text("/Popup 12 0 R"), Some("Popup")),
            (text("/Popup 13 0 R"), Some("Popup")),
            (window(5), Some("Parent")),
            (window(9), None),
            (window(14), Some("Parent")),
            // A link answers nothing, whatever it says.
            ("<< /Subtype /Link /IRT 15 0 R >>".into(), None),
        ] {
            let dict = parsed(&editor.doc, &annotation);
            assert_eq!(editor.unfit_tie(FIRST, &dict), refused, "{annotation}");
        }

        for (num, annotation, refused) in [
            // It has a subordinate, which a primary that answers another cannot.
            (5, text("/Popup 6 0 R /IRT 11 0 R"), Some("IRT")),
            // Itself, and what answers it.
            (13, text("/IRT 13 0 R"), Some("IRT")),
            (7, text("/IRT 9 0 R /Popup 8 0 R"), Some("IRT")),
            (7, text("/IRT 11 0 R /Popup 8 0 R"), None),
            (7, text("/IRT 5 0 R /RT /Group /Popup 8 0 R"), None),
            (7, text("/IRT 5 0 R /RT /R"), None),
            (7, text("/IRT 5 0 R /Popup 6 0 R"), Some("Popup")),
            (
                11,
                "<< /Subtype /Circle /Popup 6 0 R >>".into(),
                Some("Popup"),
            ),
            (6, window(9), None),
            (6, window(7), Some("Parent")),
            // What it had is not looked at.
            (12, "<< /Subtype /Popup /Open true >>".into(), None),
        ] {
            let (_, was) = editor.dictionary_at(r(num)).expect("an annotation");
            let now = parsed(&editor.doc, &annotation);
            let told = editor.unfit_change(r(num), &was, &now);
            assert_eq!(told, refused, "{num} as {annotation}");
        }
        assert!(!editor.is_dirty());
    }

    /// Both ends of a tie say it once one does, and a window that is let go of goes.
    #[test]
    fn a_window_and_its_annotation_name_each_other() {
        let mut editor = editor(
            ["5 0 R 6 0 R 7 0 R 8 0 R", ""],
            &[
                "<< /Subtype /Text /Popup 6 0 R >>",
                "<< /Subtype /Popup /Parent 5 0 R >>",
                "<< /Subtype /Text >>",
                "<< /Subtype /Popup >>",
            ],
        );
        let change = |editor: &mut DocumentEditor, num: u32, annotation: &str| {
            let (at, was) = editor.dictionary_at(r(num)).expect("an annotation");
            let now = parsed(&editor.doc, annotation);
            assert_eq!(editor.unfit_change(at, &was, &now), None, "{annotation}");
            editor.put_stated(at, Object::Dict(now));
            editor.tie(at, &was);
        };
        // A window given to one that had none, from its own side and from the other.
        change(&mut editor, 6, "<< /Subtype /Popup /Parent 7 0 R >>");
        assert_eq!(entry(&editor, 5, b"Popup"), None);
        assert_eq!(entry(&editor, 7, b"Popup"), Some(6));
        change(&mut editor, 5, "<< /Subtype /Text /Popup 8 0 R >>");
        assert_eq!(entry(&editor, 8, b"Parent"), Some(5));
        assert_eq!(listed(&editor, FIRST), [5, 6, 7, 8]);
        // One that is let go of.
        change(&mut editor, 7, "<< /Subtype /Text >>");
        assert_eq!(listed(&editor, FIRST), [5, 7, 8]);
        assert!(editor.dictionary_at(r(6)).is_none());
    }

    /// A widget is taken with its field where that has no other, and out of it where it has;
    /// and one that others are under as well is a field yet, and no widget.
    #[test]
    fn a_widget_that_is_taken_leaves_the_form() {
        let mut editor = editor(
            ["5 0 R 7 0 R 9 0 R 12 0 R 13 0 R", "8 0 R 10 0 R"],
            &[
                // 5 to 13.
                "<< /Subtype /Widget /FT /Tx /T (own) >>",
                "<< /FT /Tx /T (two) /Kids [7 0 R 8 0 R] >>",
                "<< /Subtype /Widget /Parent 6 0 R >>",
                "<< /Subtype /Widget /Parent 6 0 R >>",
                "<< /Subtype /Widget /FT /Tx /T (over) /Kids [10 0 R] >>",
                "<< /Subtype /Widget /T (under) /Parent 9 0 R >>",
                "<< /Fields [5 0 R 6 0 R 9 0 R] /XFA (anew) >>",
                "<< /Subtype /Text /Popup 13 0 R >>",
                "<< /Subtype /Popup /Parent 12 0 R >>",
            ],
        );
        let [form, subtype] = [&b"AcroForm"[..], b"Subtype"].map(|key| editor.intern(key));
        editor.update_catalog(|catalog| {
            catalog.insert(form, Object::Ref(r(11)));
        });
        let names = |editor: &DocumentEditor| -> Vec<String> {
            let fields = editor.fields().into_iter();
            fields.map(|field| field.name).collect()
        };
        assert_eq!(names(&editor), ["own", "two", "over.under"]);

        // The note goes with its window, which is no other annotation.
        assert_eq!(editor.take_annotations(FIRST, &[0, 1, 2, 3, 7]), 4);
        assert_eq!(listed(&editor, FIRST), Vec::<u32>::new());
        assert_eq!(listed(&editor, SECOND), [8, 10]);
        assert_eq!(names(&editor), ["two", "over.under"]);
        let there = |num| editor.dictionary_at(r(num)).map(|(_, dict)| dict);
        assert!(there(5).is_none() && there(7).is_none());
        assert!(there(9).is_some_and(|field| !field.contains_key(subtype)));

        assert_eq!(editor.take_annotations(SECOND, &[0, 1]), 2);
        assert_eq!(names(&editor), Vec::<String>::new());
        let has_form = |catalog: Dict| catalog.contains_key(form);
        assert!(!editor.catalog().is_some_and(has_form));
    }
}
