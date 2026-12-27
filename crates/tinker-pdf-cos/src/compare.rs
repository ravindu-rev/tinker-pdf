//! Whether two values say the same, in one document or in two.
//!
//! What is compared is what the values mean and not how a file writes them:
//! 1 and 1.0 are one number (7.3.3), a string is its bytes however it is
//! spelled, a dictionary is its entries in any order with one whose value is
//! null left out (7.3.7), and a stream is its dictionary and what its filters
//! undo to. A reference is what it names, so a value written in place and the
//! same value behind a reference are alike, and two graphs are the same when
//! no path through both ends at a difference — a graph that comes round to
//! itself among them.
//!
//! **Each pair of containers is joined once.** Two that are being compared are
//! taken to be the same from then on, and meeting them again, or any two
//! joined through others, asks nothing: a difference between them is found
//! where they first met. Every joining makes one class of two, so there are
//! fewer of them than there are containers in the two graphs, which bounds
//! the whole comparison by the size of both, whatever their cycles.
//!
//! **Two revisions of one file are compared by number** ([`ByNumber`]). An
//! object is its number there, so a reference to one number is alike on both
//! sides and what that object has become is a change of its own, not one of
//! everything that names it; only a reference that has moved to another number
//! is followed, to ask whether what it names now is what it named.

use core::ops::Range;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use tinker_pdf_crypto::sha2::sha256;

use crate::doc::CosDocument;
use crate::edit::{DocumentEditor, PathStep};
use crate::limits;
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};
use crate::resolve::Resolve;
use crate::source::Missed;

/// Where two values part, as [`CosDocument::difference`] finds it.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     CosDocument, Difference, DocumentBuilder, DocumentEditor, EntryHolder, Object,
/// #     ObjectPath,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let document = Arc::new(CosDocument::open(builder.finish())?);
/// # let mut editor = DocumentEditor::new(Arc::clone(&document));
/// # let page = editor.page_ref(0).ok_or("no page")?;
/// # editor.set_crop_box(0, 0.0, 0.0, 100.0, 100.0);
/// // A page as an editor has it and as the file does.
/// let page = Object::Ref(page);
/// let found: Difference = editor.difference(&page, &document, &page).ok_or("they are alike")?;
/// let holder = found.left.map_or(EntryHolder::Trailer, EntryHolder::Object);
/// let steps = found.path;
/// assert!(ObjectPath { holder, steps }.text().ends_with("/CropBox"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Difference {
    /// The steps from the two values compared to where they part, which are
    /// the same on both sides, references followed as they come.
    pub path: Vec<PathStep>,
    /// The object it is in on the left side; `None` where no reference led
    /// away from the value given.
    pub left: Option<ObjRef>,
    /// The object it is in on the right side.
    pub right: Option<ObjRef>,
    /// How they part there.
    pub kind: DifferenceKind,
}

/// How two values part at a place.
///
/// ```
/// # use tinker_pdf_cos::{CosDocument, DifferenceKind, DocumentBuilder, Object};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let document = CosDocument::open(builder.finish())?;
/// let numbers = |all: &[i64]| Object::Array(all.iter().copied().map(Object::Int).collect());
/// let kind = |left: &[i64], right: &[i64]| {
///     let found = document.difference(&numbers(left), &document, &numbers(right));
///     found.map(|found| found.kind)
/// };
/// assert_eq!(kind(&[1, 2, 3], &[1, 2, 3]), None);
/// assert_eq!(kind(&[1, 2, 3], &[1, 5, 3]), Some(DifferenceKind::Value));
/// assert_eq!(kind(&[1, 2, 3], &[1, 2]), Some(DifferenceKind::OnlyLeft));
/// assert_eq!(kind(&[1], &[1, 2]), Some(DifferenceKind::OnlyRight));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DifferenceKind {
    /// The path's last step finds a value on the left side alone: a key the
    /// right side's dictionary does not have, or a position past its array's
    /// end.
    OnlyLeft,
    /// The path's last step finds a value on the right side alone.
    OnlyRight,
    /// Both sides have a value there, and not the same one.
    Value,
    /// Two streams there have the same dictionary, and data that is not the
    /// same, or that could not be read to say.
    Data,
}

impl CosDocument {
    /// Where `ours`, a value of this document, and `theirs`, one of `other`,
    /// first part, or `None` where they say the same.
    ///
    /// The two are compared by what they mean, references followed, however
    /// each document writes it (7.3): the order of a dictionary's keys, how a
    /// string or a number is spelled, whether a value stands in place or
    /// behind a reference, and which filters hold a stream's data are no
    /// differences. The one reported is the nearest to where the comparison
    /// started, by the references between.
    ///
    /// A stream's data is compared as its filters undo it, and where they
    /// cannot be undone exactly — an image's codec, damage — as it is stored.
    /// Give a stream by its reference: one given as itself does not say where
    /// its data is, and is alike to none.
    ///
    /// A graph is compared whole: a page names its parent, so two pages are
    /// alike only in documents whose page trees are.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     CosDocument, DocumentBuilder, DocumentEditor, Name, ObjectSyntax, WriteOptions,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |page| page.raw(b"0 0 100 50 re f"));
    /// # let document = CosDocument::open(builder.finish())?;
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(document.bytes())?));
    /// // Written again in other words, and compressed.
    /// let syntax = ObjectSyntax::Compact;
    /// let options = WriteOptions { compress: true, syntax, ..WriteOptions::default() };
    /// let saved = CosDocument::open(editor.save(&options))?;
    /// let root = |document: &CosDocument| document.trailer().get(Name::ROOT).cloned();
    /// let (ours, theirs) = (root(&document).ok_or("no root")?, root(&saved).ok_or("no root")?);
    /// assert_eq!(document.difference(&ours, &saved, &theirs), None);
    ///
    /// // And with a page that is turned.
    /// editor.rotate_page(0, 90);
    /// let turned = CosDocument::open(editor.save(&options))?;
    /// assert!(document.difference(&ours, &turned, &theirs).is_some());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn difference(
        &self,
        ours: &Object,
        other: &CosDocument,
        theirs: &Object,
    ) -> Option<Difference> {
        difference(self, ours, other, theirs)
    }
}

