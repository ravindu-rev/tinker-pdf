//! Maps from object numbers whose copies share what is the same in them.
//!
//! An editor's state is taken as a value over and over: by a transaction before it
//! begins, by a journal at every operation, by a save that is to forget the pages that
//! were taken out. Held in [`Shared`] maps such a copy costs one count for each map, and
//! what is written after it costs the few nodes on the way to what is written: every
//! part of the state that neither copy has written since is held once, for both.
//!
//! A map is a tree of nodes of sixteen, a key's four highest bits first, as deep as its
//! largest key asks for. A node that a copy holds too is copied before it is written,
//! and one that nobody else holds is written where it is, so an editor that nobody takes
//! a copy of pays for no sharing.

use std::sync::Arc;

use crate::object::{Dict, ObjRef, Object};
use crate::write::Written;

/// How many bits of a key each level of the tree reads.
const BITS: u32 = 4;
/// How many slots a node has.
const SLOTS: usize = 1 << BITS;
/// How many levels the largest key takes, but for the leaves.
const HIGHEST: u32 = u32::BITS / BITS - 1;

/// What a [`Shared`] map holds.
pub(super) trait Part: Clone {
    /// Whether this is the very value that `other` is: the same one shared, or one that
    /// cannot be told from it.
    fn is_same(&self, other: &Self) -> bool;

    /// How many bytes this holds, beside its own place in the map, that `other` does not
    /// hold with it.
    fn beyond(&self, other: Option<&Self>) -> usize;
}

/// Bytes one shared value takes beside what is in it: its two counts.
pub(super) const COUNTS: usize = 2 * size_of::<usize>();

/// How many bytes a value takes outside its own place.
pub(super) trait Weigh {
    fn weight(&self) -> usize;
}

impl<T: Weigh> Part for Arc<T> {
    fn is_same(&self, other: &Self) -> bool {
        Arc::ptr_eq(self, other)
    }

    fn beyond(&self, other: Option<&Self>) -> usize {
        match other {
            Some(other) if self.is_same(other) => 0,
            _ => COUNTS + size_of::<T>() + self.weight(),
        }
    }
}

impl<T: Part> Part for Option<T> {
    fn is_same(&self, other: &Self) -> bool {
        match (self, other) {
            (Some(one), Some(two)) => one.is_same(two),
            (None, None) => true,
            _ => false,
        }
    }

    fn beyond(&self, other: Option<&Self>) -> usize {
        let other = other.and_then(Option::as_ref);
        self.as_ref().map_or(0, |held| held.beyond(other))
    }
}

impl Weigh for Vec<u32> {
    fn weight(&self) -> usize {
        self.len() * size_of::<u32>()
    }
}

impl Weigh for Vec<ObjRef> {
    fn weight(&self) -> usize {
        self.len() * size_of::<ObjRef>()
    }
}

impl Weigh for Object {
    fn weight(&self) -> usize {
        // Kept in a list of its own: a caller's object may nest as deep as it likes.
        let (mut open, mut weight) = (vec![self], 0);
        while let Some(object) = open.pop() {
            let dict = match object {
                Object::Array(items) => {
                    weight += items.len() * size_of::<Object>();
                    open.extend(items);
                    continue;
                }
                Object::String(string) => {
                    weight += string.bytes.len();
                    continue;
                }
                Object::Dict(dict) => dict,
                Object::Stream(stream) => &stream.dict,
                _ => continue,
            };
            weight += dict.len() * size_of::<(crate::name::Name, Object)>();
            open.extend(dict.iter().map(|(_, value)| value));
        }
        weight
    }
}

impl Weigh for Dict {
    fn weight(&self) -> usize {
        let own = self.len() * size_of::<(crate::name::Name, Object)>();
        let held = self.iter().map(|(_, value)| value.weight());
        own + held.sum::<usize>()
    }
}

impl Weigh for Written {
    fn weight(&self) -> usize {
        match self {
            Written::Object(object) => object.weight(),
            Written::Stream(stream) => stream.dict.weight() + stream.data.len(),
        }
    }
}

