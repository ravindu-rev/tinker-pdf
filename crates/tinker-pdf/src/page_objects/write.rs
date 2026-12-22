//! Writing an edited page back. The edits are planned whole over what was
//! read, as replacements of spans of the page's content, and only then written:
//! each stream of `/Contents` whose bytes come out other than they were, and
//! nothing else.

use std::borrow::Cow;
use std::cell::{OnceCell, RefCell};
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;
use std::sync::{Arc, Mutex, PoisonError};

use tinker_pdf_content::objects::{self, ClipSource, StreamObjects, TextPlace, TextReads};
use tinker_pdf_content::splice::{self, splice, Replacement, SpliceError};
use tinker_pdf_content::{
    is_device_space, write_operation, FontSource, Matrix, Token, MAX_SAVED_STATES,
};
use tinker_pdf_cos::pages::Contents;
use tinker_pdf_cos::{Dict, Name, ObjRef, Object, Resolve, StreamData};

use super::codes::{Codes, Lacks};
use super::insert::{Drawing, Unit};
use super::read::{scope_of, Source};
use super::state::{self, Change};
use super::text::{self, Words};
use super::{
    remove, Applied, Edit, EditError, Inserted, ObjectColor, ObjectId, ObjectKind, PageObjects,
    ShownGlyph,
};
use crate::redact::plain_stream_dict;
use crate::resources::PageResources;
use crate::{BlendMode, DocumentEditor};

/// Applies `edits` to the page `page` was read from.
///
/// The whole list applies or none of it does: it is planned over what was read
/// before anything is written, so a refusal leaves the editor as it was. Each
/// edit names its object as the page was read, whatever comes before it in the
/// list.
///
/// **What is written is what changed.** The content is spliced, every byte no
/// edit replaces copied as it is, and of the streams `/Contents` names each one
/// whose bytes come out as they were is left alone: an incremental save carries
/// the others and nothing else. A stream another page draws too is copied for
/// this one, whose `/Contents` then names the copy. Edits that change nothing
/// write nothing, and leave an untouched editor untouched.
///
/// The page is read again to edit it again: `page` says what it was, and
/// applying to a page that has changed since is refused.
///
/// # Errors
///
/// [`EditError`], naming what is refused.
pub fn apply(
    editor: &mut DocumentEditor,
    page: &PageObjects,
    edits: &[Edit],
) -> Result<Applied, EditError> {
    let source = &*page.source;
    if !Arc::ptr_eq(&editor.shared_document(), &source.shared.document) {
        return Err(EditError::OtherDocument);
    }
    unchanged(editor, source)?;
    let resources = editor.page_resources(source.page.reference);
    let mut scope = Scope::new(resources.unwrap_or_default());
    let mut rewrite = Rewrite::new(&source.read.page, &source.content.bytes);
    let resources = ReadScope::new(source);
    let plan = plan(page, edits)?;
    for (&index, wanted) in &plan.objects {
        let Wanted { change, words, .. } = wanted;
        if !wanted.removed {
            holds(index, change, editor, &scope, &resources)?;
        }
        if wanted.removed || wanted.moved.is_some() {
            remove::remove(&mut rewrite, index)?;
            continue;
        }
        if change.is_empty() && words.is_empty() {
            continue;
        }
        match &source.read.page.objects[index].kind {
            objects::ObjectKind::Text(run) => {
                let run = text::Run {
                    index,
                    run,
                    object: &page.objects()[index],
                    resources: &resources,
                };
                text::change(&mut rewrite, &run, change, words, editor, &mut scope)?;
            }
            _ => state::change(&mut rewrite, index, change, editor, &mut scope)?,
        }
    }
    if !plan.gaps.is_empty() {
        let wanted = |index: usize| plan.objects.get(&index);
        let gone = |index: usize| wanted(index).is_some_and(|wanted| wanted.removed);
        let drawing = Drawing::new(page, &resources, gone);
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
            drawing.draw(&mut rewrite, index, &units, editor, &mut scope)?;
        }
    }
    write(editor, source, &rewrite.finish()?, &scope)
}

/// What an edit list asks, by the places in the stream it asks it of.
#[derive(Default)]
struct Plan<'e> {
    objects: BTreeMap<usize, Wanted>,
    /// What is drawn in the gap before each object, and in the one past the
    /// last, in the order asked.
    gaps: BTreeMap<usize, Vec<Placed<'e>>>,
}

/// What an edit list asks of one object.
#[derive(Clone, Debug, Default)]
struct Wanted {
    removed: bool,
    /// Which edit of the list moves it, the last that does.
    moved: Option<usize>,
    change: Change,
    words: Words,
}

/// Something drawn in a gap.
enum Placed<'e> {
    /// An object from elsewhere in the stream, by the edit that moves it.
    Moved {
        object: usize,
        by: usize,
    },
    Inserted(&'e Inserted),
}

/// The resources a stream was read with, built where an edit first asks them
/// something of a font or a colour space.
pub(super) struct ReadScope<'s> {
    source: &'s Source,
    built: OnceCell<Arc<PageResources>>,
    /// Each font text was asked of, by its name there.
    codes: RefCell<BTreeMap<Vec<u8>, Codes>>,
}

