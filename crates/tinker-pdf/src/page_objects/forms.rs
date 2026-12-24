//! What is edited inside forms (`docs/design/page-objects.md`, "Inside a form"):
//! every stream an edit list changes rewritten, what a form draws before what
//! draws the form, and for each form the choice between its own object and a
//! copy.
//!
//! A form is one stream however many things draw it (8.10), so its own object is
//! written only where the placements the list changes are all that draws it.
//! Otherwise they draw a copy, which the resources of the stream that draws them
//! name anew, and whatever else draws the form draws it as it was.

use std::borrow::Cow;
use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;

use tinker_pdf_content::objects;
use tinker_pdf_content::splice::{splice, Replacement, MAX_REPLACED_BYTES};
use tinker_pdf_cos::write::write_object;
use tinker_pdf_cos::{Dict, Name, ObjRef, Object, Resolve, StreamData};

use super::carry::{Known, Stream};
use super::faces::MadeFont;
use super::gains::Gained;
use super::insert::{Drawing, Unit};
use super::layered;
use super::parameters::{Parameters, Taken};
use super::plan::{above, drawn_by, Placed, Plan, Plans, Wanted};
use super::read::{reference, Source};
use super::rewrite::{Inside, Rewrite};
use super::scope::{ReadScope, Resources, Scope};
use super::sequence::restate;
use super::write::{refused, stream_dict, Counted};
use super::{
    remove, state, text, EditError, Inserted, ObjectId, ObjectKind, PageObject, PageObjects,
};
use crate::drawers::Way;
use crate::redact::plain_stream_dict;
use crate::DocumentEditor;

/// What an edit list comes to, nothing of it written yet.
#[derive(Default)]
pub(super) struct Rewritten {
    /// How many new objects it names, the next ones the editor hands out.
    pub(super) named: u32,
    /// The fonts it shows text in that the document has not.
    pub(super) fonts: Vec<MadeFont>,
    /// What the fonts and the programs the document has gain.
    pub(super) gained: Gained,
    /// The forms, each after the ones it draws.
    pub(super) forms: Vec<NewForm>,
    /// What stands in place of what in the page's own content.
    pub(super) page: Vec<Replacement>,
    /// The page's resources, where the edits add to them.
    pub(super) resources: Option<Dict>,
    /// The forms drawn as copies then, by where they are.
    pub(super) copied: BTreeSet<Vec<usize>>,
    /// What the elements of the structure tree say of the text then, by the objects
    /// that have them.
    pub(super) elements: BTreeMap<ObjRef, Object>,
}

/// A form to be written: itself, or a copy of it.
pub(super) struct NewForm {
    pub(super) form: ObjRef,
    /// The object the copy is to be, one of the new ones.
    pub(super) copy: Option<ObjRef>,
    pub(super) stream: StreamData,
}

/// Works out what `plans` come to on `page`, in the document `editor` has;
/// `known` and `counted` are what is known of it already.
pub(super) fn rewritten(
    editor: &DocumentEditor,
    page: &PageObjects,
    plans: &Plans<'_>,
    known: &Known,
    counted: &mut Counted,
) -> Result<Rewritten, EditError> {
    let chains = chains(&page.source, plans, known)?;
    let mut work = Work {
        editor,
        page,
        plans,
        chains: &chains,
        known,
        resources: HashMap::new(),
        scopes: BTreeMap::new(),
        inside: BTreeMap::new(),
        forms: Vec::new(),
        copied: BTreeSet::new(),
        more: 0,
        placements: OnceCell::new(),
        anew: OnceCell::new(),
    };
    work.names_as_read()?;
    for (form, places) in order(page, &chains)? {
        work.form(form, &places, counted)?;
    }
    let (replaced, _) = work.rewrite(&[])?;
    let scope = work.scopes.remove(&[][..]);
    Ok(Rewritten {
        named: known.named(),
        fonts: known.faces.made(),
        gained: Gained::default(),
        forms: work.forms,
        page: replaced,
        resources: scope.and_then(|scope| scope.changed(editor)),
        copied: work.copied,
        elements: BTreeMap::new(),
    })
}