/// A map from numbers to `V`, a copy of which costs nothing until one of the two is
/// written.
#[derive(Clone, Debug)]
pub(super) struct Shared<V> {
    root: Option<Arc<Node<V>>>,
    /// How many levels of branches stand over the leaves.
    height: u32,
    len: usize,
}

#[derive(Clone, Debug)]
enum Node<V> {
    Branch([Option<Arc<Node<V>>>; SLOTS]),
    Leaf([Option<V>; SLOTS]),
}

impl<V> Node<V> {
    fn empty(height: u32) -> Self {
        match height {
            0 => Node::Leaf(std::array::from_fn(|_| None)),
            _ => Node::Branch(std::array::from_fn(|_| None)),
        }
    }

    fn is_empty(&self) -> bool {
        match self {
            Node::Branch(below) => below.iter().all(Option::is_none),
            Node::Leaf(values) => values.iter().all(Option::is_none),
        }
    }
}

/// The slot of `key` in a node that stands `level` levels over the leaves.
fn slot(key: u32, level: u32) -> usize {
    (key >> (BITS * level)) as usize % SLOTS
}

impl<V> Default for Shared<V> {
    fn default() -> Self {
        Self {
            root: None,
            height: 0,
            len: 0,
        }
    }
}

impl<V> Shared<V> {
    /// Bytes a node of such a map takes, with its counts.
    pub(super) const NODE: usize = COUNTS + size_of::<Node<V>>();

    pub(super) fn len(&self) -> usize {
        self.len
    }

    pub(super) fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Whether the tree is deep enough for `key`.
    fn spans(&self, key: u32) -> bool {
        self.height >= HIGHEST || key >> (BITS * (self.height + 1)) == 0
    }

    pub(super) fn get(&self, key: &u32) -> Option<&V> {
        if !self.spans(*key) {
            return None;
        }
        let (mut node, mut level) = (self.root.as_deref()?, self.height);
        loop {
            match node {
                Node::Branch(below) => node = below[slot(*key, level)].as_deref()?,
                Node::Leaf(values) => return values[slot(*key, 0)].as_ref(),
            }
            level = level.saturating_sub(1);
        }
    }

    pub(super) fn contains_key(&self, key: &u32) -> bool {
        self.get(key).is_some()
    }

    /// The largest number the map holds something for, with that.
    pub(super) fn last(&self) -> Option<(u32, &V)> {
        let (mut node, mut key) = (self.root.as_deref()?, 0);
        loop {
            let bits = |at: usize| key << BITS | u32::try_from(at).unwrap_or_default();
            match node {
                Node::Branch(below) => {
                    let at = below.iter().rposition(Option::is_some)?;
                    (node, key) = (below[at].as_deref()?, bits(at));
                }
                Node::Leaf(values) => {
                    let at = values.iter().rposition(Option::is_some)?;
                    return Some((bits(at), values[at].as_ref()?));
                }
            }
        }
    }

    /// What the map holds, by ascending numbers.
    pub(super) fn iter(&self) -> Iter<'_, V> {
        let root = self.root.as_deref();
        Iter {
            open: root.map(|root| (root, 0, 0)).into_iter().collect(),
        }
    }

    /// The numbers the map holds something for, ascending.
    pub(super) fn keys(&self) -> impl Iterator<Item = u32> + '_ {
        self.iter().map(|(key, _)| key)
    }
}

impl<V: Clone> Shared<V> {
    /// Sets what the map holds for `key`, and returns what it held.
    pub(super) fn insert(&mut self, key: u32, value: V) -> Option<V> {
        while !self.spans(key) {
            self.deepen();
        }
        let mut level = self.height;
        let root = self
            .root
            .get_or_insert_with(|| Arc::new(Node::empty(level)));
        let mut node = Arc::make_mut(root);
        loop {
            match node {
                Node::Branch(below) => {
                    let next = &mut below[slot(key, level)];
                    level = level.saturating_sub(1);
                    let next = next.get_or_insert_with(|| Arc::new(Node::empty(level)));
                    node = Arc::make_mut(next);
                }
                Node::Leaf(values) => {
                    let was = values[slot(key, 0)].replace(value);
                    self.len += usize::from(was.is_none());
                    return was;
                }
            }
        }
    }