impl DocumentEditor {
    /// Where `ours`, a value as this editor has it, and `theirs`, one of
    /// `other`, first part, as [`CosDocument::difference`] finds it.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor, Name};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let document = Arc::new(CosDocument::open(builder.finish())?);
    /// let mut editor = DocumentEditor::new(Arc::clone(&document));
    /// let root = document.trailer().get(Name::ROOT).ok_or("no root")?;
    /// editor.rotate_page(0, 90);
    /// assert!(editor.difference(root, &document, root).is_some());
    /// // Turned back, the document says what it did.
    /// editor.set_entry("/Root/Pages/Kids/0/Rotate", tinker_pdf_cos::Object::Null)?;
    /// assert_eq!(editor.difference(root, &document, root), None);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn difference(
        &self,
        ours: &Object,
        other: &CosDocument,
        theirs: &Object,
    ) -> Option<Difference> {
        difference(self, ours, other, theirs)
    }

    /// Whether `ours`, a value as this editor has it, and `theirs`, one of
    /// `other`, say the same ([`DocumentEditor::difference`]) and lead to
    /// nothing that is `apart`: an object of this editor's (`true`) or of the
    /// other's that is like none, whatever it says. A page is one, where the
    /// two documents are being joined and each keeps its own.
    ///
    /// It costs what two revisions' comparison does, a unit a byte and a few a
    /// value, and ends with `fuel`: what has not been compared to the end is
    /// not known to be alike.
    ///
    /// Plumbing, hidden as [`DocumentEditor::record_copy`] is and for its
    /// reason: the facade's merge asks it of what two documents have under one
    /// name.
    #[doc(hidden)]
    #[must_use]
    pub fn is_alike(
        &self,
        ours: &Object,
        other: &CosDocument,
        theirs: &Object,
        apart: &dyn Fn(bool, ObjRef) -> bool,
        fuel: &mut u64,
    ) -> bool {
        if *fuel == 0 {
            return false;
        }
        let sides = Sides::of(self, other, false);
        sides.fuel.set(*fuel);
        let found = sides.whole(ours, theirs, false, |one, two| {
            let one = one.object().is_some_and(|r| apart(true, r));
            one || two.object().is_some_and(|r| apart(false, r))
        });
        *fuel = sides.fuel.get();
        found.is_none() && *fuel > 0
    }

    /// The values that this editor has, to be held against those of `other`, a revision of
    /// the document that it edits, for `fuel` in all, spent as
    /// [`DocumentEditor::is_alike`] spends it.
    ///
    /// Plumbing, hidden as [`DocumentEditor::record_copy`] is and for its reason: the facade
    /// asks it which annotations of a document are not as they were.
    #[doc(hidden)]
    #[must_use]
    pub fn held_to<'v>(&'v self, other: &'v CosDocument, fuel: u64) -> HeldTo<'v> {
        let sides = Sides {
            one_key: self.document().encrypt_params() == other.encrypt_params(),
            ..Sides::of(self, other, false)
        };
        sides.fuel.set(fuel);
        HeldTo {
            sides,
            alike: HashSet::new(),
            unlike: HashSet::new(),
        }
    }
}

/// The values of an editor held against those of a revision of its document, pair after pair
/// ([`DocumentEditor::held_to`]): what was found alike once is not gone through again, nor what
/// was found not to be, however many of them lead to it.
#[doc(hidden)]
pub struct HeldTo<'v> {
    sides: Sides<'v, DocumentEditor, CosDocument>,
    /// Places found to be the same, with every pair they lead to.
    alike: HashSet<(Place, Place)>,
    /// Objects that two values were found to part in.
    unlike: HashSet<(Place, Place)>,
}

impl HeldTo<'_> {
    /// Whether `ours`, a value of the editor's, and `theirs`, one of the revision's, say the
    /// same, or `None` where the fuel was spent before that was known. Of any two places that
    /// they both lead to, `known` is asked first, with the object that each is where it is
    /// one: what it answers is so, whatever they say, and it answers the same of the same two
    /// each time.
    pub fn are_alike(
        &mut self,
        ours: &Object,
        theirs: &Object,
        mut known: impl FnMut(Option<ObjRef>, Option<ObjRef>) -> Option<bool>,
    ) -> Option<bool> {
        let mut met = HashSet::new();
        let (alike, unlike) = (&self.alike, &self.unlike);
        let found = self.sides.given(ours, theirs, |one, other| {
            match known(one.object(), other.object()) {
                Some(true) => return Taken::Alike,
                Some(false) => return Taken::unlike(one, other),
                None => {}
            }
            let places = (one.place(), other.place());
            if unlike.contains(&places) {
                return Taken::unlike(one, other);
            }
            match alike.contains(&places) || !met.insert(places) {
                true => Taken::Alike,
                false => Taken::New,
            }
        });
        if let Some(found) = found {
            // They part within these two objects, and so do these where no value within either
            // was held against the other.
            let numbers = [found.left, found.right].map(|own| own.map(|own| own.num));
            let is_there = |(one, other): &(Place, Place)| [one.0, other.0] == numbers;
            let mut there = met.into_iter().filter(is_there);
            if let (Some(pair), None) = (there.next(), there.next()) {
                let is_object = |place: &Place| place.0.is_some() && place.1.is_empty();
                if is_object(&pair.0) && is_object(&pair.1) {
                    self.unlike.insert(pair);
                }
            }
            return Some(false);
        }
        if self.sides.fuel.get() == 0 {
            return None;
        }
        // The two that were given are not the next that are.
        let is_kept = |(one, other): &(Place, Place)| one.0.is_some() && other.0.is_some();
        self.alike.extend(met.into_iter().filter(is_kept));
        Some(true)
    }
}

/// Two values, `path` on from `base`, that are not the same.
fn parted(base: &(Spot, Spot), path: Vec<PathStep>) -> Difference {
    Difference {
        path,
        left: base.0.holder,
        right: base.1.holder,
        kind: DifferenceKind::Value,
    }
}

