//! Putting the annotations of a file into a document.
//!
//! What becomes of each is decided first, by what its page has and what the file says, so that
//! nothing is written before that is known of them all. Then each is copied with what it
//! reaches, as an object that all the others can name, and of what each says that it answers
//! only that is left which it does answer on its page.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use tinker_pdf_cos::resolve::Looked;
use tinker_pdf_cos::{answers, Dict, DocumentEditor, GraftMap, ObjRef, Object, OpenError, Resolve};

use super::names::{is_made_for, is_outdated, is_same, own_name, parted, Names};
use super::source::{led_to, page_of};
use super::{AnnotationData, AnnotationRefusal, RefusedAnnotation};
use crate::annotate;
use crate::annotations::{kind_of, remove, AnnotationKind, Annots};
use crate::copies::Copies;
use crate::form_data::{FormDataError, MAX_FORM_DATA_BYTES};
use crate::glyph_match::locked;
use crate::layers;

/// What an import does with an annotation that its page has already.
///
/// ```
/// # use tinker_pdf::form_data::{
/// #     self, AnnotationExport, AnnotationImport, ImportOutcome, KnownAnnotations,
/// # };
/// # use tinker_pdf::{Annotation, Document, DocumentBuilder, annotate};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let original = Document::open(builder.finish())?;
/// # let mut reviewed = original.editor();
/// # let place = (20.0, 60.0, 40.0, 80.0);
/// # let note = annotate::add(&mut reviewed, 0, &Annotation::text(place, "Is this so?"))?;
/// # annotate::add(&mut reviewed, 1, &Annotation::stamp(place, "Draft"))?;
/// # let mut asked = annotate::read(&reviewed, note).ok_or("no note")?;
/// # asked.unique_name = Some("q1".to_string());
/// # annotate::update(&mut reviewed, note, &asked)?;
/// # let export = |editor: &_| form_data::export_annotations(editor, &AnnotationExport::default());
/// # let first = export(&reviewed)?.data;
/// # asked.contents = Some("Is this so, still?".to_string());
/// # annotate::update(&mut reviewed, note, &asked)?;
/// # let second = export(&reviewed)?.data;
/// # let mut editor = original.editor();
/// # form_data::import_annotations(&mut editor, &first, &AnnotationImport::default())?;
/// // The document has the comments, one of which says something else by now.
/// let how = AnnotationImport { known: KnownAnnotations::Replace, ..AnnotationImport::default() };
/// let done = form_data::import_annotations(&mut editor, &second, &how)?;
/// assert_eq!(done[0].outcome, ImportOutcome::Replaced);
/// let page = annotate::on_page(&editor, 0).ok_or("no page")?;
/// assert_eq!(page.annotations[0].contents.as_deref(), Some("Is this so, still?"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum KnownAnnotations {
    /// It leaves the page's own as that is.
    #[default]
    Keep,
    /// It puts the file's in its place, and the pop-up window that the file has for it in the
    /// place of the one that it had there.
    Replace,
}

/// How [`import_annotations`] puts annotations into a document.
///
/// Comments on a report that became a part of another document, whose first pages are not its own:
///
/// ```
/// # use std::collections::BTreeMap;
/// # use tinker_pdf::form_data::{self, AnnotationExport, AnnotationImport};
/// # use tinker_pdf::{Annotation, Document, DocumentBuilder, annotate};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let original = Document::open(builder.finish())?;
/// # let mut reviewed = original.editor();
/// # let place = (20.0, 60.0, 40.0, 80.0);
/// # let note = annotate::add(&mut reviewed, 0, &Annotation::text(place, "Is this so?"))?;
/// # annotate::add(&mut reviewed, 1, &Annotation::stamp(place, "Draft"))?;
/// # let exported = form_data::export_annotations(&reviewed, &AnnotationExport::default())?;
/// # let data = exported.data;
/// # let mut builder = DocumentBuilder::new();
/// # for _ in 0..5 {
/// #     builder.add_page(200.0, 100.0, |_| {});
/// # }
/// # let mut editor = Document::open(builder.finish())?.editor();
/// let pages = Some(BTreeMap::from([(0, 3), (1, 4)]));
/// let how = AnnotationImport { pages, ..AnnotationImport::default() };
/// let done = form_data::import_annotations(&mut editor, &data, &how)?;
/// assert_eq!(done.iter().map(|one| one.onto).collect::<Vec<_>>(), [Some(3), Some(4)]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AnnotationImport {
    /// What becomes of an annotation that its page has already.
    pub known: KnownAnnotations,
    /// Which page of the document each page of the file is, both counted from zero, where the one
    /// is not a copy of the other: one that was cut or reordered, or whose pages went into
    /// another. A page of the file that is not there goes nowhere, and what is on it with it.
    /// `None` has each page be the one of its number.
    pub pages: Option<BTreeMap<u32, u32>>,
}

impl AnnotationImport {
    /// The page of the document that the page `page` of the file is.
    fn onto(&self, page: u32) -> Option<u32> {
        match &self.pages {
            None => Some(page),
            Some(pages) => pages.get(&page).copied(),
        }
    }
}