    /// Puts another level over the root.
    fn deepen(&mut self) {
        self.height += 1;
        if let Some(root) = self.root.take() {
            let mut over = Node::empty(self.height);
            if let Node::Branch(below) = &mut over {
                below[0] = Some(root);
            }
            self.root = Some(Arc::new(over));
        }
    }

    /// Takes out what the map holds for `key`, and returns it.
    pub(super) fn remove(&mut self, key: &u32) -> Option<V> {
        // One that is not there costs no copy of what leads to its place.
        if !self.contains_key(key) {
            return None;
        }
        let gone = take(&mut self.root, *key, self.height);
        self.len -= usize::from(gone.is_some());
        if self.root.is_none() {
            self.height = 0;
        }
        gone
    }
}

/// Takes what is held for `key` out of the tree under `at`, whose root stands `level`
/// levels over the leaves, and every node that then holds nothing.
fn take<V: Clone>(at: &mut Option<Arc<Node<V>>>, key: u32, level: u32) -> Option<V> {
    let node = Arc::make_mut(at.as_mut()?);
    let gone = match node {
        Node::Branch(below) => take(&mut below[slot(key, level)], key, level.saturating_sub(1)),
        Node::Leaf(values) => values[slot(key, 0)].take(),
    };
    if node.is_empty() {
        *at = None;
    }
    gone
}

/// The entries of a [`Shared`] map, by ascending numbers.
pub(super) struct Iter<'a, V> {
    /// The nodes from the root down, each with the bits that lead to it and the slot that
    /// is looked at next.
    open: Vec<(&'a Node<V>, u32, usize)>,
}

impl<'a, V> Iterator for Iter<'a, V> {
    type Item = (u32, &'a V);

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            let (node, bits, next) = self.open.last_mut()?;
            let (node, bits, at) = (*node, *bits, *next);
            *next += 1;
            let key = |at: usize| bits << BITS | u32::try_from(at).unwrap_or_default();
            match node {
                _ if at >= SLOTS => {
                    self.open.pop();
                }
                Node::Branch(below) => {
                    if let Some(node) = &below[at] {
                        self.open.push((node, key(at), 0));
                    }
                }
                Node::Leaf(values) => {
                    if let Some(value) = &values[at] {
                        return Some((key(at), value));
                    }
                }
            }
        }
    }
}

/// A part of one of two maps that are compared: a node, and how many levels it stands over
/// the leaves.
struct Side<'a, V> {
    node: Option<&'a Arc<Node<V>>>,
    height: u32,
}

impl<V> Clone for Side<'_, V> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<V> Copy for Side<'_, V> {}

impl<'a, V> Side<'a, V> {
    fn of(map: &'a Shared<V>) -> Self {
        Side {
            node: map.root.as_ref(),
            height: map.height,
        }
    }

    /// What is in slot `at` of the node that stands `level` levels over the leaves here,
    /// where this may be no node of that level but one that belongs under its first slot.
    fn below(self, at: usize, level: u32) -> Self {
        let nothing = Side {
            node: None,
            height: 0,
        };
        if self.height < level {
            return if at == 0 { self } else { nothing };
        }
        match self.node.map(|node| &**node) {
            Some(Node::Branch(below)) => Side {
                node: below[at].as_ref(),
                height: level.saturating_sub(1),
            },
            _ => nothing,
        }
    }

    fn value(self, at: usize) -> Option<&'a V> {
        match self.node.map(|node| &**node) {
            Some(Node::Leaf(values)) => values[at].as_ref(),
            _ => None,
        }
    }

    /// Whether two parts are one that both maps hold.
    fn is_shared(self, other: Self) -> bool {
        match (self.node, other.node) {
            (None, None) => true,
            (Some(one), Some(two)) => Arc::ptr_eq(one, two),
            _ => false,
        }
    }
}