/// A view that can say what a stream's stored bytes are.
pub(crate) trait Stored: Resolve {
    /// `r`'s data, decrypted and still encoded as its `/Filter` says; `None`
    /// where it is no stream or cannot be read.
    fn stored(&self, r: ObjRef) -> Option<Vec<u8>>;
    /// Where in its file `r`'s data lies, where the view has it out of a file.
    fn lies(&self, _r: ObjRef) -> Option<Range<u64>> {
        None
    }
}

impl Stored for CosDocument {
    fn stored(&self, r: ObjRef) -> Option<Vec<u8>> {
        self.stream_raw(r).ok()
    }

    fn lies(&self, r: ObjRef) -> Option<Range<u64>> {
        let object = CosDocument::get(self, r).ok()?;
        let (missed, mut sink) = (Missed::new(), self.sink());
        self.stream_range(r, object.as_stream()?, &missed, &mut sink)
    }
}

/// [`CosDocument::difference`], between any two views.
pub(crate) fn difference<L: Stored + ?Sized, R: Stored + ?Sized>(
    left: &L,
    ours: &Object,
    right: &R,
    theirs: &Object,
) -> Option<Difference> {
    let one_view = std::ptr::addr_eq(std::ptr::from_ref(left), std::ptr::from_ref(right));
    Sides::of(left, right, false).whole(ours, theirs, one_view, |_, _| false)
}

/// Two revisions of one file, compared object by object.
///
/// Two objects each like a third are like one another only while the third is
/// what it was, and here it may have changed: so what is known is kept for each
/// pair of places, and not by classes of them. A file can make as many pairs as
/// one side has objects times the other's, and ways to a difference as long as
/// it has objects, so what following references that moved and telling of all
/// differences cost together is bounded ([`ByNumber::exact`]).
pub(crate) struct ByNumber<'v> {
    sides: Sides<'v, CosDocument, CosDocument>,
    /// What is given where no object is: the trailers.
    given: (Arc<Object>, Arc<Object>),
    /// Places found to be the same, with every pair they lead to.
    alike: HashSet<(Place, Place)>,
    /// Objects found not to be, with where each pair of them first parts.
    unlike: HashMap<(u32, u32), Difference>,
    /// What is left to spend on following references that moved, and on telling
    /// of differences.
    fuel: u64,
}

impl<'v> ByNumber<'v> {
    /// `older` and `newer`, with `fuel` to follow references that moved between
    /// them by, a unit a byte, [`VALUE_FUEL`] a value and [`PAIR_FUEL`] a pair
    /// of places, and [`STEP_FUEL`] for each step to a difference.
    pub(crate) fn of(older: &'v CosDocument, newer: &'v CosDocument, fuel: u64) -> ByNumber<'v> {
        let trailer = |doc: &CosDocument| Arc::new(Object::Dict(doc.trailer().clone()));
        ByNumber {
            sides: Sides {
                one_key: older.encrypt_params() == newer.encrypt_params(),
                ..Sides::of(older, newer, true)
            },
            given: (trailer(older), trailer(newer)),
            alike: HashSet::new(),
            unlike: HashMap::new(),
            fuel,
        }
    }

    /// Whether the fuel lasted. Where it did not, a reference that moved is
    /// taken to name something else, and of an object that changed is told that
    /// it did and not where.
    pub(crate) fn exact(&self) -> bool {
        self.fuel > 0
    }

    /// Where `older`, an object of the older revision, and `newer`, one of the
    /// newer, part: every place up to [`limits::MAX_OBJECT_DIFFERENCES`], by
    /// its path.
    pub(crate) fn objects(&mut self, older: ObjRef, newer: ObjRef) -> Vec<Difference> {
        let whole = |r| Spot {
            holder: Some(r),
            inside: Vec::new(),
        };
        let base = (whole(older), whole(newer));
        let ours = load(self.sides.left, &self.given.0, &base.0);
        let theirs = load(self.sides.right, &self.given.1, &base.1);
        self.places(base, |sides, found| {
            sides.objects((Some(older), &ours), (Some(newer), &theirs), found);
        })
    }

    /// Where the two trailers part, but for the keys `apart`.
    pub(crate) fn trailers(&mut self, apart: &[Name]) -> Vec<Difference> {
        let given = self.given.clone();
        self.places(Default::default(), |sides, found| {
            if let (Object::Dict(ours), Object::Dict(theirs)) = (&*given.0, &*given.1) {
                sides.dicts(ours, theirs, apart, &mut Vec::new(), found);
            }
        })
    }

    /// Every place two values part, each at `base` on its side: those `own`
    /// finds in the values as they are written, and those the references that
    /// moved lead to.
    fn places(
        &mut self,
        base: (Spot, Spot),
        own: impl FnOnce(&Sides<'v, CosDocument, CosDocument>, &mut Found),
    ) -> Vec<Difference> {
        let mut found = Found {
            most: self.sides.right.limits().model.max_object_differences,
            ..Found::default()
        };
        // What the two are, compared once, is bounded by what they are.
        self.sides.fuel.set(u64::MAX);
        own(&self.sides, &mut found);
        let mut differences: Vec<Difference> = (found.differences.drain(..))
            .map(|(path, kind)| Difference {
                path,
                left: base.0.holder,
                right: base.1.holder,
                kind,
            })
            .collect();
        for start in found.ahead {
            if differences.len() >= found.most {
                break;
            }
            differences.extend(self.moved(&base, start));
        }
        crate::sort::by(&mut differences, |one, other| one.path.cmp(&other.path));
        let steps: usize = differences.iter().map(|found| found.path.len() + 1).sum();
        self.fuel = (self.fuel).saturating_sub(steps.saturating_mul(STEP_FUEL) as u64);
        if self.fuel == 0 && !differences.is_empty() {
            return vec![parted(&base, Vec::new())];
        }
        differences
    }

    /// Where what `start` names first parts, on from `base`.
    fn moved(&mut self, base: &(Spot, Spot), start: Ahead) -> Option<Difference> {
        if self.fuel == 0 {
            return Some(parted(base, start.0));
        }
        let steps = start.0.clone();
        let mut met: HashSet<(Place, Place)> = HashSet::new();
        let mut objects = None;
        self.sides.fuel.set(self.fuel);
        let found = (self.sides).first(&self.given, base.clone(), start, |one, other| {
            let pair = one.object().zip(other.object());
            let pair = pair.map(|(one, other)| (one.num, other.num));
            if met.is_empty() {
                objects = pair;
            }
            if let Some(found) = pair.and_then(|pair| self.unlike.get(&pair)) {
                return Taken::Unlike(found.clone());
            }
            let places = (one.place(), other.place());
            match self.alike.contains(&places) || !met.insert(places) {
                true => Taken::Alike,
                false => Taken::New,
            }
        });
        self.fuel = self.sides.fuel.get();
        match found {
            Some(found) => {
                if let Some(pair) = objects {
                    let path = found.path.get(steps.len()..).unwrap_or_default().to_vec();
                    self.unlike.insert(
                        pair,
                        Difference {
                            path,
                            ..found.clone()
                        },
                    );
                }
                Some(found)
            }
            // Not known to be alike.
            None if self.fuel == 0 => Some(parted(base, steps)),
            None => {
                self.alike.extend(met);
                None
            }
        }
    }
}