/// What became of an annotation of a file in a document.
///
/// ```
/// # use tinker_pdf::form_data::{
/// #     self, AnnotationExport, AnnotationImport, AnnotationRefusal, ImportOutcome,
/// # };
/// # use tinker_pdf::{Annotation, Document, DocumentBuilder, annotate};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let original = Document::open(builder.finish())?;
/// # let mut reviewed = original.editor();
/// # let place = (20.0, 60.0, 40.0, 80.0);
/// # let note = annotate::add(&mut reviewed, 0, &Annotation::text(place, "Is this so?"))?;
/// # annotate::add(&mut reviewed, 1, &Annotation::stamp(place, "Draft"))?;
/// # let exported = form_data::export_annotations(&reviewed, &AnnotationExport::default())?;
/// # let data = exported.data;
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// // Into a document that has only the first of the two pages, and then once more.
/// let mut outcomes = || -> Result<Vec<ImportOutcome>, form_data::FormDataError> {
///     let done = form_data::import_annotations(&mut editor, &data, &AnnotationImport::default())?;
///     Ok(done.into_iter().map(|one| one.outcome).collect())
/// };
/// let gone = ImportOutcome::Refused(AnnotationRefusal::NoSuchPage);
/// assert_eq!(outcomes()?, [ImportOutcome::Added, gone]);
/// assert_eq!(outcomes()?, [ImportOutcome::Kept, gone]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ImportOutcome {
    /// It is a new one of its page.
    Added,
    /// Its page had it already, and has it as it was.
    Kept,
    /// Its page had it already, and has it now as the file does.
    Replaced,
    /// It is not in the document.
    Refused(AnnotationRefusal),
}

/// An annotation of a file and what became of it, one of the answers of
/// [`import_annotations`].
///
/// ```
/// # use tinker_pdf::form_data::{self, AnnotationExport, AnnotationImport, ImportedAnnotation};
/// # use tinker_pdf::{Annotation, AnnotationKind, Document, DocumentBuilder, annotate};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let original = Document::open(builder.finish())?;
/// # let mut reviewed = original.editor();
/// # let place = (20.0, 60.0, 40.0, 80.0);
/// # let note = annotate::add(&mut reviewed, 0, &Annotation::text(place, "Is this so?"))?;
/// # annotate::add(&mut reviewed, 1, &Annotation::stamp(place, "Draft"))?;
/// # let exported = form_data::export_annotations(&reviewed, &AnnotationExport::default())?;
/// # let data = exported.data;
/// let mut editor = original.editor();
/// let how = AnnotationImport::default();
/// let done = form_data::import_annotations(&mut editor, &data, &how)?;
/// // What it is in the document, for a program that turns to it.
/// let ImportedAnnotation { kind, onto, reference, .. } = &done[1];
/// assert_eq!((kind, *onto), (&AnnotationKind::Stamp, Some(1)));
/// let stamp = annotate::read(&editor, reference.ok_or("held in the page")?);
/// assert!(stamp.is_some_and(|stamp| stamp.has_appearance));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ImportedAnnotation {
    /// Its place in the list of the file, or `None` for a pop-up window that is on none.
    pub index: Option<usize>,
    /// The page that the file has it on, counted from zero, or `None` where it does not say.
    pub page: Option<u32>,
    /// What it is.
    pub kind: AnnotationKind,
    /// What became of it.
    pub outcome: ImportOutcome,
    /// The page of the document that has it, counted from zero: the first, where the document has
    /// that page more than once. `None` where none has it.
    pub onto: Option<u32>,
    /// The annotation of the document that it is. `None` where it is none, where its page holds
    /// it in place, and for the window of one that its page had already and has as it was.
    pub reference: Option<ObjRef>,
    /// The name of the annotation that it says it answers, where it answers none now: neither
    /// the file nor its page has that, or that answers it in its turn.
    pub unanswered: Option<String>,
    /// Whether it has lost its name (`/NM`), which something else on its page has and which is
    /// one's alone there (Table 164): a link, a field, or an annotation that somebody else made.
    pub is_unnamed: bool,
    /// Whether it named something that is not to be had out of a file, or that did not get into
    /// the document, and does no more.
    pub is_cut: bool,
    /// Whether the document does something from now on that the file had for it: an action, or a
    /// script that is run for its artwork ([`AnnotationData::remove_actions`]).
    pub acts: bool,
}

impl ImportedAnnotation {
    fn new(
        index: Option<usize>,
        page: Option<u32>,
        kind: &AnnotationKind,
        outcome: ImportOutcome,
    ) -> ImportedAnnotation {
        ImportedAnnotation {
            index,
            page,
            kind: kind.clone(),
            outcome,
            onto: None,
            reference: None,
            unanswered: None,
            is_unnamed: false,
            is_cut: false,
            acts: false,
        }
    }
}