/// Tells `found` of each number under `bits` that `one` and `two` do not hold the same
/// for, with what each holds.
fn differ<'a, V: Part>(
    one: Side<'a, V>,
    two: Side<'a, V>,
    (bits, level): (u32, u32),
    found: &mut impl FnMut(u32, Option<&'a V>, Option<&'a V>),
) {
    if one.is_shared(two) {
        return;
    }
    for at in 0..SLOTS {
        let key = bits << BITS | u32::try_from(at).unwrap_or_default();
        if level > 0 {
            let below = (key, level - 1);
            differ(one.below(at, level), two.below(at, level), below, found);
            continue;
        }
        match (one.value(at), two.value(at)) {
            (None, None) => {}
            (Some(one), Some(two)) if one.is_same(two) => {}
            (one, two) => found(key, one, two),
        }
    }
}

/// Whether `one` and `two` hold the same for every number.
fn is_same<V: Part>(one: Side<'_, V>, two: Side<'_, V>, level: u32) -> bool {
    one.is_shared(two)
        || (0..SLOTS).all(|at| match level {
            0 => match (one.value(at), two.value(at)) {
                (Some(one), Some(two)) => one.is_same(two),
                (one, two) => one.is_none() && two.is_none(),
            },
            _ => is_same(one.below(at, level), two.below(at, level), level - 1),
        })
}

/// How many bytes the part `one` of a map holds that the part `two` at the same place of
/// another does not hold with it.
fn beyond<V: Part>(one: Side<'_, V>, two: Side<'_, V>, level: u32) -> usize {
    if one.node.is_none() || one.is_shared(two) {
        return 0;
    }
    let own = if one.height == level {
        Shared::<V>::NODE
    } else {
        0
    };
    let within = |at: usize| {
        if level > 0 {
            return beyond(one.below(at, level), two.below(at, level), level - 1);
        }
        one.value(at).map_or(0, |value| value.beyond(two.value(at)))
    };
    (0..SLOTS).map(within).sum::<usize>() + own
}

impl<V: Part> Shared<V> {
    /// Tells `found` of each number that this map and `other` do not hold the same for, by
    /// ascending numbers, with what each of them holds. It costs what differs, and not
    /// what they hold.
    pub(super) fn differ<'a>(
        &'a self,
        other: &'a Self,
        mut found: impl FnMut(u32, Option<&'a V>, Option<&'a V>),
    ) {
        let level = self.height.max(other.height);
        differ(Side::of(self), Side::of(other), (0, level), &mut found);
    }
}

impl<V: Part> Part for Shared<V> {
    /// Whether the two hold the same for every number. It costs what they do not share.
    fn is_same(&self, other: &Self) -> bool {
        let level = self.height.max(other.height);
        self.len == other.len && is_same(Side::of(self), Side::of(other), level)
    }

    fn beyond(&self, other: Option<&Self>) -> usize {
        let nothing = Shared::default();
        let other = other.unwrap_or(&nothing);
        let level = self.height.max(other.height);
        beyond(Side::of(self), Side::of(other), level)
    }
}

/// A [`Part`] that is held where it is, and is what it says.
macro_rules! plain {
    ($($part:ty),*) => {$(
        impl Part for $part {
            fn is_same(&self, other: &Self) -> bool {
                self == other
            }

            fn beyond(&self, _: Option<&Self>) -> usize {
                0
            }
        }
    )*};
}

plain!((), u32, (u64, u32), ObjRef);

/// The objects an editor has written, by their numbers.
#[derive(Clone, Debug, Default)]
pub(super) struct Overlay(Shared<Arc<Written>>);

impl Overlay {
    pub(super) fn len(&self) -> usize {
        self.0.len()
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn get(&self, number: &u32) -> Option<&Written> {
        self.0.get(number).map(|written| &**written)
    }

    pub(super) fn contains_key(&self, number: &u32) -> bool {
        self.0.contains_key(number)
    }

    pub(super) fn insert(&mut self, number: u32, written: Written) {
        self.0.insert(number, Arc::new(written));
    }

    pub(super) fn remove(&mut self, number: &u32) {
        self.0.remove(number);
    }

    /// The objects, by ascending numbers.
    pub(super) fn iter(&self) -> impl Iterator<Item = (u32, &Written)> {
        self.0.iter().map(|(number, written)| (number, &**written))
    }

    /// Their numbers, ascending.
    pub(super) fn keys(&self) -> impl Iterator<Item = u32> + '_ {
        self.0.keys()
    }

