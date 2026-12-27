//! The looks this editor gives annotations: drawn as an annotation is added, drawn
//! again as it is changed, and stood where it is turned (12.5.5).
//!
//! An appearance that is this engine's own drawing of its annotation is drawn again
//! when anything it is drawn from changes. One that somebody else drew is their picture
//! of it, which stands for as long as it can still be true: an annotation that is
//! moved, renamed or answered keeps it, and one whose points or colours change does not,
//! since its dictionary says how it looks and the picture no longer does. A stamp's, or
//! a movie's poster, is a picture whatever its dictionary says.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use super::basis::{Bases, Basis};
use super::journal::{JournalError, Reader, Stored, Writer};
use super::layers::OwnLayer;
use super::save::refs_in;
use super::shared::{Overlay, Part, Shared, SharedSet, Weigh};
use super::{without, DocumentEditor};
use crate::appearance::{
    asked, corners, is_described, look_of, normal_form, rect_of, turned, Appearance,
    AppearanceKind, Art, Drawn, Frame, Turned,
};
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};
use crate::resolve::Resolve;
use crate::write::Written;

/// The objects this editor drew annotations' looks in, so that a look which takes the
/// place of another is written over it: an annotation that is changed a hundred times, or
/// a field that is filled in as often, is not a hundred looks in the file, all but one of
/// them of what it used to say.
///
/// An object is here for as long as it is only its annotation's: as this editor wrote
/// it, with nothing else that refers to it. Every write an editor makes passes
/// [`Drawings::wrote`], which lets go of what that changes or takes a hold of.
#[derive(Clone, Debug, Default)]
pub(super) struct Drawings {
    /// The annotation each object was written for.
    of: Shared<u32>,
    /// The objects written for each annotation, in the order they were.
    objects: Shared<Arc<Vec<u32>>>,
    /// Those that are this engine's own drawing of their annotation, and not somebody's
    /// picture of it, nor what shows one.
    drawn: SharedSet,
    /// The numbers of looks that are gone, which the next one drawn is given.
    spare: Spare,
    /// The layers this editor made for what it draws ([`DocumentEditor::own_layer`]).
    pub(super) layers: Arc<BTreeMap<OwnLayer, ObjRef>>,
    /// What each look is a look of, whoever drew it.
    pub(super) bases: Bases,
}

/// Numbers that are to be given again, the last that came first.
#[derive(Clone, Debug, Default)]
struct Spare {
    /// The numbers, by the turn each came in.
    numbers: Shared<u32>,
    /// The turn of each of them.
    turns: Shared<u32>,
}

impl Spare {
    fn is_empty(&self) -> bool {
        self.numbers.is_empty()
    }

    fn push(&mut self, number: u32) {
        if !self.turns.contains_key(&number) {
            let last = self.numbers.last().map(|(turn, _)| turn);
            let turn = last.map_or(0, |last| last.saturating_add(1));
            self.numbers.insert(turn, number);
            self.turns.insert(number, turn);
        }
    }

    fn pop(&mut self) -> Option<u32> {
        let (turn, _) = self.numbers.last()?;
        let number = self.numbers.remove(&turn)?;
        self.turns.remove(&number);
        Some(number)
    }

    /// Writes to a journal's file what these are, where they are not `was`: the numbers by
    /// their turns, which say the rest.
    fn write_after(&self, was: &Self, out: &mut Writer<'_>) -> Result<(), JournalError> {
        out.changes(&was.numbers, &self.numbers)
    }

    /// Makes these what [`Spare::write_after`] was called on.
    fn read_after(&mut self, from: &mut Reader<'_>) -> Result<(), JournalError> {
        let mut changes: Vec<(u32, Option<u32>)> = Vec::new();
        from.each_change(|_, turn, number| {
            changes.push((turn, number));
            Ok(())
        })?;
        // A number that has another turn now has none before it is given that.
        for (turn, number) in &changes {
            match self.numbers.remove(turn) {
                Some(gone) => drop(self.turns.remove(&gone)),
                None if number.is_none() => return Err(JournalError::Damaged),
                None => {}
            }
        }
        for (turn, number) in changes {
            let Some(number) = number else {
                continue;
            };
            self.numbers.insert(turn, number);
            if self.turns.insert(number, turn).is_some() {
                return Err(JournalError::Damaged);
            }
        }
        Ok(())
    }

    /// Takes `number` out, which something else is written under.
    fn withdraw(&mut self, number: u32) {
        if let Some(turn) = self.turns.remove(&number) {
            self.numbers.remove(&turn);
        }
    }
}

impl Stored for BTreeMap<OwnLayer, ObjRef> {
    fn write(&self, out: &mut Writer<'_>) -> Result<(), JournalError> {
        for layer in OwnLayer::ALL {
            self.get(&layer).copied().write(out)?;
        }
        Ok(())
    }

    fn read(from: &mut Reader<'_>) -> Result<Self, JournalError> {
        let mut layers = BTreeMap::new();
        for layer in OwnLayer::ALL {
            layers.extend(Option::<ObjRef>::read(from)?.map(|group| (layer, group)));
        }
        Ok(layers)
    }
}

impl Drawings {
    /// Writes to a journal's file what these have that `was` has not.
    pub(super) fn write_after(&self, was: &Self, out: &mut Writer<'_>) -> Result<(), JournalError> {
        let Drawings {
            of,
            objects,
            drawn,
            spare,
            layers,
            bases,
        } = self;
        out.changes(&was.of, of)?;
        out.changes(&was.objects, objects)?;
        out.changes(was.drawn.map(), drawn.map())?;
        spare.write_after(&was.spare, out)?;
        out.change(&was.layers, layers)?;
        bases.write_after(&was.bases, out)
    }

    /// Makes these what [`Drawings::write_after`] was called on.
    pub(super) fn read_after(&mut self, from: &mut Reader<'_>) -> Result<(), JournalError> {
        from.changes(&mut self.of)?;
        from.changes(&mut self.objects)?;
        from.changes(self.drawn.map_mut())?;
        self.spare.read_after(from)?;
        from.change(&mut self.layers)?;
        self.bases.read_after(from)
    }
}

impl Weigh for BTreeMap<OwnLayer, ObjRef> {
    fn weight(&self) -> usize {
        self.len() * size_of::<(OwnLayer, ObjRef)>()
    }
}

impl Part for Drawings {
    /// What each look is a look of is what an editor works out as it meets one, and no
    /// difference.
    fn is_same(&self, other: &Self) -> bool {
        let Drawings {
            of,
            objects,
            drawn,
            spare,
            layers,
            bases: _,
        } = self;
        of.is_same(&other.of)
            && objects.is_same(&other.objects)
            && drawn.is_same(&other.drawn)
            && spare.numbers.is_same(&other.spare.numbers)
            && layers.is_same(&other.layers)
    }

    fn beyond(&self, other: Option<&Self>) -> usize {
        let Drawings {
            of,
            objects,
            drawn,
            spare: Spare { numbers, turns },
            layers,
            bases,
        } = self;
        of.beyond(other.map(|other| &other.of))
            + objects.beyond(other.map(|other| &other.objects))
            + drawn.beyond(other.map(|other| &other.drawn))
            + numbers.beyond(other.map(|other| &other.spare.numbers))
            + turns.beyond(other.map(|other| &other.spare.turns))
            + layers.beyond(other.map(|other| &other.layers))
            + bases.beyond(other.map(|other| &other.bases))
    }
}

impl Extend<u32> for Spare {
    fn extend<T: IntoIterator<Item = u32>>(&mut self, numbers: T) {
        numbers.into_iter().for_each(|number| self.push(number));
    }
}

impl Drawings {
    /// How many objects there are.
    pub(super) fn len(&self) -> usize {
        self.of.len()
    }