impl<'s> ReadScope<'s> {
    fn new(source: &'s Source) -> ReadScope<'s> {
        ReadScope {
            source,
            built: OnceCell::new(),
            codes: RefCell::default(),
        }
    }

    pub(super) fn get(&self) -> &PageResources {
        self.shared()
    }

    pub(super) fn shared(&self) -> &Arc<PageResources> {
        let Source { shared, page, .. } = self.source;
        self.built.get_or_init(|| scope_of(shared, page))
    }

    /// `text` as a string of the font `name`, as [`Codes::encoded`] writes one:
    /// a font is read backwards once, however many runs are shown in it.
    pub(super) fn encoded(
        &self,
        text: &str,
        own: &[ShownGlyph],
        seen: bool,
        name: &[u8],
    ) -> Result<Vec<u8>, Lacks> {
        let resources = self.get();
        let mut read = self.codes.borrow_mut();
        let codes = match read.entry(name.to_vec()) {
            Entry::Occupied(codes) => codes.into_mut(),
            Entry::Vacant(place) => {
                let first = text.chars().next().unwrap_or_default();
                let (font, _) = resources.named_font(name).ok_or(Lacks::Code(first))?;
                place.insert(Codes::of(font))
            }
        };
        codes.encoded(text, own, seen, name, resources)
    }
}

/// Refuses a change that names a colour space or a pattern the page's resources
/// do not hold, or gives a space another number of components than it has.
fn holds(
    index: usize,
    change: &Change,
    editor: &DocumentEditor,
    scope: &Scope,
    resources: &ReadScope<'_>,
) -> Result<(), EditError> {
    for color in [&change.fill, &change.stroke].into_iter().flatten() {
        let ObjectColor::In {
            space,
            components,
            pattern,
        } = color
        else {
            continue;
        };
        let object = || ObjectId::from(index);
        let missing = |name: &[u8]| EditError::NoSuchResource {
            object: object(),
            name: name.to_vec(),
        };
        if !is_device_space(space) && scope.named(editor, b"ColorSpace", space).is_none() {
            return Err(missing(space));
        }
        if let Some(pattern) = pattern {
            if scope.named(editor, b"Pattern", pattern).is_none() {
                return Err(missing(pattern));
            }
            continue;
        }
        let wants = FontSource::color_components(resources.get(), space);
        if wants.is_some_and(|wants| wants != components.len()) {
            return Err(EditError::BadColor { object: object() });
        }
    }
    Ok(())
}

/// The resources a stream's names resolve in, as the editor has them, with what
/// the edits planned so far add.
#[derive(Clone, Debug, Default)]
pub(super) struct Scope {
    resources: Dict,
    changed: bool,
}

impl Scope {
    fn new(resources: Dict) -> Scope {
        Scope {
            resources,
            changed: false,
        }
    }

    /// What `name` is in `category`; `None` where nothing is.
    pub(super) fn named(
        &self,
        editor: &DocumentEditor,
        category: &[u8],
        name: &[u8],
    ) -> Option<Object> {
        let table = Resolve::resolve_key(editor, &self.resources, editor.intern(category));
        table.as_dict()?.get(editor.intern(name)).cloned()
    }

    /// The name of the font `font`: one the resources have for it, or a new
    /// one.
    pub(super) fn font(&mut self, editor: &DocumentEditor, font: Object) -> Vec<u8> {
        let table = Resolve::resolve_key(editor, &self.resources, Name::FONT);
        let named = table
            .as_dict()
            .and_then(|table| table.iter().find(|(_, entry)| *entry == font))
            .and_then(|(name, _)| editor.document().name_bytes(*name));
        match named {
            Some(name) => name.to_vec(),
            None => self.register(editor, b"Font", b"F", font),
        }
    }

    /// A name for `object` in `category`: `name`, where it is the object's
    /// already or nothing's; another the object has; or a new one.
    pub(super) fn bind(
        &mut self,
        editor: &DocumentEditor,
        category: &[u8],
        name: &[u8],
        object: Object,
    ) -> Vec<u8> {
        let key = editor.intern(category);
        let table = Resolve::resolve_key(editor, &self.resources, key);
        let table = table.as_dict().cloned().unwrap_or_default();
        match table.get(editor.intern(name)) {
            Some(bound) if *bound == object => return name.to_vec(),
            Some(_) => {}
            None => {
                let mut table = table;
                table.insert(editor.intern(name), object);
                self.resources.insert(key, Object::Dict(table));
                self.changed = true;
                return name.to_vec();
            }
        }
        let bound = table.iter().find(|(_, entry)| *entry == object);
        let bound = bound.and_then(|(name, _)| editor.document().name_bytes(*name));
        if let Some(bound) = bound {
            return bound.to_vec();
        }
        let digits = name.iter().rev().take_while(|byte| byte.is_ascii_digit());
        let prefix = &name[..name.len() - digits.count()];
        self.register(editor, category, prefix, object)
    }

    /// Names `object` in `category` under a new name beginning with `prefix`.
    fn register(
        &mut self,
        editor: &DocumentEditor,
        category: &[u8],
        prefix: &[u8],
        object: Object,
    ) -> Vec<u8> {
        self.changed = true;
        editor
            .name_resource(&mut self.resources, category, prefix, object)
            .unwrap_or_default()
    }

    /// The name of a graphics state that sets the blend mode to `mode` and
    /// nothing else: one the resources have, or a new one's.
    pub(super) fn blend(&mut self, editor: &DocumentEditor, mode: BlendMode) -> Vec<u8> {
        let mut state = Dict::new();
        let mode = Object::Name(editor.intern(mode.pdf_name()));
        state.insert(editor.intern(b"BM"), mode);
        self.state(editor, state)
    }