    /// The map it is.
    pub(super) fn map(&self) -> &Shared<Arc<Written>> {
        &self.0
    }

    pub(super) fn map_mut(&mut self) -> &mut Shared<Arc<Written>> {
        &mut self.0
    }
}

/// A set of numbers, as [`Shared`] is a map.
#[derive(Clone, Debug, Default)]
pub(super) struct SharedSet(Shared<()>);

impl SharedSet {
    pub(super) fn len(&self) -> usize {
        self.0.len()
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn contains(&self, number: &u32) -> bool {
        self.0.contains_key(number)
    }

    /// Puts `number` in, and returns whether it was not there.
    pub(super) fn insert(&mut self, number: u32) -> bool {
        // One that is there costs no copy of what leads to it.
        !self.0.contains_key(&number) && self.0.insert(number, ()).is_none()
    }

    /// Takes `number` out, and returns whether it was there.
    pub(super) fn remove(&mut self, number: &u32) -> bool {
        self.0.remove(number).is_some()
    }

    /// The numbers, ascending.
    pub(super) fn iter(&self) -> impl Iterator<Item = u32> + '_ {
        self.0.keys()
    }

    /// The map it is.
    pub(super) fn map(&self) -> &Shared<()> {
        &self.0
    }

    pub(super) fn map_mut(&mut self) -> &mut Shared<()> {
        &mut self.0
    }
}

impl Extend<u32> for SharedSet {
    fn extend<T: IntoIterator<Item = u32>>(&mut self, numbers: T) {
        for number in numbers {
            self.insert(number);
        }
    }
}

impl Part for SharedSet {
    fn is_same(&self, other: &Self) -> bool {
        self.0.is_same(&other.0)
    }

    fn beyond(&self, other: Option<&Self>) -> usize {
        Part::beyond(&self.0, other.map(|other| &other.0))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    /// A run of numbers that is the same every time.
    struct Numbers(u64);

    impl Numbers {
        fn below(&mut self, most: u32) -> u32 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            u32::try_from((self.0 >> 33) % u64::from(most)).unwrap_or_default()
        }
    }

    /// The keys a test writes: close together, far apart, and the last ones there are.
    fn key(numbers: &mut Numbers) -> u32 {
        let key = numbers.below(40);
        match numbers.below(4) {
            0 => key,
            1 => key * 977,
            2 => key << 26,
            _ => u32::MAX - key,
        }
    }

    fn held(map: &Shared<u32>) -> BTreeMap<u32, u32> {
        map.iter().map(|(key, value)| (key, *value)).collect()
    }

    /// The map holds what a plain one does through any run of writes, in the same order,
    /// and a copy holds what it did when it was made.
    #[test]
    fn a_shared_map_is_a_map_and_its_copies_stand() {
        let mut numbers = Numbers(1);
        let (mut map, mut plain) = (Shared::default(), BTreeMap::new());
        let mut copies: Vec<(Shared<u32>, BTreeMap<u32, u32>)> = Vec::new();
        for step in 0..6000u32 {
            let key = key(&mut numbers);
            if numbers.below(5) < 2 {
                assert_eq!(map.remove(&key), plain.remove(&key));
            } else {
                assert_eq!(map.insert(key, step), plain.insert(key, step));
            }
            assert_eq!((map.len(), map.is_empty()), (plain.len(), plain.is_empty()));
            assert_eq!(map.get(&key), plain.get(&key));
            assert_eq!(map.contains_key(&(key ^ 1)), plain.contains_key(&(key ^ 1)));
            if step % 301 == 0 {
                copies.push((map.clone(), plain.clone()));
            }
        }
        copies.push((map, plain));
        for (map, plain) in &copies {
            assert_eq!(held(map), *plain);
            assert!(map.keys().eq(plain.keys().copied()), "ascending");
            let last = plain.last_key_value();
            assert_eq!(map.last(), last.map(|(key, value)| (*key, value)));
        }
        // Any two of them differ by what the plain ones do.
        for (one, first) in &copies {
            for (two, second) in &copies {
                let mut found = Vec::new();
                one.differ(two, |key, one, two| {
                    found.push((key, one.copied(), two.copied()));
                });
                let mut keys: Vec<u32> = first.keys().chain(second.keys()).copied().collect();
                keys.sort_unstable();
                keys.dedup();
                let expected = keys.into_iter().filter_map(|key| {
                    let (one, two) = (first.get(&key).copied(), second.get(&key).copied());
                    (one != two).then_some((key, one, two))
                });
                assert!(found.into_iter().eq(expected));
            }
        }
    }