/// The streams an edit list changes something in and those that draw them, by
/// the place of the form each is the content of: each as the last of the ones
/// that draw it, the page's own content first.
type Chains<'s> = BTreeMap<Vec<usize>, Vec<Stream<'s>>>;

fn chains<'s>(
    source: &'s Source,
    plans: &Plans<'_>,
    known: &Known,
) -> Result<Chains<'s>, EditError> {
    let names = Rc::new(ReadScope::of_page(source, known.work()));
    let mut chains = Chains::new();
    chains.insert(Vec::new(), vec![Stream::of_page(source, names)]);
    for path in plans.keys() {
        for (at, place) in path.iter().enumerate() {
            let own = &path[..=at];
            if chains.contains_key(own) {
                continue;
            }
            let around = &chains[&path[..at]];
            let within = around.last().and_then(|around| {
                let form = around.read.objects.get(*place)?;
                // 8.2 has none drawn inside a path, and the first path of this
                // one would take what was meant for that.
                let alone = matches!(&form.kind, objects::ObjectKind::Form(form) if !form.in_path);
                alone.then(|| around.within(form, known)).flatten()
            });
            let mut streams = around.clone();
            streams.push(within.ok_or_else(|| entangled(own))?);
            chains.insert(own.to_vec(), streams);
        }
    }
    Ok(chains)
}

fn entangled(form: &[usize]) -> EditError {
    let object = ObjectId(form.to_vec());
    EditError::Entangled { object }
}

/// The form at `path`: its name where it is drawn, and its object.
pub(super) fn form_at<'p>(page: &'p PageObjects, path: &[usize]) -> Option<(&'p [u8], ObjRef)> {
    let (index, around) = path.split_last()?;
    match &drawn_by(page, around)?.get(*index)?.kind {
        ObjectKind::Form {
            name, reference, ..
        } => Some((name, (*reference)?)),
        _ => None,
    }
}

/// A form `chains` draw: where the page has it, and which of the others it
/// draws, or is drawn by.
#[derive(Default)]
struct Drawn<'c> {
    form: Option<ObjRef>,
    places: Vec<&'c [usize]>,
    draws: BTreeSet<u32>,
    by: BTreeSet<u32>,
}

/// Forms in an order, each with the places the page draws it at.
type Ordered<'c> = Vec<(ObjRef, Vec<&'c [usize]>)>;

/// The forms of `chains`, each after every one it draws: what a placement of it
/// comes to is not known before what those do.
///
/// # Errors
///
/// Where two draw each other, each in a placement of its own.
fn order<'c>(page: &PageObjects, chains: &'c Chains<'_>) -> Result<Ordered<'c>, EditError> {
    let mut forms: BTreeMap<u32, Drawn<'c>> = BTreeMap::new();
    for path in chains.keys().filter(|path| !path.is_empty()) {
        let (_, form) = form_at(page, path).ok_or_else(|| entangled(path))?;
        let drawn = forms.entry(form.num).or_default();
        drawn.form = Some(form);
        drawn.places.push(path);
        let around = form_at(page, &path[..path.len() - 1]);
        if let Some((_, around)) = around {
            drawn.by.insert(around.num);
            forms.entry(around.num).or_default().draws.insert(form.num);
        }
    }
    let ready = forms.iter().filter(|(_, form)| form.draws.is_empty());
    let mut ready: BTreeSet<u32> = ready.map(|(num, _)| *num).collect();
    let mut order = Vec::new();
    while let Some(num) = ready.pop_first() {
        let Some(Drawn {
            form: Some(form),
            places,
            by,
            ..
        }) = forms.remove(&num)
        else {
            continue;
        };
        for around in by {
            if let Some(around_it) = forms.get_mut(&around) {
                around_it.draws.remove(&num);
                if around_it.draws.is_empty() {
                    ready.insert(around);
                }
            }
        }
        order.push((form, places));
    }
    match forms.values().find_map(|form| form.places.first()) {
        Some(place) => Err(entangled(place)),
        None => Ok(order),
    }
}