    /// Whether `form` is this engine's own drawing of `annotation`, made by this editor.
    fn drew(&self, annotation: ObjRef, form: ObjRef) -> bool {
        self.drawn.contains(&form.num) && self.of.get(&form.num) == Some(&annotation.num)
    }

    /// Says that `objects` are of the look of `annotation`, beside what already is.
    pub(super) fn own(&mut self, annotation: ObjRef, objects: Vec<u32>) {
        if objects.is_empty() {
            return;
        }
        for object in &objects {
            self.of.insert(*object, annotation.num);
        }
        let mut all = self.objects.remove(&annotation.num).unwrap_or_default();
        Arc::make_mut(&mut all).extend(objects);
        self.objects.insert(annotation.num, all);
    }

    /// The objects of `annotation`'s look that `kept` are, or are drawn with.
    fn held(&self, annotation: ObjRef, kept: Vec<u32>, overlay: &Overlay) -> BTreeSet<u32> {
        let mut held = BTreeSet::new();
        let mut next = kept;
        while let Some(object) = next.pop() {
            if self.of.get(&object) == Some(&annotation.num) && held.insert(object) {
                next.extend(named_by(overlay.get(&object)));
            }
        }
        held
    }

    /// Takes away from `annotation` the objects of its look that `kept` neither are nor
    /// are drawn with, and returns their numbers in the order they were written.
    fn release(&mut self, annotation: ObjRef, kept: Vec<u32>, overlay: &Overlay) -> Vec<u32> {
        let held = self.held(annotation, kept, overlay);
        let objects = self.objects.remove(&annotation.num).unwrap_or_default();
        let (kept, gone): (Vec<u32>, Vec<u32>) =
            objects.iter().partition(|object| held.contains(*object));
        if !kept.is_empty() {
            self.objects.insert(annotation.num, Arc::new(kept));
        }
        for object in &gone {
            self.of.remove(object);
            self.drawn.remove(object);
        }
        gone
    }

    /// Takes note that `num` has just been written, in `overlay`. What was drawn there
    /// is not what was drawn any more, and what it refers to that was drawn for another
    /// annotation than it is has somebody else's hold on it.
    pub(super) fn wrote(&mut self, num: u32, overlay: &Overlay) {
        self.bases.wrote(num);
        if self.of.is_empty() && self.spare.is_empty() {
            return;
        }
        if self.of.contains_key(&num) {
            return self.let_go(vec![num], overlay);
        }
        let named = named_by(overlay.get(&num));
        self.spare.withdraw(num);
        named.iter().for_each(|named| self.spare.withdraw(*named));
        let held = named
            .into_iter()
            .filter(|object| self.of.get(object).is_some_and(|of| *of != num));
        self.let_go(held.collect(), overlay);
    }

    /// Lets go of `objects`, and of what is drawn that they refer to: it is reached
    /// through them.
    pub(super) fn let_go(&mut self, mut objects: Vec<u32>, overlay: &Overlay) {
        // An annotation's are gone through once, however many of them go.
        let mut gone: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
        while let Some(object) = objects.pop() {
            let Some(annotation) = self.of.remove(&object) else {
                continue;
            };
            self.drawn.remove(&object);
            gone.entry(annotation).or_default().insert(object);
            objects.extend(named_by(overlay.get(&object)));
        }
        for (annotation, gone) in gone {
            if let Some(mut held) = self.objects.remove(&annotation) {
                Arc::make_mut(&mut held).retain(|object| !gone.contains(object));
                self.objects.insert(annotation, held);
            }
        }
    }
}

/// The number of every object `written` refers to.
fn named_by(written: Option<&Written>) -> Vec<u32> {
    let mut named = Vec::new();
    match written {
        Some(Written::Object(object)) => refs_in(object, &mut named, 0),
        Some(Written::Stream(stream)) => {
            let values = stream.dict.iter().map(|(_, value)| value);
            values.for_each(|value| refs_in(value, &mut named, 0));
        }
        None => {}
    }
    named.into_iter().map(|r| r.num).collect()
}

/// Points the references of `object` to a key of `own` at what it is now.
fn redirect(object: &mut Object, own: &BTreeMap<ObjRef, ObjRef>) {
    match object {
        Object::Ref(r) => *r = own.get(r).copied().unwrap_or(*r),
        Object::Array(items) => items.iter_mut().for_each(|item| redirect(item, own)),
        Object::Dict(dict) => redirect_all(dict, own),
        _ => {}
    }
}

/// [`redirect`] for every value of `dict`.
fn redirect_all(dict: &mut Dict, own: &BTreeMap<ObjRef, ObjRef>) {
    dict.values_mut().for_each(|value| redirect(value, own));
}

/// The numbers the objects of a look are written under.
#[derive(Default)]
pub(super) struct Numbers {
    /// Those of the look it takes the place of, the first of them last.
    left: Vec<u32>,
    pub(super) used: Vec<u32>,
    /// Those that are this engine's own drawing.
    drawn: Vec<u32>,
}

impl Numbers {
    pub(super) fn next(&mut self, editor: &mut DocumentEditor) -> ObjRef {
        let free = self.left.pop().or_else(|| editor.drawings.spare.pop());
        let r = free.map_or_else(|| editor.allocate(), |num| ObjRef::new(num, 0));
        self.used.push(r.num);
        r
    }
}

/// What an annotation's `/AP` is to be.
pub(super) enum Look {
    /// What it is.
    Stands,
    /// This drawing of it, or none where nothing is drawn of it, standing turned where
    /// it does; and the pictures that stand beside it, for the pointer and the button.
    Drawn(Option<Appearance>, Option<Turned>, Vec<Shown>),
    /// The pictures it holds, each shown by the frame it needs.
    Framed(Vec<Shown>),
}

impl Look {
    /// Whether nothing is drawn.
    pub(super) fn is_none(&self) -> bool {
        matches!(self, Look::Drawn(None, ..))
    }

    /// The pictures of the look there was that this one still has.
    fn kept(&self) -> Vec<u32> {
        match self {
            Look::Stands => Vec::new(),
            Look::Drawn(_, _, shown) | Look::Framed(shown) => {
                shown.iter().map(|shown| shown.picture.num).collect()
            }
        }
    }
}

/// A stream of an appearance dictionary (Table 168) that is somebody's picture.
pub(super) struct Shown {
    kind: AppearanceKind,
    /// The state it is for, where there is one for each of a number of states.
    state: Option<Name>,
    pub(super) picture: ObjRef,
    /// The frame it is shown by, where it does not stand so by itself.
    pub(super) frame: Option<Frame>,
}

/// Whether what stands as `one` says stands as `other` does.
pub(super) fn stand_alike(one: Option<&Turned>, other: Option<&Turned>) -> bool {
    match (one, other) {
        (None, None) => true,
        (Some(one), Some(other)) => one.is_drawn_as(other),
        _ => false,
    }
}