/// A place one side has come to: an object, or a value written in place in one.
#[derive(Clone, Debug, Default)]
struct Spot {
    /// The object; `None` for the value the comparison was given.
    holder: Option<ObjRef>,
    /// From there down, by where in each array the item stands and in each
    /// dictionary the entry.
    inside: Vec<usize>,
}

/// A place by what it is known again by: the object's number, and the way
/// down from it.
type Place = (Option<u32>, Vec<usize>);

impl Spot {
    /// The object this is, where it is one and not a value within one.
    fn object(&self) -> Option<ObjRef> {
        self.holder.filter(|_| self.inside.is_empty())
    }

    fn place(&self) -> Place {
        (self.holder.map(|r| r.num), self.inside.clone())
    }
}

/// What a comparison knows of two places it has come to.
enum Taken {
    /// Nothing: they are to be compared, and are the same from then on.
    New,
    /// That they are the same.
    Alike,
    /// Where they part.
    Unlike(Difference),
}

impl Taken {
    /// That `one` and `other` are not the same, whatever they say.
    fn unlike(one: &Spot, other: &Spot) -> Taken {
        Taken::Unlike(parted(&(one.clone(), other.clone()), Vec::new()))
    }
}

/// Two places met together.
#[derive(Debug)]
struct Met {
    left: Spot,
    right: Spot,
    /// Which pair led here, counted from one; none where the values given did.
    from: usize,
    /// The steps from it.
    steps: Vec<PathStep>,
}

/// The steps from the values compared to pair `at`, counted from one, and
/// `steps` on from there.
fn path_to(met: &[Met], mut at: usize, steps: Vec<PathStep>) -> Vec<PathStep> {
    let mut parts = vec![steps];
    while let Some(pair) = at.checked_sub(1).and_then(|at| met.get(at)) {
        parts.push(pair.steps.clone());
        at = pair.from;
    }
    parts.reverse();
    parts.concat()
}

/// What stands where a reference does on one side at least.
#[derive(Clone, Debug)]
enum Operand {
    /// A reference.
    Ref(ObjRef),
    /// Null.
    Null,
    /// A value written in place there, this way down ([`Spot::inside`]).
    Here(Vec<usize>),
}

impl Operand {
    /// `value`, which stands `way` down.
    fn of(value: &Object, way: impl FnOnce() -> Vec<usize>) -> Operand {
        match value {
            Object::Ref(r) => Operand::Ref(*r),
            Object::Null => Operand::Null,
            _ => Operand::Here(way()),
        }
    }
}

/// Two places not yet looked for: the steps to them, and what stands there on
/// either side.
type Ahead = (Vec<PathStep>, Operand, Operand);

/// The place `operand` names, on from `base`; `None` for null, which a
/// reference to nothing is (7.3.10).
fn spot<V: Resolve + ?Sized>(view: &V, base: &Spot, operand: Operand) -> Option<Spot> {
    match operand {
        Operand::Null => None,
        Operand::Here(way) => Some(Spot {
            holder: base.holder,
            inside: [base.inside.as_slice(), &way].concat(),
        }),
        Operand::Ref(r) => followed(view, r).map(|r| Spot {
            holder: Some(r),
            inside: Vec::new(),
        }),
    }
}

/// The object `r` leads to, through any references between; `None` for null.
fn followed<V: Resolve + ?Sized>(view: &V, mut r: ObjRef) -> Option<ObjRef> {
    for _ in 0..view.document().limits().objects.max_resolve_depth {
        match &*view.get(r).ok()? {
            Object::Ref(next) => r = *next,
            Object::Null => return None,
            _ => return Some(r),
        }
    }
    None
}

/// The object `spot` is in, or the value the comparison was given.
fn load<V: Resolve + ?Sized>(view: &V, given: &Arc<Object>, spot: &Spot) -> Arc<Object> {
    match spot.holder {
        None => Arc::clone(given),
        Some(r) => view.get(r).unwrap_or_else(|_| Arc::new(Object::Null)),
    }
}

/// The value `way` down from `value`, none of it through a reference.
fn inside<'o>(mut value: &'o Object, way: &[usize]) -> Option<&'o Object> {
    for at in way {
        value = match value.as_array() {
            Some(items) => items.get(*at)?,
            None => &value.as_dict()?.entries().get(*at)?.1,
        };
    }
    Some(value)
}

/// Which places have been taken to be the same, each class of them once
/// however many ways lead to it.
#[derive(Debug, Default)]
struct Classes {
    /// Whether both sides are one view, whose objects are then the same places
    /// on each.
    one_view: bool,
    places: HashMap<(bool, Place), usize>,
    /// Each place's class, by a place nearer its representative.
    parents: Vec<usize>,
}

impl Classes {
    /// Takes the two for the same from now on; false where they were already.
    fn join(&mut self, left: &Spot, right: &Spot) -> bool {
        let one = self.place(false, left);
        // The two values given are two, whatever view they are of.
        let of_left = self.one_view && right.holder.is_some();
        let other = self.place(!of_left, right);
        let (one, other) = (self.class(one), self.class(other));
        if let Some(parent) = self.parents.get_mut(one).filter(|_| one != other) {
            *parent = other;
            return true;
        }
        false
    }