/// Puts the annotations of a file into the document that `editor` has, each on the page that the
/// file says, or that `how` has in its place, after those that this has already. Returns what
/// became of each, in the order of the file, those among them that were none when it was read
/// ([`AnnotationData::refused`]).
///
/// An annotation gets in as the file has it, with all that it reaches; for one that comes without
/// a look none is drawn ([`crate::annotate::redraw`] does). A layer that the document has too, by
/// its name, is that one, and any other comes along. What answers another answers the one of the
/// file, or else the one that the page has of that name. An action that goes to a page goes to
/// that page of the document, as `how` has it, or nowhere.
///
/// One that its page has already is not put there again, and `how` says which of the two the page
/// has then. It is the same by its name, its kind, who made it and when, or where it has no name
/// by what it says: its kind, its place, its text, its colour, all that is no part of its look. Of
/// one that was changed since a revision ([`super::AnnotationExport::since`]) the file has what it
/// said there as well. So a file put in again changes nothing.
///
/// This is one change of the document, and is undone as one.
///
/// ```
/// # use tinker_pdf::form_data::{self, AnnotationExport, AnnotationImport};
/// # use tinker_pdf::{Annotation, Document, DocumentBuilder, annotate};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let original = Document::open(builder.finish())?;
/// # let mut reviewed = original.editor();
/// # let place = (20.0, 60.0, 40.0, 80.0);
/// # let note = annotate::add(&mut reviewed, 0, &Annotation::text(place, "Is this so?"))?;
/// # annotate::add(&mut reviewed, 1, &Annotation::stamp(place, "Draft"))?;
/// # let exported = form_data::export_annotations(&reviewed, &AnnotationExport::default())?;
/// # let data = exported.data;
/// let mut editor = original.editor();
/// let how = AnnotationImport::default();
/// assert_eq!(form_data::import_annotations(&mut editor, &data, &how)?.len(), 2);
/// let first = editor.save(&Default::default());
/// // Put in again, a file changes nothing.
/// form_data::import_annotations(&mut editor, &data, &how)?;
/// assert_eq!(editor.save(&Default::default()), first);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Errors
///
/// [`FormDataError::Locked`] for a document that no password has opened,
/// [`FormDataError::Unreadable`] for one that something of has not arrived, and
/// [`FormDataError::TooLarge`] where what the annotations of its pages are known by comes to
/// more than [`MAX_FORM_DATA_BYTES`]. Nothing was changed then.
pub fn import_annotations(
    editor: &mut DocumentEditor,
    data: &AnnotationData,
    how: &AnnotationImport,
) -> Result<Vec<ImportedAnnotation>, FormDataError> {
    let _entry = editor.enter("form_data::import_annotations");
    if locked(editor.document()) {
        return Err(FormDataError::Locked);
    }
    let imported = editor.if_whole(&data.file, |editor| imported(editor, data, how));
    imported.map_err(|miss| FormDataError::Unreadable(OpenError::SourceUnavailable(miss)))?
}

/// [`import_annotations`] of what is there of the document.
fn imported(
    editor: &mut DocumentEditor,
    data: &AnnotationData,
    how: &AnnotationImport,
) -> Result<Vec<ImportedAnnotation>, FormDataError> {
    let mut budget = Copies::new(MAX_FORM_DATA_BYTES);
    let plan = Plan::of(editor, data, how, &mut budget);
    // What names one that does not get in would name nothing, or bring it along after all.
    let stays: Vec<usize> = (plan.goes.iter().enumerate())
        .filter(|(_, goes)| goes.page().is_some())
        .map(|(at, _)| at)
        .collect();
    let fewer = match stays.len() == data.items.len() {
        true => None,
        false => Some(data.only(&stays.iter().copied().collect())?),
    };
    let staying = fewer.as_ref().unwrap_or(data);
    let goes: Vec<Goes> = (stays.iter())
        .filter_map(|at| plan.goes.get(*at).copied())
        .collect();
    let says = plan.said(staying, &stays, &mut budget);
    let layers = layers_of_both(editor, staying, &mut budget)?;
    if budget.refused() > 0 {
        return Err(FormDataError::TooLarge);
    }

    let gone = plan.gone();
    let mut writer = Writer::new(editor, (staying, how), &goes, &says, layers);
    writer.write(&gone);
    let Writer { is, cut, loose, .. } = writer;

    let told = data.items.iter().zip(&plan.goes);
    let mut told: Vec<ImportedAnnotation> = told
        .map(|(item, goes)| ImportedAnnotation {
            onto: goes.onto(),
            ..ImportedAnnotation::new(item.index, Some(item.page), &item.kind, goes.outcome())
        })
        .collect();
    for (at, (place, item)) in stays.iter().zip(&staying.items).enumerate() {
        let (Some(told), Some(says)) = (told.get_mut(*place), says.get(at)) else {
            continue;
        };
        told.reference = is.get(at).copied().flatten();
        if told.outcome != ImportOutcome::Kept {
            told.is_cut = item.is_cut || cut.contains(&at);
            told.acts = item.acts;
            told.is_unnamed = says.name == Name::Lost;
            let answers = says.answers.as_ref().filter(|_| loose.contains(&at));
            told.unanswered = answers.map(|(name, _)| name.clone());
        }
    }
    Ok(with_refused(data, told))
}

/// `told`, what became of the annotations of `data`, and with them in their places those that
/// were none when it was read.
fn with_refused(data: &AnnotationData, told: Vec<ImportedAnnotation>) -> Vec<ImportedAnnotation> {
    let place = |at: usize| data.items.get(at).and_then(|item| item.index);
    let told = told.into_iter().zip(&data.items).map(|(told, item)| {
        let index = item.index.or_else(|| place(item.owner?));
        ((index, item.index.is_none()), told)
    });
    let refused = data.refused.iter().map(|refused| {
        let RefusedAnnotation {
            page,
            index,
            kind,
            why,
        } = refused;
        let outcome = ImportOutcome::Refused(*why);
        let told = ImportedAnnotation::new(Some(*index), *page, kind, outcome);
        ((Some(*index), false), told)
    });
    let mut all: Vec<_> = told.chain(refused).collect();
    crate::sort::by_key(&mut all, |(place, _)| *place);
    all.into_iter().map(|(_, told)| told).collect()
}