impl DocumentEditor {
    /// Changes the annotation `r` is to `annotation`, a dictionary whose numbers are its
    /// caller's own ([`DocumentEditor::put_stated`]), and its appearance with it.
    ///
    /// `turned` is how it is to stand: `None` for upright, or the box it is drawn in and
    /// the angle that is turned by, and then its `/Rect` is written as the rectangle
    /// round that. [`crate::appearance::turned`] says how it stands.
    ///
    /// An `/AP` that is not the one the annotation has is the caller's own, and stays,
    /// standing as it does where `turned` is `None`; an annotation given without one is
    /// given the one [`DocumentEditor::add_annotation`] gives. The one the annotation has
    /// is drawn again where something it shows is changed, now or by any other edit since
    /// it was drawn, and is taken out where nothing is then drawn, with the `/AS` that
    /// chose among its states. One that somebody else drew stands for as long as what it
    /// shows does: of a stamp, a poster, a watermark, a projection and a printer's mark
    /// that is a stamp's `/Name` alone, and of an icon its `/Name`, its `/C` and its
    /// opacity; and so does a rollover or a down appearance of somebody else's beside one
    /// that is drawn again. Where the annotation is turned, such a one is shown turned by
    /// a form round it.
    ///
    /// A look this editor drew is written over, and is gone where nothing takes its
    /// place, unless something else refers to it.
    ///
    /// Returns false, changing nothing, for an `r` that is not a dictionary's, and for a
    /// `turned` that no appearance can have, that is of an annotation its `/Rect` does
    /// not place, or that nothing is drawn to stand by.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{annot, CosDocument, DocumentBuilder, DocumentEditor, Object, Rect};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// # let rect = Rect { x0: 80.0, y0: 30.0, x1: 120.0, y1: 70.0 };
    /// # let red = annot::Color { r: 0.8, g: 0.0, b: 0.0 };
    /// # let square = annot::square(editor.document(), rect, red, 2.0);
    /// # editor.add_annotation(0, square).ok_or("no page")?;
    /// // The first annotation of the page is made blue, and is drawn so.
    /// let square = editor.annotation_object(0, 0).ok_or("no annotation")?;
    /// let Some(Object::Dict(mut entries)) = editor.get(square) else {
    ///     return Err("no dictionary".into());
    /// };
    /// let blue = [0.0, 0.0, 0.8].map(Object::Real).to_vec();
    /// entries.insert(editor.intern(b"C"), Object::Array(blue));
    /// assert!(editor.update_annotation(square, entries, None));
    ///
    /// let look = editor.entry_at("/Root/Pages/Kids/0/Annots/0/AP/N")?;
    /// let look = editor.stream_bytes(look.as_objref().ok_or("no look")?).ok_or("no look")?;
    /// assert!(String::from_utf8(look)?.contains("0 0 0.8 RG"));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn update_annotation(
        &mut self,
        r: ObjRef,
        mut annotation: Dict,
        turned: Option<Turned>,
    ) -> bool {
        let _entry = self.enter("update_annotation");
        let Some((r, was)) = self.dictionary_at(r) else {
            return false;
        };
        let key = self.intern(b"AP");
        let given = annotation.get(key) != was.get(key);
        let look = if given {
            self.look_given(&mut annotation, turned)
        } else {
            let basis = self.basis(r, &was);
            self.look_after(Some(r), &was, basis.as_ref(), &mut annotation, turned)
        };
        let Some(look) = look else {
            return false;
        };
        if let Some(own) = annotation.get(key).filter(|_| given) {
            // What the caller's own has of the look there was is the caller's.
            let mut named = Vec::new();
            refs_in(own, &mut named, 0);
            let named = named.into_iter().map(|r| r.num).collect();
            self.drawings.let_go(named, &self.overlay);
        }
        let anew = given || !matches!(look, Look::Stands);
        self.wear(r, &was, annotation, look, anew);
        true
    }

    /// Writes the annotation `r`, which is `was`, as `annotation` with `look`, over the
    /// one this editor drew for it where the look is `anew`.
    pub(super) fn wear(
        &mut self,
        r: ObjRef,
        was: &Dict,
        mut annotation: Dict,
        look: Look,
        anew: bool,
    ) {
        if matches!(look, Look::Drawn(..)) && self.has_states(was) {
            annotation = without(&annotation, self.intern(b"AS"));
        }
        let mut numbers = Numbers::default();
        if anew {
            numbers.left = self.undrawn(r, look.kept());
        }
        self.write_look(&mut annotation, look, &mut numbers);
        self.put_stated(r, Object::Dict(annotation));
        self.settle(r, numbers);
    }

    /// Says that what is written under `numbers` is the look of the annotation `r`, which
    /// is written too, and is one of it as it is.
    pub(super) fn settle(&mut self, r: ObjRef, numbers: Numbers) {
        self.drawings.own(r, numbers.used);
        self.drawings.drawn.extend(numbers.drawn);
        self.drawings.spare.extend(numbers.left);
        self.note_basis(r);
    }

    /// Takes away the look this editor drew for `r`, but for what `kept` are and are
    /// drawn with, and returns the numbers it had, the first of them last.
    fn undrawn(&mut self, r: ObjRef, kept: Vec<u32>) -> Vec<u32> {
        let mut numbers = self.drawings.release(r, kept, &self.overlay);
        numbers.reverse();
        self.unwrite(&numbers);
        numbers
    }

    /// Takes back what was written under `numbers`, which nothing had before that.
    fn unwrite(&mut self, numbers: &[u32]) {
        if !numbers.is_empty() {
            self.changes();
        }
        for gone in numbers {
            self.overlay.remove(gone);
            self.copies.remove(gone);
        }
    }

    /// Takes back what was written under `numbers`, which is to be part of nothing.
    pub(super) fn give_back(&mut self, numbers: Numbers) {
        self.unwrite(&numbers.used);
        let Numbers { left, used, .. } = numbers;
        self.drawings.spare.extend(left.into_iter().chain(used));
    }

    /// Takes away the look this editor drew for `r`, but for what `kept` are and are
    /// drawn with.
    pub(super) fn sweep_look(&mut self, r: ObjRef, kept: Vec<u32>) {
        let numbers = self.undrawn(r, kept);
        self.drawings.spare.extend(numbers);
    }

    /// Takes away the look this editor drew for `r`, which is to be no more.
    pub(super) fn remove_look(&mut self, r: ObjRef) {
        self.sweep_look(r, Vec::new());
        self.drawings.bases.forget(r);
    }

    /// Has the widget `r` look as `looks` draw it, each by its key of the `/AP` (12.5.5
    /// Table 168), written over what this editor drew of it by those keys before.
    pub(super) fn show_widget(&mut self, r: ObjRef, looks: Vec<(Name, Drawn)>) {
        let Some(Object::Dict(mut widget)) = self.get(r) else {
            return;
        };
        let key = self.intern(b"AP");
        let mut appearances = self.appearances_of(&widget);
        // What the widget has beside these, one of its other looks or an icon, stands.
        let beside = widget.iter().filter(|(entry, _)| *entry != key);
        let others = appearances
            .iter()
            .filter(|(kind, _)| looks.iter().all(|(look, _)| look != kind));
        let mut kept = Vec::new();
        for (_, value) in beside.chain(others) {
            refs_in(value, &mut kept, 0);
        }
        let kept = kept.into_iter().map(|r| r.num).collect();
        let mut numbers = Numbers {
            left: self.undrawn(r, kept),
            ..Numbers::default()
        };
        for (look, drawn) in looks {
            let form = self.write_drawn(drawn, false, &mut numbers);
            appearances.insert(look, Object::Ref(form));
        }
        widget.insert(key, Object::Dict(appearances));
        // A widget showing a single appearance has no state to select, and a
        // leftover /AS naming one would suppress it entirely.
        let widget = without(&widget, self.intern(b"AS"));
        self.put(r, Object::Dict(widget));
        self.drawings.own(r, numbers.used);
        self.drawings.spare.extend(numbers.left);
    }

    /// The object that annotation `index` of page `page` is, counted as its `/Annots`
    /// has them. One the array holds in place is made an object of its own (7.3.10), so
    /// that it can be changed.
    ///
    /// `None`, with nothing changed, for a page or an entry that is not there, and for an
    /// entry that is not a dictionary.
    pub fn annotation_object(&mut self, page: u32, index: usize) -> Option<ObjRef> {
        let _entry = self.enter("annotation_object");
        let (reference, mut dict) = self.page_dict(page)?;
        let mut list = self.annotations_of(&dict);
        let entry = list.get_mut(index)?;
        if let Some(r) = entry.as_objref() {
            return self.dictionary_at(r).map(|(r, _)| r);
        }
        let basis = self.basis_in_place(reference, index, entry.as_dict()?);
        let own = self.allocate();
        let held = std::mem::replace(entry, Object::Ref(own));
        self.put_stated(own, held);
        if let Some(basis) = basis {
            self.drawings.bases.set(own, basis);
        }
        dict.insert(self.intern(b"Annots"), Object::Array(list));
        self.put(reference, Object::Dict(dict));
        Some(own)
    }

    /// Writes a form XObject [`crate::appearance`] drew, with the objects it brings
    /// with it, and returns it.
    ///
    /// Plumbing, hidden as [`DocumentEditor::record_copy`] is and for its reason:
    /// what [`crate::appearance`] drew is no caller's of the facade to have.
    #[doc(hidden)]
    pub fn add_drawn(&mut self, drawn: Drawn) -> ObjRef {
        let _entry = self.enter("add_drawn");
        self.write_drawn(drawn, false, &mut Numbers::default())
    }

    /// Adds `annotation` to the document as an object of its own, by `put`, with `look`
    /// as its `/AP`.
    pub(super) fn add_with_look(
        &mut self,
        mut annotation: Dict,
        look: Look,
        put: fn(&mut Self, ObjRef, Object),
    ) -> ObjRef {
        let mut numbers = Numbers::default();
        self.write_look(&mut annotation, look, &mut numbers);
        let r = self.allocate();
        put(self, r, Object::Dict(annotation));
        self.settle(r, numbers);
        r
    }

    /// The look of an annotation that is new, or whose `/AP` is: the one its dictionary
    /// has, or the one that is drawn from it. `None` as [`DocumentEditor::look_after`]
    /// says.
    pub(super) fn look_given(&self, annotation: &mut Dict, turned: Option<Turned>) -> Option<Look> {
        let own = annotation.contains_key(self.intern(b"AP"));
        let own = own.then(|| annotation.clone());
        if own.is_some() && turned.is_none() {
            return Some(Look::Stands);
        }
        self.place_turned(annotation, turned.as_ref(), true)?;
        match own {
            Some(own) => self.standing(&own, annotation, turned.as_ref()),
            None => self.drawn(annotation, turned, None, Vec::new()),
        }
    }

    /// What becomes of the look of the annotation `was`, which is a look of `basis`, when
    /// that is `annotation` and stands as `turned` says, whose `/Rect` is then written.
    /// `r` is the object it is, where it is one. `None` where it cannot stand so.
    pub(super) fn look_after(
        &self,
        r: Option<ObjRef>,
        was: &Dict,
        basis: Option<&Basis>,
        annotation: &mut Dict,
        turned: Option<Turned>,
    ) -> Option<Look> {
        let (before, rect) = (self.turned(was), self.intern(b"Rect"));
        // One that stands where it did keeps the numbers its file says that by.
        let moved = before != turned || annotation.get(rect) != was.get(rect);
        self.place_turned(annotation, turned.as_ref(), moved)?;
        let form = normal_form(self, was);
        let asks = |own: bool| asked(self, annotation, turned.as_ref(), own);
        if basis.is_none_or(|basis| !basis.is_drawn_as(&asks(true), turned.as_ref())) {
            // One with none is this engine's to draw.
            let own = form.is_none_or(|form| self.is_drawn_for(r, basis, form));
            let shows = basis.is_some_and(|basis| basis.shows(&asks(false)));
            if (own || !shows) && is_described(self, annotation) {
                let beside = if shows {
                    self.beside(r, was, before.as_ref(), annotation, turned.as_ref())
                } else {
                    Vec::new()
                };
                return self.drawn(annotation, turned, form, beside);
            }
        }
        // A frame that a `/Rect` somebody wrote puts out of square turns nothing.
        let skewed = turned.is_none()
            && basis.is_some_and(|basis| basis.turned.is_some())
            && form.is_some_and(|form| Art::framed(self, form).is_some());
        if skewed {
            return self.framed(was, before.as_ref(), annotation, None);
        }
        self.standing(was, annotation, turned.as_ref())
    }

    /// The rollover and the down appearance of `was`, the annotation `r`, that somebody
    /// else drew, as [`DocumentEditor::pictures`] shows them where `annotation` stands.
    /// One for each of a number of states goes with the `/AS` that chose the state.
    fn beside(
        &self,
        r: Option<ObjRef>,
        was: &Dict,
        before: Option<&Turned>,
        annotation: &Dict,
        turned: Option<&Turned>,
    ) -> Vec<Shown> {
        let states = self.has_states(was);
        let mut shown = self.pictures(was, before, annotation, turned);
        // One that is the normal one's is no picture of its own.
        let normal = shown
            .iter()
            .filter(|shown| shown.kind == AppearanceKind::Normal);
        let normal: BTreeSet<ObjRef> = normal.map(|shown| shown.picture).collect();
        shown.retain(|shown| {
            let own = r.is_some_and(|r| self.drawings.drew(r, shown.picture));
            !own && !normal.contains(&shown.picture) && !(states && shown.state.is_some())
        });
        shown
    }

    /// The look `was` has, which `annotation` keeps and which stands as `turned` says.
    fn standing(&self, was: &Dict, annotation: &Dict, turned: Option<&Turned>) -> Option<Look> {
        let before = self.turned(was);
        if stand_alike(before.as_ref(), turned) {
            Some(Look::Stands)
        } else {
            self.framed(was, before.as_ref(), annotation, turned)
        }
    }

    pub(super) fn turned(&self, annotation: &Dict) -> Option<Turned> {
        turned(self, annotation)
    }

    /// Writes the `/Rect` of `annotation` round it as it stands `turned`, where it has
    /// `moved`; `None` for one that cannot stand so.
    fn place_turned(
        &self,
        annotation: &mut Dict,
        turned: Option<&Turned>,
        moved: bool,
    ) -> Option<()> {
        if let Some(turned) = turned {
            if !turned.can_stand(self, annotation) {
                return None;
            }
            if moved {
                annotation.insert(self.intern(b"Rect"), corners(turned.around()));
            }
        }
        Some(())
    }

    /// Whether `form`, the normal appearance of `r` and a look of `basis`, is this
    /// engine's own drawing of it: this editor's, or one the file came with.
    fn is_drawn_for(&self, r: Option<ObjRef>, basis: Option<&Basis>, form: ObjRef) -> bool {
        r.is_some_and(|r| self.drawings.drew(r, form))
            || basis.is_some_and(|basis| basis.is_own(self, form))
    }

    /// The look this engine draws for `annotation`, standing as `turned` says, whose
    /// normal appearance has been `form`, with what stands `beside` it. `None` where it is
    /// to stand turned and there is none.
    pub(super) fn drawn(
        &self,
        annotation: &Dict,
        turned: Option<Turned>,
        form: Option<ObjRef>,
        beside: Vec<Shown>,
    ) -> Option<Look> {
        let look = match &turned {
            Some(turned) => look_of(self, &turned.upright(self, annotation), form),
            None => look_of(self, annotation, form),
        };
        (look.is_some() || turned.is_none()).then_some(Look::Drawn(look, turned, beside))
    }

    /// The pictures of `was`, which stands as `before` says, shown where `annotation`
    /// stands as `turned` does. `None` where it has none.
    fn framed(
        &self,
        was: &Dict,
        before: Option<&Turned>,
        annotation: &Dict,
        turned: Option<&Turned>,
    ) -> Option<Look> {
        let shown = self.pictures(was, before, annotation, turned);
        // Table 168 requires the normal one.
        let normal = shown
            .iter()
            .any(|shown| shown.kind == AppearanceKind::Normal);
        normal.then_some(Look::Framed(shown))
    }

    /// The pictures `was` has, as [`DocumentEditor::framed`] shows them.
    fn pictures(
        &self,
        was: &Dict,
        before: Option<&Turned>,
        annotation: &Dict,
        turned: Option<&Turned>,
    ) -> Vec<Shown> {
        let mut shown = Vec::new();
        let (Some(from), Some(to)) = (rect_of(self, was), rect_of(self, annotation)) else {
            return shown;
        };
        let show = |kind: AppearanceKind, state: Option<Name>, stream: &Object| {
            let art = Art::of(self, self.stream_named(stream)?, from, before)?;
            Some(Shown {
                kind,
                state,
                picture: art.form(),
                frame: art.frame(self, to, turned),
            })
        };
        let appearances = Resolve::resolve_key(self, was, self.intern(b"AP"));
        let Some(appearances) = appearances.as_dict() else {
            return shown;
        };
        for kind in AppearanceKind::ALL {
            let Some(value) = appearances.get(self.intern(kind.key())) else {
                continue;
            };
            if self.stream_named(value).is_some() {
                shown.extend(show(kind, None, value));
                continue;
            }
            // A dictionary of states, each with a stream of its own.
            let states = Resolve::resolve(self, value);
            for (state, stream) in states.as_dict().into_iter().flat_map(Dict::iter) {
                shown.extend(show(kind, Some(*state), stream));
            }
        }
        shown
    }

    /// Whether `annotation` has an appearance for each of a number of states, which its
    /// `/AS` chooses among (12.5.5).
    fn has_states(&self, annotation: &Dict) -> bool {
        let appearances = Resolve::resolve_key(self, annotation, self.intern(b"AP"));
        let normal = appearances
            .as_dict()
            .and_then(|appearances| appearances.get(self.intern(b"N")));
        normal.is_some_and(|normal| self.stream_named(normal).is_none())
    }

    /// Writes `look` under `numbers` and as the `/AP` of `annotation`.
    fn write_look(&mut self, annotation: &mut Dict, look: Look, numbers: &mut Numbers) {
        let mut appearances = Dict::new();
        let shown = match look {
            Look::Stands => return,
            // Table 168 requires the normal one.
            Look::Drawn(None, ..) => Vec::new(),
            Look::Drawn(Some(Appearance { normal, rollover }), turned, mut beside) => {
                beside.retain(|shown| shown.kind != AppearanceKind::Rollover || rollover.is_none());
                for (kind, drawn) in [
                    (AppearanceKind::Normal, Some(normal)),
                    (AppearanceKind::Rollover, rollover),
                ] {
                    let Some(mut drawn) = drawn else {
                        continue;
                    };
                    if let Some(turned) = &turned {
                        turned.stand(self, &mut drawn.form);
                    }
                    let form = self.write_drawn(drawn, turned.is_some(), numbers);
                    numbers.drawn.push(form.num);
                    appearances.insert(self.intern(kind.key()), Object::Ref(form));
                }
                beside
            }
            Look::Framed(shown) => shown,
        };
        let mut pictures = BTreeMap::new();
        for Shown {
            kind,
            state,
            picture,
            frame,
        } in shown
        {
            let form = match frame {
                Some(frame) => {
                    let painted = pictures.get(&picture).copied();
                    let painted =
                        painted.unwrap_or_else(|| self.painted_for(picture, &frame, numbers));
                    pictures.insert(picture, painted);
                    self.write_frame(painted, &frame, numbers)
                }
                None => picture,
            };
            let (key, form) = (self.intern(kind.key()), Object::Ref(form));
            let value = match state {
                Some(state) => {
                    let mut states = self.states_of(&appearances, key).unwrap_or_default();
                    states.insert(state, form);
                    Object::Dict(states)
                }
                None => form,
            };
            appearances.insert(key, value);
        }
        let key = self.intern(b"AP");
        if appearances.is_empty() {
            *annotation = without(annotation, key);
        } else {
            annotation.insert(key, Object::Dict(appearances));
        }
    }

    /// What the content of `frame` draws `picture` by: that, or the copy it takes
    /// ([`DocumentEditor::painted`]), which is the annotation's own and goes with it.
    pub(super) fn painted_for(
        &mut self,
        picture: ObjRef,
        frame: &Frame,
        numbers: &mut Numbers,
    ) -> ObjRef {
        let painted = self.painted(picture, frame.placed, frame.rect, false);
        let copy = painted.filter(|painted| *painted != picture);
        numbers.used.extend(copy.map(|copy| copy.num));
        painted.unwrap_or(picture)
    }

    /// Writes `frame` round the form `painted`, under `numbers`.
    pub(super) fn write_frame(
        &mut self,
        painted: ObjRef,
        frame: &Frame,
        numbers: &mut Numbers,
    ) -> ObjRef {
        let frame = frame.of(self, painted);
        let form = numbers.next(self);
        self.put_stream_stated(form, frame);
        form
    }

    /// Writes `drawn` under `numbers`, its form as the numbers in it are where they are
    /// `stated` ([`DocumentEditor::put_stated`]): those of a matrix that turns one are of
    /// more use than its coordinates' six decimals are.
    fn write_drawn(&mut self, drawn: Drawn, stated: bool, numbers: &mut Numbers) -> ObjRef {
        let Drawn { mut form, objects } = drawn;
        let own: BTreeMap<ObjRef, ObjRef> = objects
            .iter()
            .map(|(before, _)| (*before, numbers.next(self)))
            .collect();
        for (before, mut object) in objects {
            match &mut object {
                Written::Object(object) => redirect(object, &own),
                Written::Stream(stream) => redirect_all(&mut stream.dict, &own),
            }
            let after = own.get(&before).copied().unwrap_or(before);
            match object {
                Written::Object(object) => self.put(after, object),
                Written::Stream(stream) => self.put_stream(after, stream),
            }
        }
        redirect_all(&mut form.dict, &own);
        let written = numbers.next(self);
        if stated {
            self.put_stream_stated(written, form);
        } else {
            self.put_stream(written, form);
        }
        written
    }
}