    fn place(&mut self, right: bool, spot: &Spot) -> usize {
        let key = (right, spot.place());
        let next = self.parents.len();
        let place = *self.places.entry(key).or_insert(next);
        if place == next {
            self.parents.push(next);
        }
        place
    }

    fn class(&mut self, mut place: usize) -> usize {
        while let Some(&parent) = self.parents.get(place) {
            if parent == place {
                break;
            }
            let above = self.parents.get(parent).copied().unwrap_or(parent);
            if let Some(held) = self.parents.get_mut(place) {
                *held = above;
            }
            place = above;
        }
        place
    }
}

/// What comparing two values as they are written finds, going through no
/// reference.
#[derive(Debug, Default)]
struct Found {
    /// How many differences are looked for.
    most: usize,
    /// The differences, by the steps to each.
    differences: Vec<(Vec<PathStep>, DifferenceKind)>,
    /// Where one side or both has a reference, so that what they name is to be
    /// compared.
    ahead: Vec<Ahead>,
}

impl Found {
    fn differs(&mut self, steps: Vec<PathStep>, kind: DifferenceKind) {
        self.differences.push((steps, kind));
    }
}

/// One step within a value being compared: a key as the left side's symbol,
/// with where its entry stands on the left and on the right, or a position.
#[derive(Clone, Copy)]
enum Crumb {
    Key(Name, [usize; 2]),
    Index(usize),
}

impl Crumb {
    /// Where the step leads on the left (0) or the right (1).
    fn stands(self, side: usize) -> usize {
        match self {
            Crumb::Key(_, at) => at.get(side).copied().unwrap_or_default(),
            Crumb::Index(at) => at,
        }
    }
}

/// The two views.
struct Sides<'v, L: ?Sized, R: ?Sized> {
    left: &'v L,
    right: &'v R,
    /// Whether both sides' names are symbols of one table.
    one_table: bool,
    /// Whether an object is its number, on whichever side.
    by_number: bool,
    /// Whether both sides are the bytes of one file, read under one key.
    one_key: bool,
    /// What is left to spend on the comparison, which stops with it.
    fuel: Cell<u64>,
    /// What the data of a stream of the left (0) or the right (1) is undone
    /// to, and `None` where it cannot be exactly: undone once, however many
    /// streams it is held against.
    undone: RefCell<HashMap<(usize, u32), Undone>>,
}

/// Data, by its length and digest.
type Undone = Option<(usize, [u8; 32])>;

/// What comparing a value costs, for all that goes with it.
const VALUE_FUEL: usize = 8;

/// What a pair of places costs, which is remembered.
const PAIR_FUEL: usize = 512;

/// What a step on the way to a difference costs.
const STEP_FUEL: usize = 64;

/// What a stream's dictionary says of how its data is stored, which comparing
/// the data answers for (7.3.8.2).
const STORAGE: [Name; 3] = [Name::LENGTH, Name::FILTER, Name::DECODE_PARMS];

/// How many entries a dictionary has before its keys are found by a table.
const LOOKED_UP: usize = 16;