    /// The name of a graphics state that sets what `wanted` does and nothing
    /// else: one the resources have, or a new one's.
    pub(super) fn state(&mut self, editor: &DocumentEditor, wanted: Dict) -> Vec<u8> {
        let table = Resolve::resolve_key(editor, &self.resources, editor.intern(b"ExtGState"));
        let is_it = |key: Name, value: &Object| {
            let wanted = wanted.get(key);
            wanted.is_some_and(|wanted| {
                *value == *wanted || {
                    let [value, wanted] = [value, wanted].map(|v| Resolve::resolve(editor, v));
                    let numbers = value.as_number().zip(wanted.as_number());
                    value == wanted || numbers.is_some_and(|(value, wanted)| value == wanted)
                }
            })
        };
        let sets_it = |entry: &Object| {
            let state = Resolve::resolve(editor, entry);
            state.as_dict().is_some_and(|state| {
                let sets = || state.iter().filter(|(key, _)| *key != Name::TYPE);
                sets().count() == wanted.len() && sets().all(|(key, value)| is_it(*key, value))
            })
        };
        let found = table
            .as_dict()
            .and_then(|table| table.iter().find(|(_, entry)| sets_it(entry)))
            .and_then(|(name, _)| editor.document().name_bytes(*name));
        if let Some(name) = found {
            return name.to_vec();
        }
        let mut state = Dict::new();
        state.insert(Name::TYPE, Object::Name(editor.intern(b"ExtGState")));
        for (key, value) in wanted.iter() {
            state.insert(*key, value.clone());
        }
        self.register(editor, b"ExtGState", b"GS", Object::Dict(state))
    }
}

/// What `edits` ask of each object of the page's own content, by its place, less
/// what each already is, and of the gaps between them. Of two edits that set one
/// thing the later wins.
fn plan<'e>(page: &PageObjects, edits: &'e [Edit]) -> Result<Plan<'e>, EditError> {
    let Plan {
        objects: mut wanted,
        mut gaps,
    } = Plan::default();
    // The gap an edit names by the object after it, or by the place past the
    // last.
    let gap = |before: &ObjectId| match *before.path() {
        [index] if index <= page.objects().len() => Ok(index),
        [_, _, ..]
            if before
                .parent()
                .is_some_and(|form| page.object(&form).is_some()) =>
        {
            Err(EditError::InsideForm {
                object: before.clone(),
            })
        }
        _ => Err(EditError::NoSuchObject {
            object: before.clone(),
        }),
    };
    for (by, edit) in edits.iter().enumerate() {
        if let Edit::Insert { before, content } = edit {
            let placed = Placed::Inserted(content);
            gaps.entry(gap(before)?).or_default().push(placed);
            continue;
        }
        let object = edit.object().clone();
        if page.object(&object).is_none() {
            return Err(EditError::NoSuchObject { object });
        }
        let &[index] = object.path() else {
            return Err(EditError::InsideForm { object });
        };
        let asked: &mut Wanted = wanted.entry(index).or_default();
        if asked.removed {
            return Err(EditError::Removed { object });
        }
        let change = &mut asked.change;
        match edit {
            Edit::Remove { .. } => asked.removed = true,
            Edit::Matrix { matrix, .. } => {
                let [a, b, c, d, e, f] = *matrix;
                change.matrix = Some(Matrix { a, b, c, d, e, f });
            }
            Edit::Fill { color, .. } => change.fill = Some(color.clone()),
            Edit::Stroke { color, .. } => change.stroke = Some(color.clone()),
            Edit::Blend { mode, .. } => change.blend = Some(*mode),
            Edit::Dash { dashes, phase, .. } => change.dash = Some((dashes.clone(), *phase)),
            Edit::Text { text, .. } => asked.words.text = Some(text.clone()),
            Edit::Font { font, size, .. } => asked.words.font = Some((font.clone(), *size)),
            Edit::Move { before, .. } => {
                asked.moved = Some(by);
                let object = index;
                let placed = Placed::Moved { object, by };
                gaps.entry(gap(before)?).or_default().push(placed);
            }
            Edit::Insert { .. } => {}
        }
    }
    for (index, wanted) in &mut wanted {
        let Some(object) = page.objects().get(*index).filter(|_| !wanted.removed) else {
            continue;
        };
        if !wanted.change.is_writable() || !wanted.words.is_writable() {
            return Err(EditError::BadNumber {
                object: ObjectId::from(*index),
            });
        }
        wanted.change.settle(object);
        match &object.kind {
            ObjectKind::Text(run) => wanted.words.settle(run),
            _ if wanted.words.is_empty() => {}
            _ => {
                return Err(EditError::NotText {
                    object: ObjectId::from(*index),
                });
            }
        }
        // A run of no text is none.
        wanted.removed = wanted.words.text.as_deref() == Some("");
    }
    for (gap, placed) in &mut gaps {
        placed.retain(|placed| match placed {
            Placed::Moved { object, by } => {
                let wanted = &wanted[object];
                !wanted.removed && wanted.moved == Some(*by)
            }
            Placed::Inserted(_) => true,
        });
        // Drawn first after what is before it, or last before what is after
        // it, an object is where it was.
        let is = |placed: Option<&Placed<'_>>, index: usize| matches!(placed, Some(Placed::Moved { object, .. }) if *object == index);
        let mut stays = Vec::new();
        if gap
            .checked_sub(1)
            .is_some_and(|before| is(placed.first(), before))
        {
            stays.push(placed.remove(0));
        }
        if is(placed.last(), *gap) {
            stays.extend(placed.pop());
        }
        for placed in stays {
            if let Placed::Moved { object, .. } = placed {
                wanted.entry(object).or_default().moved = None;
            }
        }
    }
    gaps.retain(|_, placed| !placed.is_empty());
    let objects = wanted;
    Ok(Plan { objects, gaps })
}