/// An edit list being worked out, a stream at a time.
struct Work<'w> {
    editor: &'w DocumentEditor,
    page: &'w PageObjects,
    plans: &'w Plans<'w>,
    chains: &'w Chains<'w>,
    known: &'w Known,
    /// The resources of each form that brings its own, by its stream, and those
    /// of the page by none, as the editor has them.
    resources: HashMap<Option<u32>, Rc<Resources>>,
    /// The same as the list adds to them, by the place of what brings them.
    scopes: BTreeMap<&'w [usize], Scope>,
    /// What the edits inside each form come to for the stream that draws it, by
    /// that stream's place and the form's own in it.
    inside: BTreeMap<&'w [usize], BTreeMap<usize, Inside>>,
    forms: Vec<NewForm>,
    /// The forms a copy is drawn for, by where they are.
    copied: BTreeSet<Vec<usize>>,
    /// How many bytes are written for the forms that come to more than one
    /// thing, past the first.
    more: usize,
    placements: OnceCell<Placements>,
    anew: OnceCell<Anew>,
}

impl<'w> Work<'w> {
    /// The place of the stream whose resources the names of the one at `path`
    /// are looked up in: its own, or of one that brings none those of whatever
    /// runs it (8.10.1).
    fn owner<'p>(&self, path: &'p [usize]) -> &'p [usize] {
        let streams = self.chains.get(path).map_or(&[][..], Vec::as_slice);
        let brings = |at: &usize| !Rc::ptr_eq(&streams[*at].names, &streams[*at - 1].names);
        let at = (1..streams.len()).rev().find(brings);
        &path[..at.unwrap_or(0)]
    }

    /// The resources the stream at `path` brings, as the editor has them.
    fn resources(&mut self, path: &[usize]) -> Rc<Resources> {
        let (editor, page) = (self.editor, self.page);
        let form = form_at(page, path).map(|(_, form)| form);
        let of = self.resources.entry(form.map(|form| form.num));
        let of = of.or_insert_with(|| {
            let dict = match form {
                Some(form) => {
                    let dict = stream_dict(editor, form);
                    let own = Resolve::resolve_key(editor, &dict, Name::RESOURCES);
                    own.as_dict().cloned()
                }
                None => editor.page_resources(page.source.page.reference),
            };
            Rc::new(Resources::new(dict.unwrap_or_default()))
        });
        Rc::clone(of)
    }

    /// The same, with what the list adds to them.
    fn scope(&mut self, path: &'w [usize]) -> &mut Scope {
        let resources = self.resources(path);
        let scope = self.scopes.entry(path);
        scope.or_insert_with(|| Scope::new(resources))
    }

    /// Refuses a list that changes something in a form which the resources of
    /// what draws it name no more: another is drawn there than was read.
    fn names_as_read(&mut self) -> Result<(), EditError> {
        let chains = self.chains;
        for path in chains.keys() {
            let Some((name, form)) = form_at(self.page, path) else {
                continue;
            };
            let around = self.owner(&path[..path.len() - 1]);
            let resources = self.resources(around);
            let named = resources.named(self.editor, b"XObject", name);
            let named = named.and_then(|named| named.as_objref());
            if named.is_none_or(|named| named.num != form.num) {
                return Err(EditError::Stale);
            }
        }
        Ok(())
    }

    /// What stands in place of what in the stream at `path`, all that the list
    /// asks of it and what the forms it draws have come to; and what is drawn
    /// into it by the state it is run in.
    fn rewrite(&mut self, path: &'w [usize]) -> Result<(Vec<Replacement>, Parameters), EditError> {
        let (editor, known) = (self.editor, self.known);
        let streams = self.chains.get(path).map(Vec::as_slice);
        let objects = drawn_by(self.page, path).unwrap_or_default();
        let above = above(self.page, self.plans, path);
        let rewrite = Rewrite::new(streams.unwrap_or_default(), objects, path, above, known);
        let Some(mut rewrite) = rewrite else {
            return Ok(Default::default());
        };
        rewrite.inside = self.inside.remove(path).unwrap_or_default();
        for inside in rewrite.inside.values() {
            rewrite.relied = rewrite.relied | inside.relied;
        }
        let nothing = Plan::default();
        let plan = self.plans.get(path).unwrap_or(&nothing);
        let scope = self.scope(self.owner(path));
        for (&index, wanted) in &plan.objects {
            let Wanted { change, words, .. } = wanted;
            if !wanted.removed {
                state::holds(&rewrite, index, change, editor, scope)?;
                if let Some(layer) = change.layer {
                    layered::put(&mut rewrite, index, layer, editor, scope);
                }
            }
            if wanted.removed || wanted.moved.is_some() {
                remove::remove(&mut rewrite, index)?;
                continue;
            }
            let is_layered = rewrite.is_layered(index);
            let inside = rewrite.inside.get(&index);
            let is_copied = inside.is_some_and(|inside| inside.name.is_some());
            if change.sets_nothing() && words.is_empty() && !is_layered && !is_copied {
                continue;
            }
            let run = match rewrite.read.objects.get(index).map(|object| &object.kind) {
                Some(objects::ObjectKind::Text(run)) => text::Run::of(&rewrite, index, run),
                _ => None,
            };
            match run {
                Some(run) => text::change(&mut rewrite, &run, change, words, editor, scope)?,
                None => state::change(&mut rewrite, index, change, editor, scope)?,
            }
        }
        for (&sequence, &last) in &plan.dissolved {
            rewrite.unbracket(sequence, last)?;
        }
        for (&sequence, stated) in &plan.stated {
            restate(&mut rewrite, sequence, stated, editor, scope)?;
        }
        // A form the list asks nothing else of is drawn where it was.
        let stays = rewrite.inside.iter().filter_map(|(index, inside)| {
            let named = inside.name.is_some() && !plan.objects.contains_key(index);
            named.then_some(*index)
        });
        for index in stays.collect::<Vec<usize>>() {
            let spans = rewrite.read.objects.get(index).map(objects::Object::spans);
            for span in spans.unwrap_or_default() {
                let with = rewrite.draws(index, &span).into_owned();
                rewrite.replace(index, span, with)?;
            }
        }
        if !plan.gaps.is_empty() {
            let wanted = |index: usize| plan.objects.get(&index);
            let gone = |index: usize| wanted(index).is_some_and(|wanted| wanted.removed);
            let drawing = Drawing::new(&rewrite, gone);
            for (&index, units) in &plan.gaps {
                let units = units.iter().map(|placed| match *placed {
                    Placed::Moved { object, .. } => {
                        let Wanted { change, words, .. } = &plan.objects[&object];
                        Unit::Moved(object, change, words)
                    }
                    Placed::Inserted(Inserted::Object(copy)) => Unit::Copy(copy),
                    Placed::Inserted(Inserted::Operators(operators)) => Unit::Operators(operators),
                });
                let units: Vec<Unit<'_>> = units.collect();
                drawing.draw(&mut rewrite, index, &units, editor, scope)?;
            }
        }
        let relied = rewrite.relied;
        Ok((rewrite.finish()?, relied))
    }

    /// Rewrites `form` for each of `places`, where the list changes something in
    /// it or in what it draws: those that come to the same are one stream.
    fn form(
        &mut self,
        form: ObjRef,
        places: &[&'w [usize]],
        counted: &mut Counted,
    ) -> Result<(), EditError> {
        let editor = self.editor;
        let dict = plain_stream_dict(editor, &stream_dict(editor, form));
        let mut outcomes: Vec<Outcome<'w>> = Vec::new();
        let mut alike: HashMap<(Vec<Replacement>, Vec<u8>), usize> = HashMap::new();
        let mut is_first = true;
        for &place in places {
            let (replaced, relied) = self.rewrite(place)?;
            if let Some((index, around)) = place.split_last() {
                let inside = self.inside.entry(around).or_default();
                inside.entry(*index).or_default().relied = relied;
            }
            // Nothing drawn after this looks a name up in its resources.
            let scope = self.scopes.remove(place);
            let added = scope.as_ref().map(Scope::what_is_added);
            let key = (replaced, added.unwrap_or_default());
            let outcome = match alike.get(&key) {
                Some(outcome) => *outcome,
                None => {
                    let stream = self.chains.get(place).and_then(|streams| streams.last());
                    let bytes = stream.map(|stream| &**stream.bytes).unwrap_or_default();
                    let resources = scope.and_then(|scope| scope.changed(editor));
                    let data = match splice(bytes, &key.0).map_err(refused)? {
                        Cow::Owned(data) => Some(data),
                        Cow::Borrowed(_) => resources.is_some().then(|| bytes.to_vec()),
                    };
                    let stream = data.map(|data| {
                        let mut dict = dict.clone();
                        if let Some(resources) = resources {
                            // Direct, and this form's alone: the dictionary it
                            // stands for may be shared.
                            dict.insert(Name::RESOURCES, Object::Dict(resources));
                        }
                        StreamData { dict, data }
                    });
                    if let Some(stream) = &stream {
                        if !std::mem::take(&mut is_first) {
                            self.copies_more(stream)?;
                        }
                    }
                    outcomes.push(Outcome {
                        stream,
                        places: Vec::new(),
                    });
                    alike.insert(key, outcomes.len() - 1);
                    outcomes.len() - 1
                }
            };
            outcomes[outcome].places.push(place);
        }
        outcomes.retain(|outcome| outcome.stream.is_some());
        let changed = outcomes.iter().map(|outcome| outcome.places.len()).sum();
        let mut own = changed > 0 && self.is_all(form, changed, counted);
        for outcome in outcomes {
            // The first takes the form's own object, which nothing else draws.
            let copy = match std::mem::take(&mut own) {
                true => None,
                false => Some(self.known.next_object()),
            };
            for place in outcome.places {
                if let Some(copy) = copy {
                    self.rename(place, form, copy)?;
                    self.copied.insert(place.to_vec());
                }
            }
            let stream = outcome.stream.into_iter();
            let written = stream.map(|stream| NewForm { form, copy, stream });
            self.forms.extend(written);
        }
        Ok(())
    }

    /// Counts what is written for `another` thing one form comes to, and refuses
    /// more than one splice may write: a form drawn often is as long each time,
    /// and a page draws it in a dozen bytes.
    fn copies_more(&mut self, another: &StreamData) -> Result<(), EditError> {
        let mut dict = Vec::new();
        let names = self.editor.document().names_table();
        write_object(&mut dict, &Object::Dict(another.dict.clone()), names);
        self.more += another.data.len() + dict.len();
        match self.more > MAX_REPLACED_BYTES {
            true => Err(EditError::TooLarge { bytes: self.more }),
            false => Ok(()),
        }
    }

    /// Has the `Do` at `place` draw `copy` and not `form`, which it is of.
    fn rename(&mut self, place: &'w [usize], form: ObjRef, copy: ObjRef) -> Result<(), EditError> {
        let drawn = drawn_by(self.page, place).unwrap_or_default();
        // 8.10.1 has no form draw itself, and one that does was passed over
        // there; inside a copy it would be another form, and drawn.
        if draws_again(drawn, form) {
            return Err(entangled(place));
        }
        let (Some((index, around)), Some((name, _))) =
            (place.split_last(), form_at(self.page, place))
        else {
            return Err(entangled(place));
        };
        let editor = self.editor;
        let scope = self.scope(self.owner(around));
        let name = scope.bind(editor, b"XObject", name, Object::Ref(copy));
        let inside = self.inside.entry(around).or_default();
        inside.entry(*index).or_default().name = Some(name);
        Ok(())
    }

    /// Whether the `changed` placements of `form` that the list changes are all
    /// that draws it, on the page or elsewhere in the document.
    fn is_all(&self, form: ObjRef, changed: usize, counted: &mut Counted) -> bool {
        let editor = self.editor;
        let placements = &self.placements;
        let placements = placements.get_or_init(|| Placements::of(self.page, self.plans));
        if placements.more || placements.times.get(&form.num) != Some(&changed) {
            return false;
        }
        // What is inserted is drawn as it was read.
        let anew = self.anew.get_or_init(|| Anew::of(self));
        if anew.more || anew.runs.contains(&form.num) {
            return false;
        }
        // One stream may be both a form and a page's content.
        if counted.named(editor).contains_key(&form.num) {
            return false;
        }
        let page = self.page.source.page.reference;
        let own = |way: Way| way == Way::Invoked;
        counted.drawers(editor).elsewhere(form, page, own) == Some(false)
    }
}