impl<'v, L: Stored + ?Sized, R: Stored + ?Sized> Sides<'v, L, R> {
    fn of(left: &'v L, right: &'v R, by_number: bool) -> Sides<'v, L, R> {
        Sides {
            left,
            right,
            one_table: std::ptr::eq(
                left.document().names_table(),
                right.document().names_table(),
            ),
            by_number,
            one_key: false,
            fuel: Cell::new(u64::MAX),
            undone: RefCell::default(),
        }
    }

    /// Where `ours` and `theirs` first part, each pair of places they lead to
    /// joined once ([`Classes`]) and one that is `apart` like none.
    fn whole(
        &self,
        ours: &Object,
        theirs: &Object,
        one_view: bool,
        apart: impl Fn(&Spot, &Spot) -> bool,
    ) -> Option<Difference> {
        let mut classes = Classes {
            one_view,
            ..Classes::default()
        };
        self.given(ours, theirs, |one, other| {
            if apart(one, other) {
                return Taken::unlike(one, other);
            }
            match classes.join(one, other) {
                true => Taken::New,
                false => Taken::Alike,
            }
        })
    }

    /// Where `ours` and `theirs` first part ([`Sides::first`]).
    fn given(
        &self,
        ours: &Object,
        theirs: &Object,
        taken: impl FnMut(&Spot, &Spot) -> Taken,
    ) -> Option<Difference> {
        let given = (Arc::new(ours.clone()), Arc::new(theirs.clone()));
        let start = (
            Vec::new(),
            Operand::of(ours, Vec::new),
            Operand::of(theirs, Vec::new),
        );
        self.first(&given, Default::default(), start, taken)
    }

    fn spend(&self, fuel: usize) {
        let left = self.fuel.get().saturating_sub(fuel as u64);
        self.fuel.set(left);
    }

    /// Whether there is nothing more to look for, or to look with.
    fn done(&self, found: &Found) -> bool {
        found.differences.len() >= found.most || self.fuel.get() == 0
    }

    /// Whether two values name one object.
    fn one_object(&self, left: &Object, right: &Object) -> bool {
        let numbers = (left.as_objref().zip(right.as_objref())).map(|(l, r)| (l.num, r.num));
        self.by_number && numbers.is_some_and(|(one, other)| one == other)
    }

    /// Where two values first part, as `start` has them: the steps to them
    /// from the places `base`, and what is there; `None` where nothing they
    /// lead to parts, or where the fuel is spent before it has.
    ///
    /// The pairs they lead to are compared nearest first, each once every one
    /// before it has been found alike and where `taken` has it new.
    fn first(
        &self,
        given: &(Arc<Object>, Arc<Object>),
        mut base: (Spot, Spot),
        start: Ahead,
        mut taken: impl FnMut(&Spot, &Spot) -> Taken,
    ) -> Option<Difference> {
        let mut met: Vec<Met> = Vec::new();
        let mut ahead = vec![start];
        let mut at = 0;
        loop {
            for (steps, one, other) in std::mem::take(&mut ahead) {
                let one = spot(self.left, &base.0, one);
                let other = spot(self.right, &base.1, other);
                let (left, right) = match (one, other) {
                    (None, None) => continue,
                    (Some(left), Some(right)) => (left, right),
                    // Null here, and a value there.
                    _ => return Some(parted(&base, path_to(&met, at, steps))),
                };
                let numbers = left.object().zip(right.object());
                if self.by_number && numbers.is_some_and(|(one, other)| one.num == other.num) {
                    continue;
                }
                match taken(&left, &right) {
                    Taken::Alike => {}
                    Taken::New => met.push(Met {
                        left,
                        right,
                        from: at,
                        steps,
                    }),
                    Taken::Unlike(found) => {
                        return Some(Difference {
                            path: [path_to(&met, at, steps), found.path].concat(),
                            ..found
                        })
                    }
                }
            }
            // `at` counts from one: a pair led to by none was led to by the
            // start.
            let pair = met.get(at)?;
            at += 1;
            base = (pair.left.clone(), pair.right.clone());
            self.spend(PAIR_FUEL);
            let ours = load(self.left, &given.0, &base.0);
            let theirs = load(self.right, &given.1, &base.1);
            let mut found = Found {
                most: 1,
                ..Found::default()
            };
            match (
                inside(&ours, &base.0.inside),
                inside(&theirs, &base.1.inside),
            ) {
                (Some(one), Some(other)) => {
                    self.objects((base.0.object(), one), (base.1.object(), other), &mut found);
                }
                // A place that was there when it was met.
                _ => found.differs(Vec::new(), DifferenceKind::Value),
            }
            if let Some((steps, kind)) = found.differences.pop() {
                return Some(Difference {
                    path: path_to(&met, at, steps),
                    left: base.0.holder,
                    right: base.1.holder,
                    kind,
                });
            }
            if self.fuel.get() == 0 {
                return None;
            }
            ahead = found.ahead;
        }
    }

    /// Compares two objects, or two values written in place, each with the
    /// object it is where it is one: a stream is one, and its data is read by
    /// its number.
    fn objects(
        &self,
        left: (Option<ObjRef>, &Object),
        right: (Option<ObjRef>, &Object),
        found: &mut Found,
    ) {
        let one = left.0.filter(|r| self.left.is_stream(*r));
        let other = right.0.filter(|r| self.right.is_stream(*r));
        let mut trail = Vec::new();
        match (one, other, left.1.as_dict(), right.1.as_dict()) {
            (Some(one), Some(other), Some(ours), Some(theirs)) => {
                self.dicts(ours, theirs, &STORAGE, &mut trail, found);
                if !self.done(found) && !self.same_data((one, ours), (other, theirs)) {
                    found.differs(Vec::new(), DifferenceKind::Data);
                }
            }
            (None, None, ..) => self.values(left.1, right.1, &mut trail, found),
            _ => found.differs(Vec::new(), DifferenceKind::Value),
        }
    }

    /// Compares two values, neither of them through a reference.
    fn values(&self, left: &Object, right: &Object, trail: &mut Vec<Crumb>, found: &mut Found) {
        self.spend(VALUE_FUEL);
        let same = match (left, right) {
            _ if self.done(found) => true,
            // No value a file states nests so deep (the parser's own cap), so
            // one that does was made in memory; it is not known to be alike.
            _ if trail.len() > limits::MAX_NEST_DEPTH as usize => false,
            _ if self.one_object(left, right) => true,
            (Object::Ref(_), _) | (_, Object::Ref(_)) => {
                let way = |side| trail.iter().map(|crumb| crumb.stands(side)).collect();
                let one = Operand::of(left, || way(0));
                let other = Operand::of(right, || way(1));
                found.ahead.push((self.steps(trail), one, other));
                true
            }
            (Object::Array(ours), Object::Array(theirs)) => {
                for (at, (one, other)) in ours.iter().zip(theirs).enumerate() {
                    if self.done(found) {
                        return;
                    }
                    trail.push(Crumb::Index(at));
                    self.values(one, other, trail, found);
                    trail.pop();
                }
                let kind = match ours.len().cmp(&theirs.len()) {
                    std::cmp::Ordering::Equal => return,
                    std::cmp::Ordering::Greater => DifferenceKind::OnlyLeft,
                    std::cmp::Ordering::Less => DifferenceKind::OnlyRight,
                };
                let longer = ours.len().max(theirs.len());
                for at in ours.len().min(theirs.len())..longer {
                    if self.done(found) {
                        break;
                    }
                    trail.push(Crumb::Index(at));
                    found.differs(self.steps(trail), kind);
                    trail.pop();
                }
                true
            }
            (Object::Dict(ours), Object::Dict(theirs)) => {
                self.dicts(ours, theirs, &[], trail, found);
                true
            }
            (Object::String(one), Object::String(other)) => {
                self.spend(one.bytes.len().min(other.bytes.len()));
                one.bytes == other.bytes
            }
            (Object::Name(one), Object::Name(other)) => self.same_name(*one, *other),
            (Object::Int(_) | Object::Real(_), Object::Int(_) | Object::Real(_)) => {
                same_number(left, right)
            }
            (Object::Bool(one), Object::Bool(other)) => one == other,
            (Object::Null, Object::Null) => true,
            _ => false,
        };
        if !same {
            found.differs(self.steps(trail), DifferenceKind::Value);
        }
    }

    /// Compares two dictionaries but for the keys `apart`: every key of either,
    /// one whose value is null being a key it does not have (7.3.7).
    fn dicts(
        &self,
        left: &Dict,
        right: &Dict,
        apart: &[Name],
        trail: &mut Vec<Crumb>,
        found: &mut Found,
    ) {
        let (ours, theirs) = (Keyed::of(left), Keyed::of(right));
        self.spend((left.len() + right.len()).saturating_mul(VALUE_FUEL));
        for (at, (key, value)) in left.iter().enumerate() {
            if self.done(found) {
                return;
            }
            if apart.contains(key) {
                continue;
            }
            let other = match self.one_table {
                true => Some(*key),
                false => across(self.left, *key, self.right),
            };
            let other = other.and_then(|key| theirs.get(key));
            if other.is_some_and(|(_, other)| self.one_object(value, other)) {
                continue;
            }
            let other = other.filter(|(_, value)| present(self.right, value));
            let there = other.map_or(0, |(there, _)| there);
            trail.push(Crumb::Key(*key, [at, there]));
            match (present(self.left, value), other) {
                (true, Some((_, other))) => self.values(value, other, trail, found),
                (true, None) => found.differs(self.steps(trail), DifferenceKind::OnlyLeft),
                (false, Some(_)) => found.differs(self.steps(trail), DifferenceKind::OnlyRight),
                (false, None) => {}
            }
            trail.pop();
        }
        for (key, value) in right.iter().filter(|(key, _)| !apart.contains(key)) {
            if self.done(found) {
                return;
            }
            let known = match self.one_table {
                true => Some(*key),
                false => across(self.right, *key, self.left),
            };
            if known.and_then(|key| ours.get(key)).is_none() && present(self.right, value) {
                let mut steps = self.steps(trail);
                steps.push(PathStep::Key(spelled(self.right, *key)));
                found.differs(steps, DifferenceKind::OnlyRight);
            }
        }
    }

    fn same_name(&self, one: Name, other: Name) -> bool {
        if self.one_table {
            return one == other;
        }
        let bytes = self.left.name_bytes(one);
        bytes.is_some() && bytes == self.right.name_bytes(other)
    }

    /// Whether two streams' data is the same: stored alike under the same
    /// filters, or undone exactly to the same bytes, which their digests say
    /// for them.
    fn same_data(&self, one: (ObjRef, &Dict), other: (ObjRef, &Dict)) -> bool {
        let (left, right) = (self.left.document(), self.right.document());
        let chain = |doc: &CosDocument, dict| doc.filter_chain(dict, &mut doc.sink());
        let alike = chain(left, one.1) == chain(right, other.1);
        if self.one_key && one.0 == other.0 && alike {
            // One object's data, still where it was, need not be read.
            let (lay, lies) = (self.left.lies(one.0), self.right.lies(other.0));
            if lay.is_some() && lay == lies {
                return true;
            }
        }
        let (Some(ours), Some(theirs)) = (self.left.stored(one.0), self.right.stored(other.0))
        else {
            return false;
        };
        self.spend(ours.len().saturating_add(theirs.len()));
        if alike && ours == theirs {
            return true;
        }
        let undone = |side, doc: &CosDocument, data: &[u8], dict, r: ObjRef| {
            let mut undone = self.undone.borrow_mut();
            *(undone.entry((side, r.num))).or_insert_with(|| {
                let data = doc.decode_exact(data, dict, r, None)?;
                Some((data.len(), sha256(&data)))
            })
        };
        let ours = undone(0, left, &ours, one.1, one.0);
        ours.is_some() && ours == undone(1, right, &theirs, other.1, other.0)
    }

    /// `trail` as steps, a key by its bytes.
    fn steps(&self, trail: &[Crumb]) -> Vec<PathStep> {
        trail
            .iter()
            .map(|crumb| match *crumb {
                Crumb::Key(name, _) => PathStep::Key(spelled(self.left, name)),
                Crumb::Index(at) => PathStep::Index(at),
            })
            .collect()
    }
}