/// How many of the objects `counts` counts stand in each marked-content scope of
/// `read`, those in the scopes it holds among them.
pub(super) fn held(read: &StreamObjects, counts: impl Fn(usize) -> bool) -> Vec<usize> {
    let mut held = vec![0; read.scopes.len()];
    for (index, object) in read.objects.iter().enumerate() {
        if let Some(scope) = object.scope.filter(|_| counts(index)) {
            held[scope] += 1;
        }
    }
    // A scope opens after the one around it.
    for index in (0..held.len()).rev() {
        if let Some(around) = read.scopes[index].around.filter(|around| *around < index) {
            held[around] += held[index];
        }
    }
    held
}

/// What an edit asks of a stream's objects together, worked out once.
#[derive(Debug, Default)]
pub(super) struct Facts {
    /// The text objects whose outlines clip something drawn.
    pub(super) clipping: HashSet<usize>,
    /// Where the last path begins that is built on from a point left before it.
    pub(super) leans: usize,
    /// Whether a form leaves a `W` for the next path to take.
    pub(super) waits: bool,
    /// Whether text is shown outside any text object kept.
    pub(super) strays: bool,
}

impl Facts {
    fn of(read: &StreamObjects) -> Facts {
        let mut facts = Facts::default();
        let mut used = vec![false; read.clips.len()];
        for object in &read.objects {
            let mut clip = object.state.clip;
            while let Some(index) = clip.filter(|index| !used[*index]) {
                used[index] = true;
                clip = read.clips[index].around;
            }
            match &object.kind {
                objects::ObjectKind::Path(path) if path.operators.leans => {
                    facts.leans = facts.leans.max(path.operators.paint.end);
                }
                objects::ObjectKind::Form(form) => {
                    if form.leans {
                        facts.leans = facts.leans.max(form.invoked.span.end);
                    }
                    facts.waits |= form.leaves_clip;
                    facts.strays |= form.reads_pen;
                }
                objects::ObjectKind::Text(run) => facts.strays |= run.inside.is_none(),
                _ => {}
            }
        }
        for (clip, used) in read.clips.iter().zip(used) {
            match &clip.made_by {
                ClipSource::Text(text) if used => {
                    facts.clipping.insert(*text);
                }
                ClipSource::Path { operators, .. } if operators.leans => {
                    facts.leans = facts.leans.max(operators.paint.end);
                }
                _ => {}
            }
        }
        facts
    }
}

/// One stream's content being rewritten: what stands in place of what in it.
pub(super) struct Rewrite<'r> {
    /// What it was read as, whose spans are of its bytes.
    pub(super) read: &'r StreamObjects,
    /// Its bytes.
    bytes: &'r [u8],
    /// What puts a text object's matrices back, before the operator there that
    /// reads one.
    places: BTreeMap<usize, Matrix>,
    /// What is drawn in a gap, by where it is, with the object after it.
    drawn: BTreeMap<usize, (usize, Vec<u8>)>,
    /// The spans replaced, each with the object it is of.
    replaced: Vec<(usize, Replacement)>,
    /// How many bytes the two write.
    with: usize,
    facts: OnceCell<Facts>,
}