/// What becomes of an annotation of the file. A page is the first of the document's that is
/// that one, by its place among them.
#[derive(Clone, Copy, Debug)]
enum Goes {
    /// It is one more of this page.
    To(u32),
    /// It takes the place of the annotation that this page lists there.
    Over(u32, usize),
    /// It is that annotation, which stays as it is.
    Is(u32, usize),
    /// It is the window of one that this page has already, which stays as it is.
    WithOwner(u32),
    Refused(AnnotationRefusal),
}

impl Goes {
    /// Where one goes that `page` has at `known`, or nowhere yet.
    fn on(page: u32, known: Option<usize>, how: KnownAnnotations) -> Goes {
        match (known, how) {
            (None, _) => Goes::To(page),
            (Some(place), KnownAnnotations::Keep) => Goes::Is(page, place),
            (Some(place), KnownAnnotations::Replace) => Goes::Over(page, place),
        }
    }

    fn outcome(self) -> ImportOutcome {
        match self {
            Goes::To(_) => ImportOutcome::Added,
            Goes::Over(..) => ImportOutcome::Replaced,
            Goes::Is(..) | Goes::WithOwner(_) => ImportOutcome::Kept,
            Goes::Refused(why) => ImportOutcome::Refused(why),
        }
    }

    /// The page that has it now.
    fn onto(self) -> Option<u32> {
        match self {
            Goes::To(page) | Goes::Over(page, _) | Goes::Is(page, _) | Goes::WithOwner(page) => {
                Some(page)
            }
            Goes::Refused(_) => None,
        }
    }

    /// The page that has it now, where it is an annotation there that another can name.
    fn page(self) -> Option<u32> {
        self.onto().filter(|_| !matches!(self, Goes::WithOwner(_)))
    }

    /// The page that it is written for.
    fn written(self) -> Option<u32> {
        match self {
            Goes::To(page) | Goes::Over(page, _) => Some(page),
            _ => None,
        }
    }
}

/// What becomes of the annotations of a file, and what is known of the pages that they are for.
struct Plan {
    goes: Vec<Goes>,
    pages: BTreeMap<u32, Page>,
}

/// A page of the document that annotations are for.
struct Page {
    /// What those that it lists are called.
    has: Names,
    /// What those are called that are for it, by their places in the file.
    gets: Names,
    /// Where it lists the windows of those whose place others take.
    windows: BTreeSet<usize>,
}

impl Page {
    /// The page that lists `own` and gets those at `places` of `entries`, what a file lists, each
    /// list with what it is read from. Beside it is where the page has each of them already, or
    /// `None` for one that it has not; a window is not among them, and goes with what it is of.
    fn of(
        (doc, own): (&dyn Resolve, &[Object]),
        (file, entries): (&dyn Resolve, &[Object]),
        places: &[usize],
        budget: &mut Copies,
    ) -> (Page, BTreeMap<usize, Option<usize>>) {
        let has = Names::of(doc, own, 0..own.len(), |_, _, _| true, budget);
        let is_one = |place: usize, said: &Dict, budget: &mut Copies| {
            let own = own.get(place).map(|own| Looked::at(doc, own));
            let own = own.as_ref().and_then(|own| own.as_dict());
            own.is_some_and(|own| is_same((doc, own), (file, said), budget))
        };
        // The name of one that has none says what it said when that was made, and what it says now
        // comes before that: it may have been put here since.
        let is_its = |name: &str, said: &Dict, budget: &mut Copies| {
            let place = has.place(name);
            let is_own = place.is_some_and(|place| !has.is_made(place));
            if !is_own && is_outdated(file, said, name, budget) {
                return false;
            }
            match place {
                Some(place) => is_one(place, said, budget),
                None => has.other(name).is_none(),
            }
        };
        let gets = Names::of(file, entries, places.iter().copied(), is_its, budget);
        let known = places.iter().filter_map(|at| Some((*at, gets.at(*at)?)));
        let known = known.map(|(at, name)| (at, has.place(name)));
        let mut known: BTreeMap<usize, Option<usize>> = known.collect();

        let mut taken: HashSet<usize> = known.values().flatten().copied().collect();
        for (at, known) in &mut known {
            if known.is_some() || !gets.is_made(*at) {
                continue;
            }
            let said = entries.get(*at).map(|entry| file.resolve(entry));
            let was = said
                .as_ref()
                .and_then(|said| said.as_dict())
                .and_then(|said| {
                    let name = own_name(file, said, budget)?;
                    let place = parted(&name).and_then(|_| has.place(&name))?;
                    let is_it = has.is_made(place) && is_one(place, said, budget);
                    is_it.then_some(place)
                });
            *known = was.filter(|place| taken.insert(*place));
        }
        let windows = BTreeSet::new();
        (Page { has, gets, windows }, known)
    }

    /// Whether an annotation that it has or gets is called `name`.
    fn is_called(&self, name: &str) -> bool {
        self.has.place(name).is_some() || self.gets.place(name).is_some()
    }