/// Whether `value` is one at all: null is none, and so is a reference to it.
pub(crate) fn present<V: Resolve + ?Sized>(view: &V, value: &Object) -> bool {
    match value {
        Object::Null => false,
        Object::Ref(r) => followed(view, *r).is_some(),
        _ => true,
    }
}

/// The bytes of `name` where `view` reads.
fn spelled<V: Resolve + ?Sized>(view: &V, name: Name) -> Vec<u8> {
    view.name_bytes(name).unwrap_or_default().to_vec()
}

/// `name`, one of `from`'s, as a symbol of `to`'s: `None` where nothing `to`
/// has read is so named.
fn across<A: Resolve + ?Sized, B: Resolve + ?Sized>(from: &A, name: Name, to: &B) -> Option<Name> {
    to.document().names_table().lookup(&from.name_bytes(name)?)
}

/// Whether two numbers are one, an integer and a real alike (7.3.3).
fn same_number(one: &Object, other: &Object) -> bool {
    match (one, other) {
        (Object::Int(one), Object::Int(other)) => one == other,
        (Object::Real(one), Object::Real(other)) => {
            one == other || (one.is_nan() && other.is_nan())
        }
        // Exactly, where an integer has more digits than a real holds.
        (Object::Int(whole), Object::Real(real)) | (Object::Real(real), Object::Int(whole)) => {
            real.fract() == 0.0 && *real as i128 == i128::from(*whole)
        }
        _ => false,
    }
}

/// A dictionary's entries by their keys: a [`Dict`] is looked through from the
/// front, which one of many thousand keys would cost its square.
struct Keyed<'d> {
    dict: &'d Dict,
    table: Option<HashMap<Name, usize>>,
}