/// What one or more placements of a form come to.
struct Outcome<'w> {
    /// The form as they draw it; `None` where nothing of it changes.
    stream: Option<StreamData>,
    places: Vec<&'w [usize]>,
}

/// Whether `form` is drawn among `objects`, at any remove, and was passed over
/// there.
fn draws_again(objects: &[PageObject], form: ObjRef) -> bool {
    objects.iter().any(|object| match &object.kind {
        ObjectKind::Form {
            reference,
            passed_over: true,
            ..
        } => reference.is_some_and(|reference| reference.num == form.num),
        ObjectKind::Form { children, .. } => draws_again(children, form),
        _ => false,
    })
}

/// How often the page draws each form once the list is applied, by its stream.
struct Placements {
    times: HashMap<u32, usize>,
    /// Whether it may draw forms that are not among its objects.
    more: bool,
}

impl Placements {
    fn of(page: &PageObjects, plans: &Plans<'_>) -> Placements {
        let mut placements = Placements {
            times: HashMap::new(),
            more: page.kept() < page.drawn(),
        };
        placements.count(page.objects(), &mut Vec::new(), &mut Vec::new(), plans);
        placements
    }

    /// Counts the forms among `objects`, which the form at `path` draws and is
    /// drawn inside `around`, itself among them.
    fn count(
        &mut self,
        objects: &[PageObject],
        path: &mut Vec<usize>,
        around: &mut Vec<u32>,
        plans: &Plans<'_>,
    ) {
        for (index, object) in objects.iter().enumerate() {
            let ObjectKind::Form {
                reference,
                children,
                passed_over,
                ..
            } = &object.kind
            else {
                continue;
            };
            let wanted = plans.get(path.as_slice());
            let wanted = wanted.and_then(|plan| plan.objects.get(&index));
            if wanted.is_some_and(|wanted| wanted.removed) {
                continue;
            }
            let num = reference.map(|reference| reference.num);
            // One that draws itself is drawn there by no reader; one passed over
            // for its depth or its work may be, and what it draws with it.
            let Some(num) = num.filter(|_| !passed_over) else {
                self.more |= num.is_none_or(|num| !around.contains(&num));
                continue;
            };
            *self.times.entry(num).or_insert(0) += 1;
            path.push(index);
            around.push(num);
            self.count(children, path, around, plans);
            path.pop();
            around.pop();
        }
    }
}