    /// Whether the window at `at` of the file, whose name is `name`, is the only one that has
    /// that once those are gone whose place others take.
    fn is_free(&self, name: &str, at: usize) -> bool {
        let other = self.has.other(name);
        !self.is_called(name)
            && self.gets.other(name) == Some(at)
            && other.is_none_or(|place| self.windows.contains(&place))
    }
}

impl Plan {
    /// What becomes of the annotations of `data` in the document that `editor` has.
    fn of(
        editor: &DocumentEditor,
        data: &AnnotationData,
        how: &AnnotationImport,
        budget: &mut Copies,
    ) -> Plan {
        let references = editor.page_refs();
        let mut first: HashMap<u32, u32> = HashMap::new();
        for (page, reference) in (0..=u32::MAX).zip(&references) {
            first.entry(reference.num).or_insert(page);
        }
        let mut on: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
        let mut goes = Vec::with_capacity(data.items.len());
        for (at, item) in data.items.iter().enumerate() {
            let onto = how.onto(item.page);
            goes.push(Goes::Refused(match onto {
                None => AnnotationRefusal::Nowhere,
                Some(_) => AnnotationRefusal::NoSuchPage,
            }));
            let onto = onto.and_then(|onto| references.get(onto as usize));
            if let Some(onto) = onto.and_then(|onto| first.get(&onto.num)) {
                on.entry(*onto).or_default().push(at);
            }
        }
        let entries = data.items.iter().map(|item| Object::Ref(item.own));
        let entries: Vec<Object> = entries.collect();

        let mut plan = Plan {
            goes,
            pages: BTreeMap::new(),
        };
        for (page, places) in on {
            let Some(reference) = references.get(page as usize) else {
                continue;
            };
            let list = Annots::of(editor, *reference);
            let here = (editor as &dyn Resolve, list.entries());
            let (here, known) = Page::of(here, (&*data.file, &entries), &places, budget);
            for (at, known) in known {
                if let Some(goes) = plan.goes.get_mut(at) {
                    *goes = Goes::on(page, known, how.known);
                }
            }
            plan.pages.insert(page, here);
        }
        plan.take_windows(editor, data, &references);
        plan
    }

    /// Has each window go with what it is of, and into the place of the one that this had, where
    /// it takes the place of another.
    fn take_windows(
        &mut self,
        editor: &DocumentEditor,
        data: &AnnotationData,
        references: &[ObjRef],
    ) {
        let mut over: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
        for goes in &self.goes {
            if let Goes::Over(page, place) = goes {
                over.entry(*page).or_default().push(*place);
            }
        }
        let mut theirs: HashMap<(u32, usize), usize> = HashMap::new();
        for (page, places) in over {
            let reference = references.get(page as usize);
            if let (Some(reference), Some(here)) = (reference, self.pages.get_mut(&page)) {
                for (window, owner) in windows_of(editor, *reference, &places) {
                    here.windows.insert(window);
                    theirs.entry((page, owner)).or_insert(window);
                }
            }
        }
        for (at, item) in data.items.iter().enumerate() {
            let owner = item.owner.and_then(|owner| self.goes.get(owner).copied());
            if let (Some(owner), Some(goes)) = (owner, self.goes.get_mut(at)) {
                *goes = match owner {
                    Goes::To(page) => Goes::To(page),
                    Goes::Over(page, place) => match theirs.remove(&(page, place)) {
                        Some(window) => Goes::Over(page, window),
                        None => Goes::To(page),
                    },
                    Goes::Is(page, _) | Goes::WithOwner(page) => Goes::WithOwner(page),
                    Goes::Refused(why) => Goes::Refused(why),
                };
            }
        }
    }

    /// Where pages list the windows of those whose place others take that none takes the place of.
    fn gone(&self) -> BTreeMap<u32, Vec<usize>> {
        let over = self.goes.iter().filter_map(|goes| match goes {
            Goes::Over(page, place) => Some((*page, *place)),
            _ => None,
        });
        let over: HashSet<(u32, usize)> = over.collect();
        let pages = self.pages.iter().map(|(at, page)| {
            let gone = page.windows.iter().copied();
            let gone = gone.filter(|place| !over.contains(&(*at, *place)));
            (*at, gone.collect::<Vec<usize>>())
        });
        pages.filter(|(_, gone)| !gone.is_empty()).collect()
    }