impl<'r> Rewrite<'r> {
    fn new(read: &'r StreamObjects, bytes: &'r [u8]) -> Rewrite<'r> {
        Rewrite {
            read,
            bytes,
            places: BTreeMap::new(),
            drawn: BTreeMap::new(),
            replaced: Vec::new(),
            with: 0,
            facts: OnceCell::new(),
        }
    }

    pub(super) fn facts(&self) -> &Facts {
        self.facts.get_or_init(|| Facts::of(self.read))
    }

    /// Refuses to write `bytes` more where that is more than one splice may.
    pub(super) fn room(&self, bytes: usize) -> Result<(), EditError> {
        let bytes = self.with.saturating_add(bytes);
        match bytes > splice::MAX_REPLACED_BYTES {
            true => Err(EditError::TooLarge { bytes }),
            false => Ok(()),
        }
    }

    /// Counts `bytes` more written, where there is room for them.
    fn writes(&mut self, bytes: usize) -> Result<(), EditError> {
        self.room(bytes)?;
        self.with += bytes;
        Ok(())
    }

    /// Writes `with` at `at`, in the gap before the object at `index`.
    pub(super) fn draw(&mut self, index: usize, at: usize, with: Vec<u8>) -> Result<(), EditError> {
        self.writes(with.len())?;
        self.drawn.insert(at, (index, with));
        Ok(())
    }

    /// What the object at `index` here is called.
    pub(super) fn id(&self, index: usize) -> ObjectId {
        ObjectId::from(index)
    }

    /// Puts `with` in place of `span`, which is of the object at `index`.
    pub(super) fn replace(
        &mut self,
        index: usize,
        span: Range<usize>,
        with: Vec<u8>,
    ) -> Result<(), EditError> {
        self.writes(with.len())?;
        self.replaced.push((index, Replacement { span, with }));
        Ok(())
    }

    /// The bytes written at `span`.
    pub(super) fn written(&self, span: &Range<usize>) -> &'r [u8] {
        self.bytes.get(span.clone()).unwrap_or_default()
    }

    /// An operator that set part of a state, as it was written; `None` where
    /// the interpreter read less of it than that, and another reader more.
    pub(super) fn whole(&self, set: &objects::SetOperator) -> Option<&'r [u8]> {
        set.complete.then(|| self.written(&set.span))
    }

    /// Refuses a `q` round the object at `index` where the interpreter would
    /// not hold one open.
    pub(super) fn saves(&self, index: usize) -> Result<(), EditError> {
        let open = self.read.objects.get(index).map_or(0, |o| o.saves);
        if open < MAX_SAVED_STATES {
            return Ok(());
        }
        let object = self.id(index);
        Err(EditError::TooDeep { object })
    }

    pub(super) fn singular(&self, index: usize) -> EditError {
        let object = self.id(index);
        EditError::Singular { object }
    }

    pub(super) fn no_such_object(&self, index: usize) -> EditError {
        let object = self.id(index);
        EditError::NoSuchObject { object }
    }

    pub(super) fn entangled(&self, index: usize) -> EditError {
        let object = self.id(index);
        EditError::Entangled { object }
    }

    /// Where the operators from `at` on, a boundary between two, first show
    /// from the pen and first move from the line matrix, as the text object
    /// begun last before it leaves them. After one not kept whole, and before
    /// the first where a stream shows text outside any, either may be.
    pub(super) fn reads_from(&self, at: usize) -> TextReads {
        let texts = &self.read.texts;
        let begun = texts.partition_point(|text| text.begin.end <= at);
        let last = begun.checked_sub(1).and_then(|last| texts.get(last));
        match last {
            Some(text) if !text.cut => text.reads_after(at),
            None if !self.facts().strays => TextReads::default(),
            _ => TextReads {
                pen: Some(at),
                line: Some(at),
            },
        }
    }

    /// Has what follows the run at `index` go on from `place`, the matrices no
    /// longer what the operators before it left them: the text matrix is put
    /// back where the next operator shows from it, and the line matrix where the
    /// next moves from it (9.4.2), each by a `Tm`, which sets both. What nothing
    /// reads is not put back.
    ///
    /// # Errors
    ///
    /// Where one place may read both and the two differ, which no `Tm` makes
    /// them.
    pub(super) fn put_back(
        &mut self,
        index: usize,
        reads: TextReads,
        place: &TextPlace,
    ) -> Result<(), EditError> {
        let at_once = reads.pen.is_some() && reads.pen == reads.line;
        if at_once && place.text != place.line {
            return Err(self.entangled(index));
        }
        if let Some(at) = reads.pen {
            self.places.insert(at, place.text);
        }
        if let Some(at) = reads.line {
            self.places.insert(at, place.line);
        }
        Ok(())
    }

    /// Every replacement, in the order of the stream: at one place what is drawn
    /// there first, then what puts the matrices back, and then what stands for
    /// the operator that reads them.
    ///
    /// # Errors
    ///
    /// Where two objects' replacements are of one operator, which content that
    /// draws one inside another's path could ask.
    fn finish(self) -> Result<Vec<Replacement>, EditError> {
        let mut list: Vec<(usize, Replacement)> = Vec::new();
        for (at, (index, with)) in &self.drawn {
            let (span, with) = (*at..*at, with.clone());
            list.push((*index, Replacement { span, with }));
        }
        for (at, matrix) in &self.places {
            let mut with = vec![b'\n'];
            write_matrix(&mut with, matrix, b"Tm");
            let span = *at..*at;
            list.push((usize::MAX, Replacement { span, with }));
        }
        list.extend(self.replaced.iter().cloned());
        crate::sort::by_key(&mut list, |(_, r)| (r.span.start, r.span.end));
        let mut end = 0;
        for (index, replacement) in &list {
            if replacement.span.start < end {
                return Err(self.entangled(*index));
            }
            end = replacement.span.end;
        }
        Ok(list
            .into_iter()
            .map(|(_, replacement)| replacement)
            .collect())
    }
}

/// `matrix` as an operator's six operands.
pub(super) fn write_matrix(out: &mut Vec<u8>, matrix: &Matrix, operator: &[u8]) {
    let Matrix { a, b, c, d, e, f } = *matrix;
    write_operation(out, &[a, b, c, d, e, f].map(Token::Number), operator);
}

/// Refuses a page the editor no longer has, or whose content is not what was
/// read: an edit made from an old reading would undo what has happened since.
fn unchanged(editor: &DocumentEditor, source: &Source) -> Result<(), EditError> {
    let page = source.page.reference;
    // Where it was, unless a page before it has come, gone or moved.
    let there = editor.page_ref(source.page.index) == Some(page);
    if !there && !editor.page_refs().contains(&page) {
        return Err(EditError::PageGone);
    }
    let streams = editor.page_contents(page);
    let read = &source.content.parts;
    if streams.len() != read.len() || streams.iter().zip(read).any(|(now, (was, _))| now != was) {
        return Err(EditError::Stale);
    }
    for (stream, span) in read {
        // What the editor has not written is the file's, as it was read.
        if editor.has_changed(*stream) {
            let was = span.clone().map(|span| &source.content.bytes[span]);
            if editor.stream_bytes(*stream).as_deref() != was {
                return Err(EditError::Stale);
            }
        }
    }
    Ok(())
}

/// How often the pages' `/Contents` name each stream, as an editor had them at
/// one revision.
///
/// Counted once for every page edited from one reading of a document: an apply
/// keeps it as the edits it makes leave it, and one that finds the editor
/// changed by anything else counts again.
#[derive(Debug, Default)]
pub(super) struct Uses(Mutex<Option<Counted>>);

/// The counts, and the revision of the editor they are of.
#[derive(Debug)]
struct Counted {
    revision: u64,
    named: HashMap<u32, usize>,
}

/// How often the pages name each stream, a page that stands in the document
/// twice counted once: both places draw one page.
fn named_streams(editor: &DocumentEditor) -> HashMap<u32, usize> {
    let mut pages = HashSet::new();
    let mut named = HashMap::new();
    for page in editor.page_refs() {
        if pages.insert(page.num) {
            for stream in editor.page_contents(page) {
                *named.entry(stream.num).or_insert(0) += 1;
            }
        }
    }
    named
}