    /// A map that everything is taken out of is the empty one, however deep it was.
    #[test]
    fn a_map_that_is_emptied_holds_nothing() {
        let mut map = Shared::default();
        for key in [0, 17, 4096, u32::MAX] {
            assert_eq!(map.insert(key, key), None);
        }
        for key in [u32::MAX, 17, 0, 4096] {
            assert_eq!(map.remove(&key), Some(key));
            assert_eq!(map.remove(&key), None);
        }
        assert!(map.root.is_none() && map.is_empty() && map.iter().next().is_none());
        assert!(map.is_same(&Shared::default()) && map.beyond(None) == 0);
    }

    /// A copy is the map it was made of until one of the two is written, and is again
    /// where what was asked for changes nothing.
    #[test]
    fn a_copy_shares_what_neither_has_written() {
        let node = Shared::<Arc<Vec<u32>>>::NODE;
        let mut map = Shared::default();
        for key in 0..5000 {
            map.insert(key, Arc::new(vec![key]));
        }
        let copy = map.clone();
        assert!(map.is_same(&copy) && map.beyond(Some(&copy)) == 0);
        assert!(map.remove(&9999).is_none() && map.beyond(Some(&copy)) == 0);

        // Five thousand numbers are four levels: one of the values is another, with the
        // nodes that lead to it.
        map.insert(1234, Arc::new(vec![1, 2, 3]));
        assert!(!map.is_same(&copy));
        let value = |numbers: usize| COUNTS + size_of::<Vec<u32>>() + 4 * numbers;
        assert_eq!(map.beyond(Some(&copy)), 4 * node + value(3));
        assert_eq!(copy.beyond(Some(&map)), 4 * node + value(1));
        // The one beside it is on the same way.
        map.insert(1235, Arc::new(vec![1]));
        assert_eq!(map.beyond(Some(&copy)), 4 * node + value(3) + value(1));
        // One that is put back is the same, whatever led to it is another.
        for key in [1234, 1235] {
            let was = copy.get(&key).cloned().expect("it is there");
            map.insert(key, was);
        }
        assert!(map.is_same(&copy) && map.beyond(Some(&copy)) == 4 * node);
        assert_eq!(map.beyond(None), copy.beyond(None));

        // One that grew a level holds the other whole.
        let mut deeper = copy.clone();
        deeper.insert(1 << 20, Arc::new(Vec::new()));
        assert!(copy.beyond(Some(&deeper)) == 0 && !copy.is_same(&deeper));
        let mut found = Vec::new();
        copy.differ(&deeper, |key, was, is| {
            found.push((key, was.is_some(), is.is_some()));
        });
        assert_eq!(found, [(1 << 20, false, true)]);
        assert_eq!(copy.get(&(1 << 20)), None);
    }

    #[test]
    fn a_set_holds_each_number_once() {
        let mut set = SharedSet::default();
        set.extend([5, 3, 3, 900]);
        assert_eq!(set.iter().collect::<Vec<_>>(), [3, 5, 900]);
        assert!(!set.insert(5) && set.remove(&3) && !set.remove(&3) && !set.contains(&3));
        let copy = set.clone();
        assert!(!set.insert(5) && set.is_same(&copy), "nothing was changed");
        assert_eq!((set.len(), set.is_empty()), (2, false));
    }
}