    /// What each annotation of `data` says of itself that is another thing in the document: of
    /// those that the plan is of, the ones at `stays`.
    fn said(&self, data: &AnnotationData, stays: &[usize], budget: &mut Copies) -> Vec<Says> {
        let file: &dyn Resolve = &*data.file;
        let entries = data
            .items
            .iter()
            .map(|item| file.resolve(&Object::Ref(item.own)));
        let entries: Vec<Arc<Object>> = entries.collect();
        // By what name each may be answered, on its page of the file (Table 170).
        let mut named: HashMap<u32, HashMap<String, usize>> = HashMap::new();
        let mut names = Vec::with_capacity(entries.len());
        for (at, (item, entry)) in data.items.iter().zip(&entries).enumerate() {
            let name = entry
                .as_dict()
                .and_then(|dict| own_name(file, dict, budget));
            if let Some(name) = name.as_ref().filter(|_| item.owner.is_none()) {
                let named = named.entry(item.page).or_default();
                named.entry(name.clone()).or_insert(at);
            }
            names.push(name);
        }
        let says = data.items.iter().zip(&entries).zip(names).zip(stays);
        let says = says.map(|(((item, entry), name), at)| {
            let page = self.goes.get(*at).copied().and_then(Goes::written);
            let here = page.and_then(|page| self.pages.get(&page));
            let Some((here, dict)) = here.zip(entry.as_dict()) else {
                return Says::default();
            };
            let name = match name {
                None => Name::Said,
                Some(name) if item.owner.is_some() => match here.is_free(&name, *at) {
                    true => Name::Said,
                    false => Name::Lost,
                },
                Some(name) => {
                    let is_there = |name: &str| here.is_called(name);
                    let is_other = here.gets.is_made(*at);
                    match is_made_for(file, dict, &name, is_there, budget) {
                        true => Name::Made,
                        false if is_other && parted(&name).is_some() => Name::Made,
                        false if is_other => Name::Lost,
                        false => Name::Said,
                    }
                }
            };
            let answers = budget.text(file, dict, b"IRT").map(|name| {
                let of_file = named.get(&item.page).and_then(|named| named.get(&name));
                let to = match of_file {
                    Some(at) => Some(Answered::Item(*at)),
                    None => here.has.place(&name).map(Answered::Listed),
                };
                (name, to)
            });
            Says { name, answers }
        });
        says.collect()
    }
}

/// Where `page` lists the windows of the annotations that it lists at `places`, each with the place
/// of the one that it is of. The parent that a window names has it, and else whichever names it.
/// One that is listed twice is in the first place.
fn windows_of(doc: &dyn Resolve, page: ObjRef, places: &[usize]) -> Vec<(usize, usize)> {
    let list = Annots::of(doc, page);
    let entries = list.entries();
    let [parent, popup] = [&b"Parent"[..], b"Popup"].map(|key| doc.intern(key));
    let named = |entry: &Object, key| {
        let object = Looked::at(doc, entry);
        let own = doc.object_named(object.as_dict()?.get(key)?)?;
        doc.get(own).ok()?.as_dict()?;
        Some(own.num)
    };
    let number = |entry: &Object| Some(doc.object_named(entry)?.num);
    let mut owners: HashMap<u32, usize> = HashMap::new();
    let mut named_by: HashMap<u32, usize> = HashMap::new();
    for (place, entry) in places
        .iter()
        .filter_map(|at| Some((*at, entries.get(*at)?)))
    {
        if let Some(own) = number(entry) {
            owners.entry(own).or_insert(place);
        }
        if let Some(window) = named(entry, popup) {
            named_by.entry(window).or_insert(place);
        }
    }
    let owner = |entry: &Object| match named(entry, parent) {
        Some(owner) => owners.get(&owner).copied(),
        None => named_by.get(&number(entry)?).copied(),
    };
    let is_window = |entry: &Object| {
        let annotation = Looked::at(doc, entry);
        let kind = annotation.as_dict().map(|dict| kind_of(doc, dict));
        kind == Some(AnnotationKind::Popup)
    };
    let mut seen = HashSet::new();
    let windows = entries.iter().enumerate().filter_map(|(place, entry)| {
        let owner = owner(entry).filter(|_| is_window(entry))?;
        let is_new = number(entry).is_none_or(|own| seen.insert(own));
        is_new.then_some((place, owner))
    });
    windows.collect()
}

/// What an annotation of the file says of itself that is another thing in a document.
#[derive(Default)]
struct Says {
    name: Name,
    /// The name of what it answers, and which annotation that is.
    answers: Option<(String, Option<Answered>)>,
}

/// What becomes of the name of an annotation.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Name {
    /// It says it, or has none.
    #[default]
    Said,
    /// It was made for it, so that the file could say which it is.
    Made,
    /// Something else on its page has it.
    Lost,
}

/// An annotation that is answered.
#[derive(Clone, Copy)]
enum Answered {
    /// One of the file, by its place there.
    Item(usize),
    /// The one that the page lists there.
    Listed(usize),
}

/// The layers of `data` that the document has too, each with that.
fn layers_of_both(
    editor: &DocumentEditor,
    data: &AnnotationData,
    budget: &mut Copies,
) -> Result<Vec<(ObjRef, ObjRef)>, FormDataError> {
    if data.layers.is_empty() {
        return Ok(Vec::new());
    }
    let file: &dyn Resolve = &*data.file;
    let of_file = data.layers.iter().filter_map(|layer| {
        let object = file.get(*layer).ok()?;
        let name = budget.text(file, object.as_dict()?, b"Name")?;
        (!name.is_empty()).then_some((name, *layer))
    });
    let of_file: Vec<(String, ObjRef)> = of_file.collect();
    let view = editor.view().map_err(FormDataError::Unreadable)?;
    Ok(layers::of_both(of_file, &view))
}

/// The document as it gets the annotations of a file.
struct Writer<'w> {
    editor: &'w mut DocumentEditor,
    data: &'w AnnotationData,
    how: &'w AnnotationImport,
    goes: &'w [Goes],
    says: &'w [Says],
    pages: Vec<ObjRef>,
    map: GraftMap,
    /// The annotation that each of the file is in the document.
    is: Vec<Option<ObjRef>>,
    /// Those that named what is not there.
    cut: HashSet<usize>,
    /// Those that say that they answer one, and do not.
    loose: HashSet<usize>,
}