/// Splices `replacements` into the page's content and puts each stream they
/// change, and the page with `scope` where the edits add to its resources.
fn write(
    editor: &mut DocumentEditor,
    source: &Source,
    replacements: &[Replacement],
    scope: &Scope,
) -> Result<Applied, EditError> {
    let Contents { bytes, parts } = &source.content;
    splice::check(bytes.len(), replacements).map_err(refused)?;
    // The streams that decode, which are the ones the content is made of.
    let drawn: Vec<(usize, Range<usize>)> = parts
        .iter()
        .enumerate()
        .filter_map(|(index, (_, span))| Some((index, span.clone()?)))
        .collect();
    let spans: Vec<Range<usize>> = drawn.iter().map(|(_, span)| span.clone()).collect();
    let own = split(&spans, replacements);
    let mut changed: Vec<(usize, Vec<u8>)> = Vec::new();
    for ((index, span), own) in drawn.iter().zip(&own) {
        let part = bytes.get(span.clone()).unwrap_or_default();
        if let Cow::Owned(bytes) = splice(part, own).map_err(refused)? {
            changed.push((*index, bytes));
        }
    }
    // A page that draws nothing has no stream to write into.
    let new: Vec<u8> = if drawn.is_empty() {
        replacements.iter().flat_map(|r| r.with.clone()).collect()
    } else {
        Vec::new()
    };
    if changed.is_empty() && new.is_empty() {
        return Ok(Applied::default());
    }

    let uses = &source.shared.uses;
    let mut uses = uses.0.lock().unwrap_or_else(PoisonError::into_inner);
    let mut named = match uses.take() {
        Some(kept) if kept.revision == editor.revision() => kept.named,
        _ => named_streams(editor),
    };
    let mut applied = Applied::default();
    let mut streams: Vec<ObjRef> = parts.iter().map(|(stream, _)| *stream).collect();
    let mut renamed = false;
    for (index, data) in changed {
        let Some(stream) = streams.get_mut(index) else {
            continue;
        };
        let dict = stream_dict(editor, *stream);
        // One that says it is an XObject as well may be drawn as one.
        let either = dict.contains_key(editor.intern(b"Subtype"));
        let used = named.entry(stream.num).or_insert(1);
        let dict = if *used > 1 || either {
            *used = used.saturating_sub(1);
            let copy = editor.allocate();
            editor.record_copy(copy, *stream);
            named.insert(copy.num, 1);
            *stream = copy;
            renamed = true;
            Dict::new()
        } else {
            plain_stream_dict(editor, &dict)
        };
        editor.put_stream(*stream, StreamData { dict, data });
        applied.written.push(*stream);
    }
    if !new.is_empty() {
        let stream = editor.allocate();
        let dict = Dict::new();
        editor.put_stream(stream, StreamData { dict, data: new });
        named.insert(stream.num, 1);
        streams.push(stream);
        applied.written.push(stream);
        renamed = true;
    }
    let page = source.page.reference;
    let named_anew = renamed || scope.changed;
    if let (true, Some(Object::Dict(mut dict))) = (named_anew, editor.get(page)) {
        if renamed {
            let contents = match streams.as_slice() {
                [stream] => Object::Ref(*stream),
                several => Object::Array(several.iter().copied().map(Object::Ref).collect()),
            };
            dict.insert(Name::CONTENTS, contents);
        }
        // Direct, and on this page alone: the dictionary it stands for may be
        // inherited from the page tree or shared with other pages (7.7.3.4).
        if scope.changed {
            dict.insert(Name::RESOURCES, Object::Dict(scope.resources.clone()));
        }
        editor.put(page, Object::Dict(dict));
        applied.written.push(page);
    }
    *uses = Some(Counted {
        revision: editor.revision(),
        named,
    });
    Ok(applied)
}

/// `replacements`, spans of the joined content, as each stream's own: the
/// streams stand at `spans` in it, apart by the line feed that joins them,
/// which is neither's.
///
/// What a replacement writes goes to the first stream its span holds a byte
/// of, and every other gives up what of the span is its own: an operator whose
/// operands end one stream and which begins the next is written in the first
/// and gone from the second. An insertion goes to the stream it stands in, or
/// ends.
fn split(spans: &[Range<usize>], replacements: &[Replacement]) -> Vec<Vec<Replacement>> {
    let mut own: Vec<Vec<Replacement>> = vec![Vec::new(); spans.len()];
    for Replacement { span, with } in replacements {
        let within = |part: &Range<usize>| {
            let at = |place: usize| place.clamp(part.start, part.end) - part.start;
            at(span.start)..at(span.end)
        };
        let first = spans.partition_point(|part| part.end <= span.start);
        let mut held = spans
            .iter()
            .enumerate()
            .skip(first)
            .take_while(|(_, part)| part.start < span.end)
            .peekable();
        if held.peek().is_none() {
            let before = spans.partition_point(|part| part.start <= span.start);
            let at = before.saturating_sub(1);
            if let (Some(part), Some(own)) = (spans.get(at), own.get_mut(at)) {
                own.push(Replacement {
                    span: within(part),
                    with: with.clone(),
                });
            }
            continue;
        }
        let mut with = Some(with.clone());
        for (index, part) in held {
            own[index].push(Replacement {
                span: within(part),
                with: with.take().unwrap_or_default(),
            });
        }
    }
    own
}

fn stream_dict(editor: &DocumentEditor, stream: ObjRef) -> Dict {
    editor
        .get(stream)
        .and_then(|object| object.as_dict().cloned())
        .unwrap_or_default()
}

fn refused(error: SpliceError) -> EditError {
    match error {
        SpliceError::TooLarge { bytes } => EditError::TooLarge { bytes },
        // The spans are of these bytes and apart, or this is not the reading
        // they were planned over.
        _ => EditError::Stale,
    }
}

#[cfg(test)]
mod tests {
    use super::super::Reader;
    use super::*;
    use tinker_pdf_cos::CosDocument;