/// The streams that what the list inserts draws, by their object numbers.
#[derive(Default)]
struct Anew {
    runs: HashSet<u32>,
    /// Whether it may draw others.
    more: bool,
}

impl Anew {
    fn of(work: &Work<'_>) -> Anew {
        let mut anew = Anew::default();
        for (path, plan) in work.plans {
            let streams = work.chains.get(path);
            let (Some(page), Some(own)) = (
                streams.and_then(|streams| streams.first()),
                streams.and_then(|streams| streams.last()),
            ) else {
                continue;
            };
            for placed in plan.gaps.values().flatten() {
                match placed {
                    Placed::Moved { .. } => {}
                    Placed::Inserted(Inserted::Object(copy)) => {
                        for taken in copy.draws(page, work.known) {
                            anew.add(&taken);
                        }
                    }
                    // What is refused is refused where it is drawn.
                    Placed::Inserted(Inserted::Operators(content)) => {
                        if let Ok(written) = work.known.written(content, own) {
                            anew.add(&written.taken);
                        }
                    }
                }
            }
        }
        anew
    }

    fn add(&mut self, taken: &Taken) {
        let runs = taken.runs.iter().map(|stream| reference(*stream).num);
        self.runs.extend(runs);
        self.more |= taken.draws_more;
    }
}