impl<'w> Writer<'w> {
    fn new(
        editor: &'w mut DocumentEditor,
        (data, how): (&'w AnnotationData, &'w AnnotationImport),
        goes: &'w [Goes],
        says: &'w [Says],
        layers: Vec<(ObjRef, ObjRef)>,
    ) -> Writer<'w> {
        let mut map = GraftMap::new(Arc::clone(&data.file));
        for (layer, own) in layers {
            map.set(layer, own);
        }
        Writer {
            pages: editor.page_refs(),
            editor,
            data,
            how,
            goes,
            says,
            map,
            is: Vec::new(),
            cut: HashSet::new(),
            loose: HashSet::new(),
        }
    }

    /// Puts the annotations into the document, once those at `gone` of its pages are off them.
    fn write(&mut self, gone: &BTreeMap<u32, Vec<usize>>) {
        let answered = self.says.iter().filter_map(|says| says.answers.as_ref()?.1);
        let answered: HashSet<usize> = answered
            .filter_map(|answered| match answered {
                Answered::Item(at) => Some(at),
                Answered::Listed(_) => None,
            })
            .collect();
        let is_any = self.goes.iter().any(|goes| goes.written().is_some());
        // Any of them may name any other.
        for (at, (item, goes)) in self.data.items.iter().zip(self.goes).enumerate() {
            let is_needed = is_any && (item.is_named || answered.contains(&at));
            let is = match *goes {
                Goes::To(_) => Some(self.editor.allocate()),
                Goes::Over(page, place) => self.listed(page, place, true),
                Goes::Is(page, place) => self.listed(page, place, is_needed),
                Goes::WithOwner(_) | Goes::Refused(_) => None,
            };
            if let Some(is) = is {
                self.map.set(item.own, is);
            }
            self.is.push(is);
        }
        // While the places that the plan has are those of the lists.
        let answered: Vec<Option<ObjRef>> = (self.says.iter().zip(self.goes))
            .map(|(says, goes)| match says.answers.as_ref()?.1? {
                Answered::Item(at) => self.is.get(at).copied().flatten(),
                Answered::Listed(place) => self.listed(goes.written()?, place, true),
            })
            .collect();
        if !gone.is_empty() {
            self.editor.remove_annotations(gone);
        }
        for (at, answered) in answered.into_iter().enumerate() {
            self.put(at, answered);
        }
        self.lead_others();
        let mut added: BTreeMap<u32, Vec<ObjRef>> = BTreeMap::new();
        for (goes, is) in self.goes.iter().zip(&self.is) {
            if let (Goes::To(page), Some(is)) = (goes, is) {
                added.entry(*page).or_default().push(*is);
            }
        }
        for (page, added) in &added {
            self.editor.list_annotations(*page, added);
        }
        self.untie();
    }

    /// The annotation at `place` of the list of `page`: one that is held there in place too, which
    /// is made an object, where that `is_needed`.
    fn listed(&mut self, page: u32, place: usize, is_needed: bool) -> Option<ObjRef> {
        let list = Annots::of(&*self.editor, *self.pages.get(page as usize)?);
        let own = self.editor.object_named(list.entries().get(place)?);
        match own {
            None if is_needed => annotate::reference_of(self.editor, page, place),
            own => own,
        }
    }

    /// Writes the annotation at `at` of the file, which answers `answered`.
    fn put(&mut self, at: usize, answered: Option<ObjRef>) {
        let goes = self.goes.get(at).copied();
        let own = self.is.get(at).copied().flatten();
        let (Some(item), Some(says)) = (self.data.items.get(at), self.says.get(at)) else {
            return;
        };
        let Some((page, own)) = goes.and_then(Goes::written).zip(own) else {
            return;
        };
        let file = &*self.data.file;
        let object = file.resolve(&Object::Ref(item.own));
        let mut said = object.as_dict().cloned().unwrap_or_default();
        remove(&mut said, file.intern(b"Page"));
        remove(&mut said, file.intern(b"IRT"));
        if says.name != Name::Said {
            remove(&mut said, file.intern(b"NM"));
        }
        if says.answers.is_some() && answered.is_none() {
            remove(&mut said, file.intern(b"RT"));
            self.loose.insert(at);
        }
        let copy = self.editor.graft(&mut self.map, &Object::Dict(said));
        let Object::Dict(mut copy) = copy else {
            return;
        };
        if self.data.paged.contains_key(&item.own.num) {
            for value in copy.values_mut() {
                self.lead_within(value, at);
            }
        }
        if let Some(page) = self.pages.get(page as usize) {
            copy.insert(self.editor.intern(b"P"), Object::Ref(*page));
        }
        if let Some(answered) = answered {
            copy.insert(self.editor.intern(b"IRT"), Object::Ref(answered));
        }
        if matches!(goes, Some(Goes::Over(..))) {
            // Where it is in the structure tree is its place's, whatever is there.
            let key = self.editor.intern(b"StructParent");
            let was = self.editor.get(own);
            let was = was.as_ref().and_then(|was| was.as_dict()?.get(key));
            if let Some(place) = was {
                copy.insert(key, place.clone());
            }
        }
        self.editor.put_stated(own, Object::Dict(copy));
    }

    /// Has what was copied with the annotations, and leads to a page by its number, lead to that
    /// page of the document.
    fn lead_others(&mut self) {
        for (number, at) in &self.data.paged {
            let Some(copy) = self.map.copy_of(ObjRef::new(*number, 0)) else {
                continue;
            };
            match self.editor.get(copy) {
                Some(Object::Dict(mut dict)) => {
                    self.lead(&mut dict, *at);
                    self.editor.put_dict_stated(copy, dict);
                }
                Some(mut object) => {
                    self.lead_within(&mut object, *at);
                    self.editor.put_stated(copy, object);
                }
                None => {}
            }
        }
    }

    fn lead_within(&mut self, value: &mut Object, at: usize) {
        match value {
            Object::Array(items) => {
                for item in items {
                    self.lead_within(item, at);
                }
            }
            Object::Dict(dict) => self.lead(dict, at),
            _ => {}
        }
    }

    /// [`Writer::lead_others`] of `dict`, which the annotation at `at` of the file reaches.
    fn lead(&mut self, dict: &mut Dict, at: usize) {
        let [action, place] = [&b"S"[..], b"D"].map(|key| self.editor.intern(key));
        let doc: &dyn Resolve = &*self.editor;
        let is_one = Looked::key(doc, dict, action).as_name() == Some(doc.intern(b"GoTo"));
        let led = is_one.then(|| {
            let to = Looked::key(doc, dict, place);
            let (page, rest) = to.as_array()?.split_first()?;
            let page = Looked::at(doc, page);
            page.as_number()?;
            let page = page_of(&page).and_then(|page| self.how.onto(page));
            let page = page.and_then(|page| self.pages.get(page as usize));
            Some(page.map(|page| led_to(doc, Object::Ref(*page), rest)))
        });
        match led.flatten() {
            Some(Some(to)) => {
                dict.insert(place, to);
            }
            Some(None) => {
                remove(dict, place);
                self.cut.insert(at);
            }
            None => {}
        }
        for value in dict.values_mut() {
            self.lead_within(value, at);
        }
    }

    /// Has those that say that they answer another, and do not on their page as it is now, say so
    /// no more: what is not a comment, or answers what is none, and of those that answer each
    /// other in a ring the first that the file has.
    fn untie(&mut self) {
        let mut on: BTreeMap<u32, HashMap<u32, usize>> = BTreeMap::new();
        for (at, (says, goes)) in self.says.iter().zip(self.goes).enumerate() {
            let is = self.is.get(at).copied().flatten();
            if says.answers.is_none() || self.loose.contains(&at) {
                continue;
            }
            if let Some((page, is)) = goes.written().zip(is) {
                on.entry(page).or_default().insert(is.num, at);
            }
        }
        let [irt, rt] = [&b"IRT"[..], b"RT"].map(|key| self.editor.intern(key));
        for (page, tied) in on {
            let Some(reference) = self.pages.get(page as usize) else {
                continue;
            };
            let loose = untied(&*self.editor, *reference, &tied);
            for at in loose {
                self.loose.insert(at);
                let own = self.is.get(at).copied().flatten();
                let own = own.and_then(|own| Some((own, self.editor.get(own)?)));
                if let Some((own, Object::Dict(mut dict))) = own {
                    remove(&mut dict, irt);
                    remove(&mut dict, rt);
                    self.editor.put_stated(own, Object::Dict(dict));
                }
            }
        }
    }
}