#[cfg(test)]
pub(super) mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::appearance::tests::{form_doc, parsed};
    use crate::doc::CosDocument;
    use crate::pages::Rect;
    use crate::write::WriteOptions;
    #[cfg(feature = "cmap-predefined")]
    use crate::write::{StreamData, WriteMode};
    use crate::written_support::authored;

    /// A page with nothing on it, and `objects` from the fourth on.
    pub(crate) fn editor(objects: &[&str]) -> (Arc<CosDocument>, DocumentEditor) {
        let doc = Arc::new(form_doc("", objects));
        (Arc::clone(&doc), DocumentEditor::new(doc))
    }

    /// A form a hundred by fifty that somebody else drew.
    pub(crate) const THEIRS: &str =
        "<< /Type /XObject /Subtype /Form /BBox [0 0 100 50] /Resources << >> /Length 15 >>\n\
         stream\n0 0 100 50 re f\nendstream";

    pub(crate) fn dictionary(editor: &DocumentEditor, r: ObjRef) -> Dict {
        editor.dictionary_at(r).expect("a dictionary").1
    }

    /// `/AP /N` of `r`, a stream or the one `state` names.
    pub(crate) fn normal(editor: &DocumentEditor, r: ObjRef) -> Option<ObjRef> {
        normal_form(editor, &dictionary(editor, r))
    }

    pub(crate) fn content(editor: &DocumentEditor, form: ObjRef) -> String {
        let content = editor.stream_decoded(form).expect("a form");
        String::from_utf8(content).expect("text")
    }

    /// `r` with `entries` instead of what it has under their keys, standing as it did.
    pub(crate) fn change(editor: &mut DocumentEditor, r: ObjRef, entries: &str) -> bool {
        let turned = turned(editor, &dictionary(editor, r));
        stand(editor, r, entries, turned)
    }

    pub(crate) fn stand(
        editor: &mut DocumentEditor,
        r: ObjRef,
        entries: &str,
        turned: Option<Turned>,
    ) -> bool {
        let mut dict = dictionary(editor, r);
        let entries = parsed(&editor.doc, &format!("<< {entries} >>"));
        for (key, value) in entries.iter() {
            dict.insert(*key, value.clone());
        }
        editor.update_annotation(r, dict, turned)
    }

    pub(crate) fn add(editor: &mut DocumentEditor, annotation: &str) -> ObjRef {
        let annotation = parsed(&editor.doc, annotation);
        let added = editor.add_annotation_stated(0, annotation, None);
        added.expect("there is a page")
    }

    pub(crate) const SQUARE: &str =
        "<< /Type /Annot /Subtype /Square /Rect [10 10 110 60] /C [1 0 0] >>";

    /// A look takes the place of the one before it, however many objects either is, and
    /// nothing is left in the file of any but the last.
    #[cfg(feature = "cmap-predefined")]
    #[test]
    fn a_look_is_written_over_the_one_before() {
        let (_, mut editor) = editor(&[]);
        let square = add(&mut editor, SQUARE);
        let numbers = editor.changed_numbers();
        for width in 2..9 {
            assert!(change(
                &mut editor,
                square,
                &format!("/BS << /W {width} >>")
            ));
            assert_eq!(editor.changed_numbers(), numbers);
            let form = normal(&editor, square).expect("it is drawn");
            assert!(content(&editor, form).contains(&format!("\n{width} w\n")));
        }

        // Latin and Han are in two fonts the look has of its own, of five objects.
        let note = add(
            &mut editor,
            "<< /Type /Annot /Subtype /FreeText /Rect [10 70 190 120] /DA (/Helv 9 Tf 0 g) \
             /Contents (A) >>",
        );
        let plain = editor.changed_numbers().len();
        assert!(change(&mut editor, note, "/Contents <FEFF00414E2D>"));
        let most = editor.changed_numbers();
        assert!(most.len() > plain, "{most:?}");
        for _ in 0..3 {
            assert!(change(&mut editor, note, "/Contents (A)"));
            assert_eq!(editor.changed_numbers().len(), plain);
            assert!(change(&mut editor, note, "/Contents <FEFF00414E2D>"));
            assert_eq!(editor.changed_numbers(), most);
        }
        // What one gives up another takes.
        assert!(change(&mut editor, note, "/Contents (A)"));
        let stamp = add(
            &mut editor,
            "<< /Type /Annot /Subtype /Stamp /Rect [10 130 90 160] >>",
        );
        assert!(most.contains(&normal(&editor, stamp).expect("it is drawn").num));

        // Nothing that is drawn of it, and then again something.
        assert!(change(&mut editor, square, "/C null"));
        assert_eq!(normal(&editor, square), None);
        assert!(!dictionary(&editor, square).contains_key(editor.intern(b"AP")));
        assert!(change(&mut editor, square, "/C [0 1 0]"));
        assert!(normal(&editor, square).is_some());

        let count = |garbage_collect| {
            let saved = editor.save(&WriteOptions {
                mode: WriteMode::Rewrite,
                garbage_collect,
                ..WriteOptions::default()
            });
            let saved = authored("annotations changed time and again", saved);
            saved.xref().iter().count()
        };
        assert_eq!(
            count(false),
            count(true),
            "nothing is in it that nothing names"
        );
    }

    /// An appearance stays the object it is where its annotation is moved, or is changed
    /// in what no one sees: 12.5.5 puts it where `/Rect` is.
    #[test]
    fn what_no_look_shows_changes_none() {
        let (_, mut editor) = editor(&[THEIRS]);
        let ours = add(&mut editor, SQUARE);
        let theirs = add(
            &mut editor,
            "<< /Type /Annot /Subtype /Square /Rect [10 10 110 60] /C [1 0 0] \
             /AP << /N 4 0 R >> >>",
        );
        for r in [ours, theirs] {
            let form = normal(&editor, r).expect("it has one");
            let drawn = content(&editor, form);
            for entries in [
                "/T (Somebody)",
                "/Rect [30 40 130 90]",
                "/BM /Multiply /F 6",
            ] {
                assert!(change(&mut editor, r, entries));
                assert_eq!(normal(&editor, r), Some(form), "{entries}");
                assert_eq!(content(&editor, form), drawn, "{entries}");
            }
        }
        // One that has no appearance is given none for that either.
        let link = add(
            &mut editor,
            "<< /Type /Annot /Subtype /Link /Rect [0 0 9 9] >>",
        );
        assert!(change(&mut editor, link, "/Rect [1 1 9 9] /H /N"));
        assert_eq!(normal(&editor, link), None);
    }

    /// Somebody else's picture of an annotation is kept until the annotation is one that
    /// it is no picture of: how large an icon is and what colour a stamp is are its own to
    /// say, and a poster is a picture whatever the dictionary says. The picture itself is
    /// never written to.
    #[test]
    fn somebody_elses_picture_stands_for_as_long_as_it_is_one() {
        for (subtype, kept, gone) in [
            ("Square", "/T (A)", "/C [0 0 1]"),
            ("Square", "/Rect [20 20 120 70]", "/Rect [10 10 110 61]"),
            ("Text", "/Rect [10 10 30 30]", "/C [0 0 1]"),
            ("Text", "/Contents (A) /Open true", "/Name /Key"),
            ("Stamp", "/C [0 0 1] /Rect [10 10 30 30]", "/Name /Final"),
        ] {
            let (_, mut editor) = editor(&[THEIRS]);
            let annotation = format!(
                "<< /Type /Annot /Subtype /{subtype} /Rect [10 10 110 60] /C [1 0 0] \
                 /AP << /N 4 0 R /D << /On 4 0 R >> >> /AS /On >>"
            );
            let r = add(&mut editor, &annotation);
            let theirs = ObjRef::new(4, 0);
            assert!(change(&mut editor, r, kept), "{subtype}: {kept}");
            assert_eq!(normal(&editor, r), Some(theirs), "{subtype}: {kept}");
            assert!(change(&mut editor, r, gone), "{subtype}: {gone}");
            let drawn = normal(&editor, r).expect("it is drawn");
            assert_ne!(drawn, theirs, "{subtype}: {gone}");
            // What is drawn is the annotation as it is now, and only that.
            let dict = dictionary(&editor, r);
            let appearances = dict.get_dict(editor.intern(b"AP")).expect("an appearance");
            assert_eq!(appearances.len(), 1, "{subtype}: {gone}");
            assert!(!editor.changed_numbers().contains(&4));
        }
        for subtype in [
            "Movie",
            "Screen",
            "Watermark",
            "PrinterMark",
            "3D",
            "RichMedia",
        ] {
            let (_, mut editor) = editor(&[THEIRS]);
            let annotation = format!(
                "<< /Type /Annot /Subtype /{subtype} /Rect [10 10 110 60] /AP << /N 4 0 R >> >>"
            );
            let r = add(&mut editor, &annotation);
            let everything = "/C [0 0 1] /Rect [0 0 9 9] /Contents (A) /MN /B /BS << /W 9 >>";
            assert!(change(&mut editor, r, everything), "{subtype}");
            assert_eq!(normal(&editor, r), Some(ObjRef::new(4, 0)), "{subtype}");
        }
    }

    /// A look the file came with is this engine's where it is what that draws: changed
    /// after it was saved and opened again, a stamp is drawn anew in its new colour,
    /// which somebody else's picture of one would not be.
    #[test]
    fn a_look_is_known_in_a_file_that_was_saved() {
        let (_, mut editor) = editor(&[]);
        let stamp = add(
            &mut editor,
            "<< /Type /Annot /Subtype /Stamp /Rect [10.3 10.7 90.1 40.9] /Name /Sold >>",
        );
        let saved = authored("a stamp", editor.save(&WriteOptions::default()));
        let mut editor = DocumentEditor::new(Arc::new(saved));
        // Moved first, by somebody who changed the `/Rect` alone.
        let mut dict = dictionary(&editor, stamp);
        dict.insert(
            editor.intern(b"Rect"),
            parsed(&editor.doc, "<< /R [21.4 0.1 101.2 30.3] >>")
                .get(editor.intern(b"R"))
                .expect("a rectangle")
                .clone(),
        );
        editor.put_stated(stamp, Object::Dict(dict));
        let form = normal(&editor, stamp).expect("it is drawn");
        assert!(change(&mut editor, stamp, "/C [0 0.5 0]"));
        let anew = normal(&editor, stamp).expect("it is drawn");
        assert_ne!(anew, form);
        assert!(content(&editor, anew).starts_with("0 0.5 0 RG\n"));
    }

    /// What somebody else refers to, or has written, is not this editor's to write over,
    /// nor what that is drawn with; nor is the look an annotation's caller has given it.
    #[cfg(feature = "cmap-predefined")]
    #[test]
    fn a_look_that_somebody_has_is_left_to_them() {
        let (_, mut editor) = editor(&[THEIRS]);
        let red = |editor: &DocumentEditor, form| content(editor, form).contains("1 0 0 RG");

        // One that another annotation shows too.
        let square = add(&mut editor, SQUARE);
        let shared = normal(&editor, square).expect("it is drawn");
        let other = editor.allocate();
        let dict = dictionary(&editor, square);
        editor.put_stated(other, Object::Dict(dict));
        assert!(change(&mut editor, square, "/C [0 0 1]"));
        assert!(red(&editor, shared));
        assert_eq!(normal(&editor, other), Some(shared));
        assert_ne!(normal(&editor, square), Some(shared));

        // One whose stream is another since.
        let square = add(&mut editor, SQUARE);
        let form = normal(&editor, square).expect("it is drawn");
        let theirs = StreamData {
            dict: parsed(&editor.doc, "<< /Subtype /Form /BBox [0 0 100 50] >>"),
            data: b"1 0 0 RG 0 0 100 50 re S".to_vec(),
        };
        editor.put_stream(form, theirs);
        assert!(change(&mut editor, square, "/T (A)"));
        assert_eq!(normal(&editor, square), Some(form));
        assert!(change(&mut editor, square, "/C [0 0 1]"));
        assert!(red(&editor, form));
        assert_ne!(normal(&editor, square), Some(form));

        // What a form that is shared is drawn with is shared with it.
        let note = add(
            &mut editor,
            "<< /Type /Annot /Subtype /FreeText /Rect [10 70 190 120] /DA (/Helv 9 Tf 0 g) \
             /Contents <FEFF00414E2D> >>",
        );
        let form = normal(&editor, note).expect("it is drawn");
        let holder = editor.allocate();
        editor.put(holder, Object::Array(vec![Object::Ref(form)]));
        let before = editor.changed_numbers();
        assert!(change(&mut editor, note, "/Contents (A)"));
        assert!(before
            .iter()
            .all(|num| editor.changed_numbers().contains(num)));

        // The caller's own, which has a part of what was drawn.
        let square = add(&mut editor, SQUARE);
        let drawn = normal(&editor, square).expect("it is drawn");
        let mut dict = dictionary(&editor, square);
        let mut own = parsed(&editor.doc, "<< /N 4 0 R >>");
        own.insert(editor.intern(b"D"), Object::Ref(drawn));
        dict.insert(editor.intern(b"AP"), Object::Dict(own.clone()));
        dict.insert(editor.intern(b"C"), Object::Array(Vec::new()));
        assert!(editor.update_annotation(square, dict, None));
        assert!(red(&editor, drawn));
        let after = dictionary(&editor, square);
        assert_eq!(after.get_dict(editor.intern(b"AP")), Some(&own));
    }

    /// An editor put back as it was has the looks it had, and writes over them as before.
    #[test]
    fn a_rollback_puts_the_looks_back() {
        let (_, mut editor) = editor(&[]);
        let square = add(&mut editor, SQUARE);
        let form = normal(&editor, square).expect("it is drawn");
        let was = (editor.changed_numbers(), content(&editor, form));
        let undone: Result<(), ()> = editor.transaction(|editor| {
            assert!(change(editor, square, "/C null"));
            add(editor, SQUARE);
            Err(())
        });
        assert_eq!(undone, Err(()));
        assert_eq!((editor.changed_numbers(), content(&editor, form)), was);
        assert!(change(&mut editor, square, "/C [0 0 1]"));
        assert_eq!(editor.changed_numbers(), was.0);
        assert!(content(&editor, form).contains("0 0 1 RG"));
    }

    pub(crate) fn quarter(rect: [f64; 4]) -> Turned {
        let [x0, y0, x1, y1] = rect;
        Turned {
            rect: Rect { x0, y0, x1, y1 },
            cos: 0.0,
            sin: 1.0,
        }
    }

    fn rect_in(editor: &DocumentEditor, r: ObjRef) -> [f64; 4] {
        let rect = rect_of(editor, &dictionary(editor, r)).expect("a rectangle");
        [rect.x0, rect.y0, rect.x1, rect.y1]
    }

    /// An annotation is stood turned by its appearance's matrix: one this engine draws is
    /// drawn in its box, and somebody else's picture is shown by a form round it, which
    /// goes when it stands upright again.
    #[test]
    fn an_annotation_is_turned_and_turned_back() {
        let (_, mut editor) = editor(&[THEIRS]);
        let ours = add(&mut editor, SQUARE);
        let theirs = add(
            &mut editor,
            "<< /Type /Annot /Subtype /Stamp /Rect [10 10 110 60] \
             /AP << /N << /On 4 0 R /Off 4 0 R >> /R 4 0 R >> /AS /On >>",
        );
        let picture = ObjRef::new(4, 0);
        let numbers = editor.changed_numbers();
        let form = normal(&editor, ours).expect("it is drawn");
        let turn = quarter([10.0, 10.0, 110.0, 60.0]);
        for r in [ours, theirs] {
            assert!(stand(&mut editor, r, "/T (A)", Some(turn)));
            assert_eq!(rect_in(&editor, r), [35.0, -15.0, 85.0, 85.0]);
            assert_eq!(turned(&editor, &dictionary(&editor, r)), Some(turn));
        }
        // The square is drawn as it was, and stood by its matrix.
        assert_eq!(normal(&editor, ours), Some(form));
        assert!(content(&editor, form).contains("10.5 10.5 99 49 re"));
        // A frame for each stream there is, the states as they were.
        let dict = dictionary(&editor, theirs);
        let appearances = dict.get_dict(editor.intern(b"AP")).expect("an appearance");
        let states = appearances.get_dict(editor.intern(b"N")).expect("states");
        assert_eq!((appearances.len(), states.len()), (2, 2));
        let frame = normal(&editor, theirs).expect("a frame");
        assert_eq!(
            Art::framed(&editor, frame).map(|art| art.form()),
            Some(picture)
        );
        assert_eq!(editor.changed_numbers().len(), numbers.len() + 3);

        // Moved as it stands, neither is drawn again.
        let moved = quarter([20.0, 30.0, 120.0, 80.0]);
        let held = [ours, theirs].map(|r| normal(&editor, r));
        for r in [ours, theirs] {
            assert!(stand(&mut editor, r, "", Some(moved)));
            assert_eq!(turned(&editor, &dictionary(&editor, r)), Some(moved));
        }
        assert_eq!([ours, theirs].map(|r| normal(&editor, r)), held);

        for r in [ours, theirs] {
            assert!(stand(&mut editor, r, "/Rect [20 30 120 80]", None));
            assert_eq!(turned(&editor, &dictionary(&editor, r)), None);
        }
        assert_eq!(normal(&editor, theirs), Some(picture));
        assert_eq!(editor.changed_numbers(), numbers);
    }

    /// A picture whose stream does not say that it is a form, or that it needs nothing of
    /// what draws it, is shown by a copy that does, one for all the states it is, and that
    /// is what is turned from then on.
    #[test]
    fn a_picture_that_is_no_form_is_shown_by_one_that_is() {
        for unsaid in ["/Subtype /Form ", "/Resources << >> "] {
            shown_by_a_copy(&THEIRS.replace(unsaid, ""));
        }
    }

    fn shown_by_a_copy(bare: &str) {
        let (_, mut editor) = editor(&[bare]);
        let stamp = add(
            &mut editor,
            "<< /Type /Annot /Subtype /Stamp /Rect [10 10 110 60] \
             /AP << /N << /On 4 0 R /Off 4 0 R >> >> /AS /On >>",
        );
        let shown = |editor: &DocumentEditor| {
            let dict = dictionary(editor, stamp);
            let appearances = dict.get_dict(editor.intern(b"AP")).expect("an appearance");
            let states = appearances.get_dict(editor.intern(b"N")).expect("states");
            let pictures = states.iter().map(|(_, state)| {
                let frame = state.as_objref().expect("a stream");
                Art::framed(editor, frame).map(|art| art.form())
            });
            pictures.collect::<Vec<_>>()
        };
        let turn = quarter([10.0, 10.0, 110.0, 60.0]);
        assert!(stand(&mut editor, stamp, "", Some(turn)));
        let pictures = shown(&editor);
        let copy = pictures[0].expect("a picture in a frame");
        assert_eq!(pictures, [Some(copy); 2]);
        assert_ne!(copy.num, 4);
        assert_eq!(content(&editor, copy), content(&editor, ObjRef::new(4, 0)));
        let object = editor.get(copy).expect("the copy");
        let object = object.as_dict().expect("a form");
        let kind = object.get_name(Name::SUBTYPE);
        assert_eq!(kind, Some(editor.intern(b"Form")));
        assert_eq!(object.get_dict(Name::RESOURCES), Some(&Dict::new()));

        let numbers = editor.changed_numbers();
        let further = Turned {
            cos: -1.0,
            sin: 0.0,
            ..turn
        };
        assert!(stand(&mut editor, stamp, "", Some(further)));
        assert_eq!(shown(&editor), pictures);
        assert_eq!(editor.changed_numbers(), numbers);
    }

    /// Where nothing can hold a turn, nothing is changed: a line stands where its points
    /// are, and a stamp that is a picture nobody gave has nothing to show.
    #[test]
    fn a_turn_nothing_can_hold_is_refused() {
        let (_, mut editor) = editor(&[THEIRS]);
        let turn = Some(quarter([10.0, 10.0, 110.0, 60.0]));
        for annotation in [
            "<< /Subtype /Line /L [10 10 50 50] /Rect [9 9 51 51] >>",
            "<< /Subtype /Stamp /IT /StampImage /Rect [10 10 50 50] >>",
            "<< /Subtype /Widget /Rect [10 10 50 50] /AP << /N 4 0 R >> >>",
            "<< /Subtype /Own /Rect [10 10 50 50] >>",
            "<< /Subtype /Square /C null /Rect [10 10 50 50] >>",
        ] {
            let dict = parsed(&editor.doc, annotation);
            let before = editor.changed_numbers();
            assert_eq!(
                editor.add_annotation_stated(0, dict, turn),
                None,
                "{annotation}"
            );
            assert_eq!(editor.changed_numbers(), before, "{annotation}");
            let r = add(&mut editor, annotation);
            let was = dictionary(&editor, r);
            assert!(!stand(&mut editor, r, "/T (A)", turn), "{annotation}");
            assert_eq!(dictionary(&editor, r), was, "{annotation}");
        }
        // Nor can one that has stood turned be made one its points place.
        let stamp = add(
            &mut editor,
            "<< /Subtype /Stamp /Rect [10 10 50 50] /AP << /N 4 0 R >> >>",
        );
        assert!(stand(&mut editor, stamp, "", turn));
        let was = dictionary(&editor, stamp);
        let line = "/Subtype /Line /L [10 10 50 50]";
        assert!(!change(&mut editor, stamp, line));
        assert_eq!(dictionary(&editor, stamp), was);
        assert!(!editor.update_annotation(ObjRef::new(99, 0), Dict::new(), None));
        assert!(!editor.update_annotation(ObjRef::new(4, 0), Dict::new(), None));
    }

    /// A file that turns an appearance by a matrix of a few decimals, in a rectangle of
    /// whole units, is not told better: neither is written again for an entry that says
    /// nothing of either.
    #[test]
    fn a_turn_is_left_in_the_numbers_a_file_says_it_by() {
        let theirs = THEIRS.replace("/Length", "/Matrix [0.71 0.7 -0.7 0.71 0 0] /Length");
        let (_, mut editor) = editor(&[&theirs]);
        let stamp = add(
            &mut editor,
            "<< /Subtype /Stamp /Rect [10 10 116 115] /AP << /N 4 0 R >> >>",
        );
        let was = dictionary(&editor, stamp);
        assert_eq!(normal(&editor, stamp), Some(ObjRef::new(4, 0)));
        let stood = turned(&editor, &was).expect("it is turned");
        assert!((stood.around().x1 - 116.0).abs() > 1e-6, "{stood:?}");
        assert!(change(&mut editor, stamp, "/T (A)"));
        let now = dictionary(&editor, stamp);
        for key in [b"Rect", &b"AP"[..]] {
            let key = editor.intern(key);
            assert_eq!(now.get(key), was.get(key));
        }
    }

    /// A stamp that is an image is drawn again with it, which its dictionary does not
    /// name.
    #[test]
    fn an_image_stamp_keeps_its_image() {
        let image = "<< /Type /XObject /Subtype /Image /Width 200 /Height 100 \
                     /ColorSpace /DeviceGray /BitsPerComponent 1 /Length 1 >>\n\
                     stream\n0\nendstream";
        let (_, mut editor) = editor(&[image]);
        let stamp = parsed(&editor.doc, "<< /Subtype /Stamp /Rect [0 0 100 100] >>");
        let stamp = editor.add_image_stamp(0, stamp, ObjRef::new(4, 0));
        let stamp = stamp.expect("it is a stamp");
        let numbers = editor.changed_numbers();
        assert!(change(&mut editor, stamp, "/Rect [0 0 200 200] /C [1 0 0]"));
        assert_eq!(editor.changed_numbers(), numbers);
        let form = normal(&editor, stamp).expect("it is drawn");
        let drawn = content(&editor, form);
        assert!(
            drawn.contains("200 0 0 100 0 50 cm") && drawn.contains("1 0 0 rg"),
            "{drawn}"
        );
        let turn = quarter([0.0, 0.0, 200.0, 200.0]);
        assert!(stand(&mut editor, stamp, "", Some(turn)));
        assert_eq!(normal(&editor, stamp), Some(form));
        assert_eq!(content(&editor, form), drawn);
    }

    /// An annotation the page holds in place is made an object, where it was in the list;
    /// one that is an object already is that.
    #[test]
    fn an_annotation_in_place_is_made_an_object() {
        let (_, mut editor) = editor(&[THEIRS]);
        let list = "[<< /Subtype /Square /Rect [0.123456789 0 9 9] >> 4 0 R 7]";
        let page = parsed(
            &editor.doc,
            &format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Annots {list} >>"),
        );
        editor.put(ObjRef::new(3, 0), Object::Dict(page));
        let square = editor.annotation_object(0, 0).expect("a dictionary");
        assert_eq!(editor.annotation_object(0, 0), Some(square));
        let kind = dictionary(&editor, square).get_name(editor.intern(b"Subtype"));
        assert_eq!(kind, Some(editor.intern(b"Square")));
        for (page, index) in [(0, 1), (0, 2), (0, 3), (1, 0)] {
            assert_eq!(
                editor.annotation_object(page, index),
                None,
                "{page} {index}"
            );
        }
        assert!(change(&mut editor, square, "/C [1 0 0]"));
        assert!(normal(&editor, square).is_some());
    }
}