impl<'d> Keyed<'d> {
    fn of(dict: &'d Dict) -> Keyed<'d> {
        let many = dict.len() > LOOKED_UP;
        Keyed {
            dict,
            table: many.then(|| (dict.iter().map(|(key, _)| *key).zip(0..)).collect()),
        }
    }

    /// Where `key`'s entry stands, and its value.
    fn get(&self, key: Name) -> Option<(usize, &'d Object)> {
        let at = match &self.table {
            Some(table) => *table.get(&key)?,
            None => self.dict.iter().position(|(name, _)| *name == key)?,
        };
        Some((at, &self.dict.entries().get(at)?.1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file of `objects`, numbered from one, the first the catalog.
    fn file(objects: &[String]) -> CosDocument {
        let mut out = b"%PDF-1.7\n".to_vec();
        for (num, body) in (1..).zip(objects) {
            out.extend_from_slice(format!("{num} 0 obj\n{body}\nendobj\n").as_bytes());
        }
        out.extend_from_slice(b"trailer\n<< /Root 1 0 R >>\n");
        CosDocument::open(out).expect("its objects are found")
    }

    /// Objects 2 to `count` + 1, each naming what `named` says and being
    /// followed by `more`.
    fn naming(count: u32, named: impl Fn(u32) -> u32, more: Vec<String>) -> CosDocument {
        let mut objects = vec!["<< /Type /Catalog >>".to_string()];
        objects.extend((0..count).map(|nth| format!("<< /At {} 0 R >>", named(nth))));
        objects.extend(more);
        file(&objects)
    }

    fn key(name: &str) -> PathStep {
        PathStep::Key(name.as_bytes().to_vec())
    }

    /// One object held against each of many is followed for as long as the
    /// fuel lasts, and no longer: past that every reference that moved is taken
    /// to name something else, and nothing that changed is lost.
    #[test]
    fn what_moved_references_cost_is_bounded() {
        let count = 40;
        let long = |last: u32| {
            let entries: String = (0..100).map(|key| format!("/K{key} {key} ")).collect();
            format!("<< {entries} /Last {last} >>")
        };
        let first = count + 2;
        let older = naming(count, |_| first, vec![long(0); count as usize]);
        let newer = naming(
            count,
            |nth| first + 1 + nth,
            (0..=count).map(long).collect(),
        );
        let told = |fuel| {
            let mut compared = ByNumber::of(&older, &newer, fuel);
            let paths: Vec<Vec<PathStep>> = (2..first)
                .map(|num| {
                    let r = ObjRef::new(num, 0);
                    let places = compared.objects(r, r);
                    assert_eq!(places.len(), 1, "{num}: {places:?}");
                    assert_eq!(
                        (places[0].left.is_some(), places[0].kind),
                        (true, DifferenceKind::Value)
                    );
                    places[0].path.clone()
                })
                .collect();
            (paths, compared.exact(), compared.fuel)
        };
        let (paths, exact, left) = told(u64::MAX);
        assert!(exact);
        assert!(paths.iter().all(|path| *path == [key("At"), key("Last")]));
        // Enough for a quarter of them.
        let (paths, exact, left) = told((u64::MAX - left) / 4);
        assert!(!exact && left == 0);
        let (whole, cut) = (vec![key("At"), key("Last")], Vec::new());
        let followed = paths.iter().take_while(|path| **path == whole).count();
        assert!((5..15).contains(&followed), "{followed}");
        assert!(paths.iter().skip(followed).all(|path| *path == cut));
    }

    /// Two that were found alike, or not, are not compared again, nor is
    /// anything they lead to where they were.
    #[test]
    fn a_pair_is_followed_once() {
        let count = 400;
        let first = count + 2;
        let link = |to: u32, more: &str| format!("<< /Next {to} 0 R {more}>>");
        // A ring, and the same under other numbers.
        let ring = |from: u32| (0..count).map(move |nth| link(from + (nth + 1) % count, ""));
        let older = naming(count, |nth| first + nth, ring(first).collect());
        let newer = naming(
            count,
            |nth| first + count + nth,
            (ring(first).chain(ring(first + count))).collect(),
        );
        let spent = |newer: &CosDocument, objects: u32, parts: usize| {
            let mut compared = ByNumber::of(&older, newer, u64::MAX);
            for num in 2..2 + objects {
                let r = ObjRef::new(num, 0);
                assert_eq!(compared.objects(r, r).len(), parts, "{num}");
            }
            u64::MAX - compared.fuel
        };
        let (one, all) = (spent(&newer, 1, 0), spent(&newer, count, 0));
        assert!(one > u64::from(count) * PAIR_FUEL as u64);
        assert_eq!(one, all, "the first went all the way round");

        // All of them name one object, and that names another than it did.
        let older_one = naming(count, |_| first, vec![link(first + 1, ""), "1".into()]);
        let newer_one = naming(count, |_| first + 2, {
            let more = [
                link(first + 1, ""),
                "1".into(),
                link(first + 3, ""),
                "2".into(),
            ];
            more.to_vec()
        });
        let mut compared = ByNumber::of(&older_one, &newer_one, u64::MAX);
        let mut spent = Vec::new();
        for num in 2..first {
            let (r, before) = (ObjRef::new(num, 0), compared.fuel);
            let places = compared.objects(r, r);
            assert_eq!(places.len(), 1);
            assert_eq!(places[0].path, [key("At"), key("Next")]);
            assert_eq!(places[0].left, Some(ObjRef::new(first + 1, 0)));
            assert_eq!(places[0].right, Some(ObjRef::new(first + 3, 0)));
            spent.push(before - compared.fuel);
        }
        let telling = 3 * STEP_FUEL as u64;
        assert!(spent[0] > telling && spent[1..].iter().all(|fuel| *fuel == telling));
    }

    /// A value written in place is come to again by where it stands on its own
    /// side, whichever order each side has its keys in.
    #[test]
    fn a_value_in_place_is_found_where_its_own_side_has_it() {
        for count in [4, LOOKED_UP * 4] {
            // Each list stands in place on one side, and behind a reference on
            // the other, by turns.
            let of = |keys: &mut dyn Iterator<Item = usize>, turn: usize, last: usize| {
                let entries: String = keys
                    .map(|key| match (key + turn) % 2 {
                        0 => format!("/K{key} [0 [{}]] ", key + last * (key / 3 % 2)),
                        _ => format!("/K{key} [0 {} 0 R] ", key + 3),
                    })
                    .collect();
                let mut objects = vec!["<< >>".into(), format!("<< {entries}>>")];
                objects.extend((0..count).map(|key| format!("[{key}]")));
                file(&objects)
            };
            let older = of(&mut (0..count), 0, 0);
            let newer = of(&mut (0..count).rev(), 1, 0);
            let r = Object::Ref(ObjRef::new(2, 0));
            assert_eq!(older.difference(&r, &newer, &r), None, "{count}");
            assert_eq!(newer.difference(&r, &older, &r), None, "{count}");
            let other = of(&mut (0..count).rev(), 1, 1);
            let found = older.difference(&r, &other, &r).expect("one parts");
            assert_eq!(
                found.path,
                [key("K3"), PathStep::Index(1), PathStep::Index(0)]
            );
            assert_eq!(found.kind, DifferenceKind::Value);
        }
    }
}