/// Which of `tied`, annotations of `page` by their numbers, that each say that they answer
/// another, are not to say so: they do not, or an annotation that the page had no longer answers
/// what it did because of them.
fn untied(doc: &dyn Resolve, page: ObjRef, tied: &HashMap<u32, usize>) -> Vec<usize> {
    let list = Annots::of(doc, page);
    let entries = list.entries();
    let irt = doc.intern(b"IRT");
    let numbers: Vec<Option<u32>> = (entries.iter())
        .map(|entry| Some(doc.object_named(entry)?.num))
        .collect();
    let mut places: HashMap<u32, usize> = HashMap::new();
    for (place, number) in numbers.iter().enumerate() {
        if let Some(number) = number {
            places.entry(*number).or_insert(place);
        }
    }
    let answers = answers(doc, entries);
    let after = |place: usize| Some((*answers.get(place)?)?.to);
    let mut loose = Vec::new();
    for (place, (entry, number)) in entries.iter().zip(&numbers).enumerate() {
        if after(place).is_some() || number.is_none_or(|number| places.get(&number) != Some(&place))
        {
            continue;
        }
        if let Some(at) = number.and_then(|number| tied.get(&number)) {
            loose.push(*at);
            continue;
        }
        // One that a ring begins with. It is the page's own, and what closes it is not.
        let annotation = Looked::at(doc, entry);
        let is_comment = |dict: &&Dict| kind_of(doc, dict).is_markup();
        let to = annotation.as_dict().filter(is_comment);
        let to = to.and_then(|dict| doc.object_named(dict.get(irt)?));
        let mut next = to.and_then(|to| places.get(&to.num).copied());
        let mut closes = None;
        while let Some(at) = next.filter(|at| *at != place) {
            let number = numbers.get(at).copied().flatten();
            closes = closes.or_else(|| number.and_then(|number| tied.get(&number)));
            next = after(at);
        }
        if next.is_some() {
            loose.extend(closes);
        }
    }
    loose
}