    /// A document whose pages draw `pages`, each a list of the content streams
    /// it names by their place in `streams`, the first of them object 100.
    fn document(streams: &[&str], pages: &[&str]) -> DocumentEditor {
        let mut out =
            String::from("%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        let kids: Vec<String> = (0..pages.len())
            .map(|at| format!("{} 0 R", 3 + at))
            .collect();
        out += &format!(
            "2 0 obj\n<< /Type /Pages /Count {} /Kids [{}] /MediaBox [0 0 99 99] >>\nendobj\n",
            pages.len(),
            kids.join(" ")
        );
        for (at, contents) in pages.iter().enumerate() {
            out += &format!(
                "{} 0 obj\n<< /Type /Page /Parent 2 0 R {contents} >>\nendobj\n",
                3 + at
            );
        }
        for (at, stream) in streams.iter().enumerate() {
            out += &format!(
                "{} 0 obj\n<< /Length {} /Mine {at} >>\nstream\n{stream}\nendstream\nendobj\n",
                100 + at,
                stream.len()
            );
        }
        out += "trailer\n<< /Size 200 /Root 1 0 R >>\n%%EOF\n";
        DocumentEditor::new(Arc::new(
            CosDocument::open(out.into_bytes()).expect("it opens"),
        ))
    }

    fn stream(num: u32) -> ObjRef {
        ObjRef::new(num, 0)
    }

    /// A replacement of the first `from` in what page `index` draws.
    fn replacing(
        editor: &DocumentEditor,
        index: u32,
        from: &str,
        with: &str,
    ) -> (PageObjects, Vec<Replacement>) {
        let page = Reader::new(editor)
            .and_then(|reader| reader.page(index))
            .expect("the page reads");
        let content = &page.source.content.bytes;
        let at = content
            .windows(from.len())
            .position(|window| window == from.as_bytes())
            .expect("the page writes it");
        let replacement = Replacement {
            span: at..at + from.len(),
            with: with.as_bytes().to_vec(),
        };
        (page, vec![replacement])
    }

    fn text(editor: &DocumentEditor, num: u32) -> String {
        String::from_utf8(editor.stream_bytes(stream(num)).expect("a stream")).expect("ASCII")
    }

    /// **A replacement rewrites the stream it is in and no other**: each keeps
    /// its object, its dictionary's entries and its bytes; and one whose
    /// operands end one stream and whose operator begins the next rewrites
    /// both, what it writes going to the first.
    #[test]
    fn a_replacement_rewrites_only_its_own_part() {
        let parts = ["1 g 0 0 5 5 re f", "0 0 9 9", "re S 0 0 7 7 re f", "3 w"];
        let contents = ["/Contents [100 0 R 101 0 R 102 0 R 103 0 R]"];
        let mut editor = document(&parts, &contents);
        let (page, list) = replacing(&editor, 0, "0 0 5 5 re f", "0 0 6 6 re f");
        let applied =
            write(&mut editor, &page.source, &list, &Scope::default()).expect("it applies");
        assert_eq!(applied.written, [stream(100)]);
        assert_eq!(text(&editor, 100), "1 g 0 0 6 6 re f");
        for untouched in [101, 102, 103, 3] {
            assert!(!editor.has_changed(stream(untouched)), "{untouched}");
        }
        let Some(Object::Dict(dict)) = editor.get(stream(100)) else {
            panic!("a stream");
        };
        assert_eq!(dict.get_int(editor.intern(b"Mine")), Some(0));
        assert!(dict.get(Name::LENGTH).is_none(), "the save's to compute");

        // Across the line feed that joins them.
        let mut editor = document(&parts, &contents);
        let (page, list) = replacing(&editor, 0, "0 0 9 9\nre S", "1 1 8 8 re S");
        let applied =
            write(&mut editor, &page.source, &list, &Scope::default()).expect("it applies");
        assert_eq!(applied.written, [stream(101), stream(102)]);
        assert_eq!(text(&editor, 101), "1 1 8 8 re S");
        assert_eq!(text(&editor, 102), " 0 0 7 7 re f");
        assert!(!editor.has_changed(stream(100)) && !editor.has_changed(stream(103)));

        // A span that begins at the line feed is the stream's after it.
        let mut editor = document(&parts, &contents);
        let (page, list) = replacing(&editor, 0, "\n3 w", "\n4 w");
        let applied =
            write(&mut editor, &page.source, &list, &Scope::default()).expect("it applies");
        assert_eq!(applied.written, [stream(103)]);
        assert_eq!(text(&editor, 103), "\n4 w");
    }

    /// Nothing replaced, and a span replaced by its own bytes, write nothing.
    #[test]
    fn a_result_equal_to_what_was_read_writes_nothing() {
        let mut editor = document(&["1 g 0 0 5 5 re f"], &["/Contents 100 0 R"]);
        let (page, list) = replacing(&editor, 0, "1 g", "1 g");
        for list in [Vec::new(), list] {
            let applied =
                write(&mut editor, &page.source, &list, &Scope::default()).expect("it applies");
            assert_eq!(applied, Applied::default());
            assert!(!editor.is_dirty());
        }
    }

    /// A stream another page draws, or this one draws twice, is copied for the
    /// place edited: what else draws it draws what it did. The copy is recorded
    /// as one, and the stream nothing else draws any more is written where it is.
    #[test]
    fn a_stream_something_else_draws_is_copied() {
        let mut editor = document(
            &["1 g 0 0 5 5 re f", "0 0 7 7 re f"],
            &[
                "/Contents 100 0 R",
                "/Contents [100 0 R 101 0 R]",
                "/Contents 101 0 R",
            ],
        );
        let reader = Reader::new(&editor).expect("a reader");
        let first = reader.page(0).expect("a page");
        let second = reader.page(1).expect("a page");
        let grey = |page: &PageObjects| {
            let content = &page.source.content.bytes;
            assert!(content.starts_with(b"1 g"));
            vec![Replacement {
                span: 0..3,
                with: b"0.5 g".to_vec(),
            }]
        };
        let applied = write(&mut editor, &first.source, &grey(&first), &Scope::default())
            .expect("it applies");
        let page = stream(3);
        let [copy] = editor.page_contents(page)[..] else {
            panic!("one stream");
        };
        assert_eq!(applied.written, [copy, page]);
        assert_eq!(
            editor.stream_bytes(copy).as_deref(),
            Some(&b"0.5 g 0 0 5 5 re f"[..])
        );
        assert_eq!(editor.copies(), [(copy, stream(100))]);
        assert!(!editor.has_changed(stream(100)), "the second page draws it");

        // Which is now the only one that does.
        let applied = write(
            &mut editor,
            &second.source,
            &grey(&second),
            &Scope::default(),
        )
        .expect("it applies");
        assert_eq!(applied.written, [stream(100)]);
        assert_eq!(editor.page_contents(stream(4)), [stream(100), stream(101)]);

        let mut editor = document(&["1 g"], &["/Contents [100 0 R 100 0 R]"]);
        let page = Reader::new(&editor)
            .and_then(|reader| reader.page(0))
            .expect("a page");
        write(&mut editor, &page.source, &grey(&page), &Scope::default()).expect("it applies");
        let [copy, same] = editor.page_contents(stream(3))[..] else {
            panic!("two streams");
        };
        assert_eq!(same, stream(100));
        assert_eq!(editor.stream_bytes(copy).as_deref(), Some(&b"0.5 g"[..]));
    }

    /// A page with no content is given a stream, and one whose content does not
    /// decode keeps it beside the new one.
    #[test]
    fn a_page_with_no_content_is_given_a_stream() {
        let drawn = [Replacement {
            span: 0..0,
            with: b"\n1 g\n".to_vec(),
        }];
        for (contents, kept) in [("", vec![]), ("/Contents [2 0 R]", vec![stream(2)])] {
            let mut editor = document(&[], &[contents]);
            let page = Reader::new(&editor)
                .and_then(|reader| reader.page(0))
                .expect("a page");
            let applied =
                write(&mut editor, &page.source, &drawn, &Scope::default()).expect("it applies");
            let streams = editor.page_contents(stream(3));
            let (new, before) = streams.split_last().expect("a stream");
            assert_eq!(before, kept);
            assert_eq!(applied.written, [*new, stream(3)]);
            assert_eq!(editor.stream_bytes(*new).as_deref(), Some(&b"\n1 g\n"[..]));
        }
    }

    /// An edit from an old reading is refused, whatever changed the page since:
    /// an edit of its own, a stream written over, or another stream named.
    #[test]
    fn an_old_reading_is_refused() {
        let contents = ["/Contents 100 0 R", "/Contents 101 0 R"];
        let fresh = || document(&["1 g 0 0 5 5 re f", "2 w"], &contents);
        let read = |editor: &DocumentEditor| {
            Reader::new(editor)
                .and_then(|reader| reader.page(0))
                .expect("a page")
        };

        let mut editor = fresh();
        let page = read(&editor);
        assert_eq!(apply(&mut editor, &page, &[]), Ok(Applied::default()));
        let (_, list) = replacing(&editor, 0, "1 g", "0 g");
        write(&mut editor, &page.source, &list, &Scope::default()).expect("it applies");
        assert_eq!(apply(&mut editor, &page, &[]), Err(EditError::Stale));
        let again = read(&editor);
        assert_eq!(apply(&mut editor, &again, &[]), Ok(Applied::default()));

        let mut editor = fresh();
        let page = read(&editor);
        assert!(editor.append_content(0, b"1 w"));
        assert_eq!(apply(&mut editor, &page, &[]), Err(EditError::Stale));

        let mut editor = fresh();
        let page = read(&editor);
        assert!(editor.append_content(1, b"1 w"), "another page");
        assert_eq!(apply(&mut editor, &page, &[]), Ok(Applied::default()));
        assert!(editor.move_page(0, 1), "moved, it is the page it was");
        assert_eq!(apply(&mut editor, &page, &[]), Ok(Applied::default()));
        assert!(editor.delete_page(1));
        assert_eq!(apply(&mut editor, &page, &[]), Err(EditError::PageGone));

        let mut other = fresh();
        assert_eq!(apply(&mut other, &page, &[]), Err(EditError::OtherDocument));
    }

    /// The counts an apply keeps are the ones a count over the editor gives, so
    /// pages edited one after another are counted once between them.
    #[test]
    fn what_the_pages_share_is_counted_once() {
        let mut editor = document(
            &["1 g", "2 g", "3 g"],
            &[
                "/Contents [100 0 R 101 0 R]",
                "/Contents [100 0 R 102 0 R]",
                "",
            ],
        );
        let reader = Reader::new(&editor).expect("a reader");
        for index in 0..3 {
            let page = reader.page(index).expect("a page");
            let list = [Replacement {
                span: 0..page.source.content.bytes.len().min(1),
                with: b"0.5".to_vec(),
            }];
            write(&mut editor, &page.source, &list, &Scope::default()).expect("it applies");
            let uses = page.source.shared.uses.0.lock().expect("held");
            let kept = uses.as_ref().expect("counted");
            assert_eq!(kept.revision, editor.revision());
            for (stream, times) in &named_streams(&editor) {
                assert_eq!(
                    kept.named.get(stream),
                    Some(times),
                    "{stream} after page {index}"
                );
            }
        }
    }
}
