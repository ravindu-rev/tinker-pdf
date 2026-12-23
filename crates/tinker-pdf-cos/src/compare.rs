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

use std::collections::HashMap;
use std::sync::Arc;

use crate::doc::CosDocument;
use crate::edit::{DocumentEditor, PathStep};
use crate::limits;
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};
use crate::resolve::Resolve;
use crate::warn::WarningSink;

/// Where two values part, as [`CosDocument::difference`] finds it.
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

/// A view that can say what a stream's stored bytes are.
pub(crate) trait Stored: Resolve {
    /// Whether `r` is a stream.
    fn is_stream(&self, r: ObjRef) -> bool;
    /// `r`'s data, decrypted and still encoded as its `/Filter` says; `None`
    /// where it is no stream or cannot be read.
    fn stored(&self, r: ObjRef) -> Option<Vec<u8>>;
}

impl Stored for CosDocument {
    fn is_stream(&self, r: ObjRef) -> bool {
        CosDocument::get(self, r).is_ok_and(|object| object.as_stream().is_some())
    }

    fn stored(&self, r: ObjRef) -> Option<Vec<u8>> {
        self.stream_raw(r).ok()
    }
}

/// [`CosDocument::difference`], between any two views.
pub(crate) fn difference<L: Stored + ?Sized, R: Stored + ?Sized>(
    left: &L,
    ours: &Object,
    right: &R,
    theirs: &Object,
) -> Option<Difference> {
    let sides = Sides {
        left,
        right,
        one_table: std::ptr::eq(
            left.document().names_table(),
            right.document().names_table(),
        ),
    };
    let mut classes = Classes {
        one_view: std::ptr::addr_eq(std::ptr::from_ref(left), std::ptr::from_ref(right)),
        ..Classes::default()
    };
    // The pairs to compare, nearest first: each is compared once every one
    // before it has been found alike.
    let mut met: Vec<Met> = Vec::new();
    let start = Spot::default();
    let mut ahead = vec![(Vec::new(), Operand::of(ours), Operand::of(theirs))];
    let mut base = (start.clone(), start);
    let (ours, theirs) = (Arc::new(ours.clone()), Arc::new(theirs.clone()));
    let mut at = 0;
    loop {
        for (steps, one, other) in std::mem::take(&mut ahead) {
            let one = spot(left, &base.0, one, &steps);
            let other = spot(right, &base.1, other, &steps);
            match (one, other) {
                (None, None) => {}
                (Some(one), Some(other)) => {
                    if classes.join(&one, &other) {
                        met.push(Met {
                            left: one,
                            right: other,
                            from: at,
                            steps,
                        });
                    }
                }
                // Null here, and a value there.
                _ => {
                    return Some(Difference {
                        path: path_to(&met, at, steps),
                        left: base.0.holder,
                        right: base.1.holder,
                        kind: DifferenceKind::Value,
                    })
                }
            }
        }
        // `at` counts from one: a pair led to by none was led to by the start.
        let pair = met.get(at)?;
        at += 1;
        base = (pair.left.clone(), pair.right.clone());
        let (ours, theirs) = (load(left, &ours, &base.0), load(right, &theirs, &base.1));
        let mut found = Found {
            most: 1,
            ..Found::default()
        };
        match (
            inside(left, &ours, &base.0.inside),
            inside(right, &theirs, &base.1.inside),
        ) {
            (Some(one), Some(other)) => {
                sides.objects((base.0.object(), one), (base.1.object(), other), &mut found);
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
        ahead = found.ahead;
    }
}

/// A place one side has come to: an object, or a value written in place in one.
#[derive(Clone, Debug, Default)]
struct Spot {
    /// The object; `None` for the value the comparison was given.
    holder: Option<ObjRef>,
    /// From there down.
    inside: Vec<PathStep>,
}

impl Spot {
    /// The object this is, where it is one and not a value within one.
    fn object(&self) -> Option<ObjRef> {
        self.holder.filter(|_| self.inside.is_empty())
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
#[derive(Clone, Copy, Debug)]
enum Operand {
    /// A reference.
    Ref(ObjRef),
    /// Null.
    Null,
    /// A value written in place there.
    Here,
}

impl Operand {
    fn of(value: &Object) -> Operand {
        match value {
            Object::Ref(r) => Operand::Ref(*r),
            Object::Null => Operand::Null,
            _ => Operand::Here,
        }
    }
}

/// The place `operand` names, `steps` from `base`; `None` for null, which a
/// reference to nothing is (7.3.10).
fn spot<V: Resolve + ?Sized>(
    view: &V,
    base: &Spot,
    operand: Operand,
    steps: &[PathStep],
) -> Option<Spot> {
    match operand {
        Operand::Null => None,
        Operand::Here => Some(Spot {
            holder: base.holder,
            inside: [base.inside.as_slice(), steps].concat(),
        }),
        Operand::Ref(r) => followed(view, r).map(|r| Spot {
            holder: Some(r),
            inside: Vec::new(),
        }),
    }
}

/// The object `r` leads to, through any references between; `None` for null.
fn followed<V: Resolve + ?Sized>(view: &V, mut r: ObjRef) -> Option<ObjRef> {
    for _ in 0..limits::MAX_RESOLVE_DEPTH {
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

/// The value `steps` down from `value`, none of them through a reference.
fn inside<'o, V: Resolve + ?Sized>(
    view: &V,
    mut value: &'o Object,
    steps: &[PathStep],
) -> Option<&'o Object> {
    for step in steps {
        value = match step {
            PathStep::Key(key) => {
                let name = view.document().names_table().lookup(key)?;
                value.as_dict()?.get(name)?
            }
            PathStep::Index(position) => value.as_array()?.get(*position)?,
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
    places: HashMap<(bool, Option<u32>, Vec<PathStep>), usize>,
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
        let key = (right, spot.holder.map(|r| r.num), spot.inside.clone());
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
    ahead: Vec<(Vec<PathStep>, Operand, Operand)>,
}

impl Found {
    fn full(&self) -> bool {
        self.differences.len() >= self.most
    }

    fn differs(&mut self, steps: Vec<PathStep>, kind: DifferenceKind) {
        self.differences.push((steps, kind));
    }
}

/// One step within a value being compared, a key as the left side's symbol.
#[derive(Clone, Copy)]
enum Crumb {
    Key(Name),
    Index(usize),
}

/// The two views.
struct Sides<'v, L: ?Sized, R: ?Sized> {
    left: &'v L,
    right: &'v R,
    /// Whether both sides' names are symbols of one table.
    one_table: bool,
}

/// What a stream's dictionary says of how its data is stored, which comparing
/// the data answers for (7.3.8.2).
const STORAGE: [Name; 3] = [Name::LENGTH, Name::FILTER, Name::DECODE_PARMS];

/// How many entries a dictionary has before its keys are found by a table.
const LOOKED_UP: usize = 16;

impl<L: Stored + ?Sized, R: Stored + ?Sized> Sides<'_, L, R> {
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
                if !found.full() && !self.same_data((one, ours), (other, theirs)) {
                    found.differs(Vec::new(), DifferenceKind::Data);
                }
            }
            (None, None, ..) => self.values(left.1, right.1, &mut trail, found),
            _ => found.differs(Vec::new(), DifferenceKind::Value),
        }
    }

    /// Compares two values, neither of them through a reference.
    fn values(&self, left: &Object, right: &Object, trail: &mut Vec<Crumb>, found: &mut Found) {
        let same = match (left, right) {
            _ if found.full() => true,
            // No value a file states nests so deep (the parser's own cap), so
            // one that does was made in memory; it is not known to be alike.
            _ if trail.len() > limits::MAX_NEST_DEPTH as usize => false,
            (Object::Ref(_), _) | (_, Object::Ref(_)) => {
                let steps = self.steps(trail);
                found
                    .ahead
                    .push((steps, Operand::of(left), Operand::of(right)));
                true
            }
            (Object::Array(ours), Object::Array(theirs)) => {
                for (at, (one, other)) in ours.iter().zip(theirs).enumerate() {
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
                    if found.full() {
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
            (Object::String(one), Object::String(other)) => one.bytes == other.bytes,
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
        for (key, value) in left.iter().filter(|(key, _)| !apart.contains(key)) {
            if found.full() {
                return;
            }
            let other = match self.one_table {
                true => Some(*key),
                false => across(self.left, *key, self.right),
            };
            let other = other
                .and_then(|key| theirs.get(key))
                .filter(|value| present(self.right, value));
            trail.push(Crumb::Key(*key));
            match (present(self.left, value), other) {
                (true, Some(other)) => self.values(value, other, trail, found),
                (true, None) => found.differs(self.steps(trail), DifferenceKind::OnlyLeft),
                (false, Some(_)) => found.differs(self.steps(trail), DifferenceKind::OnlyRight),
                (false, None) => {}
            }
            trail.pop();
        }
        for (key, value) in right.iter().filter(|(key, _)| !apart.contains(key)) {
            if found.full() {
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
    /// filters, or undone exactly to the same bytes.
    fn same_data(&self, one: (ObjRef, &Dict), other: (ObjRef, &Dict)) -> bool {
        let (Some(ours), Some(theirs)) = (self.left.stored(one.0), self.right.stored(other.0))
        else {
            return false;
        };
        let (left, right) = (self.left.document(), self.right.document());
        let chain = |doc: &CosDocument, dict| doc.filter_chain(dict, &mut WarningSink::new());
        if ours == theirs && chain(left, one.1) == chain(right, other.1) {
            return true;
        }
        let undone = left.decode_exact(&ours, one.1, one.0, None);
        undone.is_some() && undone == right.decode_exact(&theirs, other.1, other.0, None)
    }

    /// `trail` as steps, a key by its bytes.
    fn steps(&self, trail: &[Crumb]) -> Vec<PathStep> {
        trail
            .iter()
            .map(|crumb| match *crumb {
                Crumb::Key(name) => PathStep::Key(spelled(self.left, name)),
                Crumb::Index(at) => PathStep::Index(at),
            })
            .collect()
    }
}

/// Whether `value`, a dictionary's, is one at all: null is none, and so is a
/// reference to it.
fn present<V: Resolve + ?Sized>(view: &V, value: &Object) -> bool {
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
    table: Option<HashMap<Name, &'d Object>>,
}

impl<'d> Keyed<'d> {
    fn of(dict: &'d Dict) -> Keyed<'d> {
        let many = dict.len() > LOOKED_UP;
        Keyed {
            dict,
            table: many.then(|| dict.iter().map(|(key, value)| (*key, value)).collect()),
        }
    }

    fn get(&self, key: Name) -> Option<&'d Object> {
        match &self.table {
            Some(table) => table.get(&key).copied(),
            None => self.dict.get(key),
        }
    }
}
