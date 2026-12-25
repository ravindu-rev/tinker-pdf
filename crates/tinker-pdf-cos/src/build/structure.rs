//! The structure tree (14.7.2) of a document, folded out of the elements of its pages
//! (`docs/design/streaming-open.md`, *Streaming write*).
//!
//! Elements that share a key and a parent are one, however many pages they were opened on.
//! A document that is written whole has every page folded in at its end, and then every
//! element written, each numbered as it is. One that goes to a sink has a page folded in as
//! it is added, which gives its elements their numbers; and an element is written, with
//! everything under it, once it has all it will have ([`DocumentBuilder::end_elements`]).
//! What is left of it then is its number, for the element it is in to list.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeInclusive;

use super::scope::Scoped;
use super::stream::{Keyed, Pages};
use super::{look_at_kid, DocumentBuilder, ElementProps, NodeKey, PageBuilder, TaggedKid};
use super::{LayoutWritingMode, LinkAnnotation, TaggedNode, MATHML_NAMESPACE};
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object, PdfString};
use crate::pieces::Pieces;

/// A link annotation: the page it is on, and its place among the links of that one.
pub(super) type LinkAt = (usize, usize);

/// One element of the tree.
///
/// The per-page [`TaggedNode`]s are folded into these: nodes that share a key and a parent
/// are one element, however many pages they were opened on. Kids are held as places in one
/// arena rather than by value, because merging appends to a node already in the tree.
struct Merged {
    tag: Vec<u8>,
    key: Option<NodeKey>,
    /// The **earliest** position any of its halves was given.
    order: Scoped,
    /// What its halves said about it, the first half's statement standing where two
    /// disagree.
    props: Option<Box<ElementProps>>,
    /// Whether it has the identifier that it carries, once that is settled.
    has_id: Option<bool>,
    kids: Kids,
    /// The links that name it by its key, in the order of their pages.
    owned: Vec<LinkAt>,
    /// The element it is in, and its place among that one's [`Kids::rest`]. None for one of
    /// the outermost.
    parent: Option<usize>,
    place: usize,
    /// Its number, which it has before it is written only where the document goes to a sink.
    number: Option<ObjRef>,
    /// How many of its links may yet come to nothing.
    waits: usize,
    /// The number of the element it is in, once it has all it will have and is written as
    /// soon as it waits for no link.
    within: Option<ObjRef>,
}

/// What an element holds.
#[derive(Default)]
struct Kids {
    /// The numbers of those that read first and are written, which nothing comes between or
    /// before.
    listed: Pieces<u32>,
    /// The page of the first content under them.
    page: Option<u32>,
    /// The others, in the order they came.
    rest: Vec<MergedKid>,
    /// Where the last of those that were ended reads. What comes later reads after it.
    floor: Option<Scoped>,
    /// How many of the others there are when it is looked at next which of them can be
    /// listed.
    full: usize,
}

/// How many kids of an element there are when it is first looked at which of them can be
/// listed ([`Kids::listed`]).
const FEW: usize = 64;

/// A merged element's kid: a sequence on a **named** page, a child, one that is written, or
/// a link annotation.
enum MergedKid {
    Content { page: u32, mcid: u32, order: Scoped },
    Element(usize),
    Written(Written),
    Object { link: LinkAt, order: Scoped },
}

/// What is left of an element that is written.
#[derive(Clone, Copy)]
pub(super) struct Written {
    number: u32,
    /// The page of the first content it holds anywhere under it.
    page: Option<u32>,
    order: Scoped,
}

impl MergedKid {
    /// Where this kid reads, which is what the kids are sorted by. Counted
    /// ([`look_at_kid`]), as [`TaggedKid::order`] is.
    fn order(&self, arena: &[Option<Merged>]) -> Scoped {
        look_at_kid();
        match self {
            MergedKid::Content { order, .. } | MergedKid::Object { order, .. } => *order,
            MergedKid::Written(written) => written.order,
            MergedKid::Element(at) => arena
                .get(*at)
                .and_then(Option::as_ref)
                .map_or(Scoped::default(), |element| element.order),
        }
    }

    /// The page of its first content.
    ///
    /// An annotation is not marked content: an `/OBJR` carries its own `/Pg`, and the
    /// default is for the integer kids that do not.
    fn page(&self) -> Option<u32> {
        match self {
            MergedKid::Content { page, .. } => Some(*page),
            MergedKid::Written(written) => written.page,
            MergedKid::Element(_) | MergedKid::Object { .. } => None,
        }
    }
}

/// Each keyed element of the tree by the element it is a kid of (`None` for a root) and its
/// key: the sibling a keyed node is merged into, found without walking the siblings.
type KeyedSiblings = BTreeMap<(Option<usize>, NodeKey), usize>;

/// Who has an identifier, which is one element's (14.7.2 Table 322): the first in reading
/// order to carry it, of those there are when that one is ended, or at the end.
enum Carried {
    /// Elements that carry it, by their places, while none has it for good; and one of them
    /// that read before all the others when that was last looked at.
    By(BTreeSet<usize>, Option<usize>),
    /// One that has it for good, and its number once that is written.
    Had(Option<ObjRef>),
}

/// The structure tree of a document, as far as its pages are folded into it.
#[derive(Default)]
pub(super) struct Structure {
    /// The elements that are not written, each at a place it has until it is.
    arena: Vec<Option<Merged>>,
    /// The places of those that were, which others take.
    free: Vec<usize>,
    /// The outermost elements, and the greatest of the orders they were given.
    roots: Kids,
    reach: Scoped,
    keyed: KeyedSiblings,
    /// The first element to have each key a caller gave, which is the one a caller naming
    /// each element once means.
    first_with: BTreeMap<Scoped, usize>,
    /// The links whose key names no element yet, by that key.
    unowned: BTreeMap<Scoped, Vec<LinkAt>>,
    /// The element each link belongs to, and the number it has: until the link is written or
    /// comes to nothing.
    held: BTreeMap<LinkAt, (usize, Option<ObjRef>)>,
    /// The links that may yet come to nothing.
    unsettled: BTreeSet<LinkAt>,
    /// The annotation each link was written as, or will be: a link naming a dangling
    /// destination is not, and an `/OBJR` to it would be a reference into nothing.
    pub(super) annotations: BTreeMap<LinkAt, ObjRef>,
    /// Each identifier, and who has it: the `/IDTree` (14.7.2).
    ids: BTreeMap<Vec<u8>, Carried>,
    /// The identifiers that more than one element was given.
    duplicates: BTreeSet<Vec<u8>>,
    /// Per page, per marked-content id: the element that claims it. Of a document that is
    /// written whole, as [`Structure::objects`] is.
    claims: BTreeMap<usize, Vec<Option<ObjRef>>>,
    /// The element that holds each link annotation.
    objects: BTreeMap<LinkAt, ObjRef>,
    /// Each registered namespace's dictionary, by index (ISO 32000-2 14.7.4).
    pub(super) namespaces: Vec<ObjRef>,
    /// Whether an element in the MathML namespace was written.
    pub(super) mathml: bool,
    /// Whether there is any element.
    pub(super) is_tagged: bool,
}

/// What is said of the structure between two pages.
#[derive(Clone)]
pub(super) enum Said {
    /// The elements with these keys have all they will have
    /// ([`DocumentBuilder::end_elements`]).
    Ended(RangeInclusive<Scoped>),
    /// The one with this key is written in this direction
    /// ([`DocumentBuilder::state_writing_mode`]).
    Written(Scoped, LayoutWritingMode),
}

/// A page being folded in.
struct Fold<'f> {
    page: u32,
    /// What gives an element its number as it comes, where the document goes to a sink.
    number: Option<&'f mut dyn FnMut() -> ObjRef>,
    /// The element that has each of the page's sequences.
    claims: Vec<Option<ObjRef>>,
    /// The keys that an element has now and none had before.
    came: Vec<Scoped>,
}

impl Structure {
    fn element(&self, at: usize) -> Option<&Merged> {
        self.arena.get(at)?.as_ref()
    }

    fn element_mut(&mut self, at: usize) -> Option<&mut Merged> {
        self.arena.get_mut(at)?.as_mut()
    }

    /// The kids of the element at `parent`, or the outermost elements.
    fn kids_mut(&mut self, parent: Option<usize>) -> Option<&mut Kids> {
        match parent {
            Some(parent) => self.element_mut(parent).map(|element| &mut element.kids),
            None => Some(&mut self.roots),
        }
    }

    /// Folds in `nodes`, the outermost elements of the page at `at`, which has `sequences` of
    /// marked content, each element that is new taking its number from `number` where there
    /// is that. Gives the keys that callers gave the elements that came, and the element that
    /// has each sequence.
    ///
    /// **Linear in the elements and links**, with [`Structure::own_links`]: a keyed element
    /// finds its sibling, and a keyed link its element, in an index built as the tree is,
    /// since an EPUB keys every element and attaches every link by key.
    fn fold(
        &mut self,
        at: usize,
        nodes: Vec<TaggedNode>,
        sequences: u32,
        number: Option<&mut dyn FnMut() -> ObjRef>,
    ) -> (Vec<Scoped>, Vec<Option<ObjRef>>) {
        let mut fold = Fold {
            page: u32::try_from(at).unwrap_or(u32::MAX),
            number,
            claims: vec![None; sequences as usize],
            came: Vec::new(),
        };
        for node in nodes {
            self.is_tagged = true;
            self.absorb(None, node, &mut fold);
        }
        (fold.came, fold.claims)
    }

    /// Has each of `links`, those of the page at `at`, that names an element by its key
    /// belong to that.
    fn own_links(&mut self, at: usize, links: &[LinkAnnotation]) {
        for (link, annotation) in links.iter().enumerate() {
            let Some(key) = annotation.owner else {
                continue;
            };
            match self.first_with.get(&key).copied() {
                Some(element) => self.give((at, link), element, true),
                None => self.unowned.entry(key).or_default().push((at, link)),
            }
        }
    }

    /// Folds `node`, of a page, into the kids of the element at `parent`, or into the
    /// outermost elements.
    ///
    /// A node with a key finds the sibling that shares it and appends to it; a node without
    /// one is always new, which is what keeps [`PageBuilder::tagged`]'s anonymous elements
    /// per page.
    fn absorb(&mut self, parent: Option<usize>, node: TaggedNode, fold: &mut Fold<'_>) {
        let existing = node.key.and_then(|key| self.keyed.get(&(parent, key)));
        let at = match existing.copied() {
            Some(at) => {
                self.join(at, parent, node.order, node.props);
                at
            }
            None => self.add(parent, node.tag, node.key, node.order, node.props, fold),
        };
        let number = self.element(at).and_then(|element| element.number);
        for kid in node.kids {
            match kid {
                TaggedKid::Content { mcid, order } => {
                    if let Some(claim) = fold.claims.get_mut(mcid as usize) {
                        *claim = number;
                    }
                    let page = fold.page;
                    self.append(
                        Some(at),
                        |order| MergedKid::Content { page, mcid, order },
                        order,
                    );
                }
                TaggedKid::Element(child) => self.absorb(Some(at), child, fold),
                TaggedKid::Object { link, order } => {
                    let link = (fold.page as usize, link);
                    self.give(link, at, false);
                    self.append(Some(at), |order| MergedKid::Object { link, order }, order);
                }
            }
        }
    }

    /// Joins another half to the element at `at`, a kid of the one at `parent`.
    fn join(
        &mut self,
        at: usize,
        parent: Option<usize>,
        order: Scoped,
        props: Option<Box<ElementProps>>,
    ) {
        let floor = self.kids_mut(parent).and_then(|kids| kids.floor);
        let Some(element) = self.element_mut(at) else {
            return;
        };
        // The element reads where its **first** half did: a paragraph continued onto a later
        // page did not move, and a float met early and drawn late did not either. But
        // nothing comes to read before what was ended; and one that its caller gave no key,
        // and so no order, reads where it began.
        let has_order = matches!(element.key, Some(NodeKey::Caller(_)));
        if has_order && floor.is_none_or(|floor| order > floor) {
            element.order = element.order.min(order);
        }
        match (&mut element.props, props) {
            (Some(mine), Some(theirs)) => mine.fill_from(&theirs),
            (slot @ None, Some(theirs)) => *slot = Some(theirs),
            (_, None) => {}
        }
        self.carry(at);
    }

    /// Adds an element to the kids of the one at `parent`.
    fn add(
        &mut self,
        parent: Option<usize>,
        tag: Vec<u8>,
        key: Option<NodeKey>,
        order: Scoped,
        props: Option<Box<ElementProps>>,
        fold: &mut Fold<'_>,
    ) -> usize {
        let at = self.free.pop().unwrap_or(self.arena.len());
        // One that was given no order reads where it is drawn, which for one of the outermost
        // is after the others there are; its page has settled it for one in another
        // ([`PageBuilder::open_tag`]).
        let order = match (parent, key) {
            (Some(_), _) | (None, Some(NodeKey::Caller(_))) => order,
            (None, _) => order.max(self.reach),
        };
        if parent.is_none() {
            self.reach = self.reach.max(order);
        }
        let (mut place, mut reads) = (0, order);
        if let Some(kids) = self.kids_mut(parent) {
            place = kids.rest.len();
            reads = kids.floor.map_or(order, |floor| floor.max(order));
            kids.rest.push(MergedKid::Element(at));
        }
        let element = Merged {
            tag,
            key,
            order: reads,
            props,
            has_id: None,
            kids: Kids::default(),
            owned: Vec::new(),
            parent,
            place,
            number: fold.number.as_mut().map(|number| number()),
            waits: 0,
            within: None,
        };
        match self.arena.get_mut(at) {
            Some(slot) => *slot = Some(element),
            None => self.arena.push(Some(element)),
        }
        if let Some(key) = key {
            self.keyed.insert((parent, key), at);
        }
        if let Some(NodeKey::Caller(key)) = key {
            if let Entry::Vacant(first) = self.first_with.entry(key) {
                first.insert(at);
                fold.came.push(key);
                for link in self.unowned.remove(&key).unwrap_or_default() {
                    self.give(link, at, true);
                }
            }
        }
        self.carry(at);
        at
    }

    /// Appends the kid `kid` gives for where it reads to those of the element at `at`.
    fn append(&mut self, at: Option<usize>, kid: impl FnOnce(Scoped) -> MergedKid, order: Scoped) {
        if let Some(kids) = self.kids_mut(at) {
            let order = kids.floor.map_or(order, |floor| floor.max(order));
            kids.rest.push(kid(order));
        }
    }

    /// Has `link` belong to the element at `at`, by the key it names or because it was drawn
    /// in it.
    fn give(&mut self, link: LinkAt, at: usize, is_named: bool) {
        let waits = usize::from(self.unsettled.contains(&link));
        let Some(element) = self.element_mut(at) else {
            return;
        };
        if is_named {
            element.owned.push(link);
        }
        element.waits += waits;
        let number = element.number;
        self.held.insert(link, (at, number));
    }

    /// Notes that the element at `at` carries the identifier it states.
    fn carry(&mut self, at: usize) {
        let Some(element) = self.arena.get_mut(at).and_then(Option::as_mut) else {
            return;
        };
        let id = element.props.as_ref().and_then(|props| props.id.as_ref());
        let Some(id) = id.filter(|_| element.has_id.is_none()) else {
            return;
        };
        let none = || Carried::By(BTreeSet::new(), None);
        let is_doubled = match self.ids.entry(id.clone()).or_insert_with(none) {
            Carried::By(carriers, _) => {
                carriers.insert(at);
                carriers.len() > 1
            }
            Carried::Had(_) => {
                element.has_id = Some(false);
                true
            }
        };
        if is_doubled {
            self.duplicates.insert(id.clone());
        }
    }

    /// Settles whether the element at `at`, which gets nothing more, has the identifier that
    /// it carries: it does where no other has it yet, and none that carries it reads before
    /// this one.
    ///
    /// The one that read before all the others when this was last asked is asked about
    /// first, since it does so before those that came after it too.
    fn identify(&mut self, at: usize) {
        let Some(element) = self.element(at) else {
            return;
        };
        let id = element.props.as_ref().and_then(|props| props.id.clone());
        let Some(id) = id.filter(|_| element.has_id.is_none()) else {
            return;
        };
        let has_id = match self.ids.get(&id) {
            Some(Carried::By(carriers, first)) => {
                let before = first.filter(|first| self.reads_before(*first, at));
                let before = before.or_else(|| {
                    let carriers = carriers.iter().copied();
                    carriers.reduce(|first, next| match self.reads_before(next, first) {
                        true => next,
                        false => first,
                    })
                });
                let before = before.filter(|first| *first != at);
                match self.ids.get_mut(&id) {
                    Some(Carried::By(carriers, first)) if before.is_some() => {
                        carriers.remove(&at);
                        *first = before;
                    }
                    Some(carried) => *carried = Carried::Had(None),
                    None => {}
                }
                before.is_none()
            }
            Some(Carried::Had(_)) | None => false,
        };
        if let Some(element) = self.element_mut(at) {
            element.has_id = Some(has_id);
        }
    }

    /// Whether the element at `one` reads before the one at `other`, neither of them written:
    /// an element does before those that are in it.
    fn reads_before(&self, one: usize, other: usize) -> bool {
        let up = |at: usize| self.element(at).and_then(|element| element.parent);
        let deep = |at: usize| std::iter::successors(Some(at), |at| up(*at)).count();
        let (deep_one, deep_other) = (deep(one), deep(other));
        let (mut one, mut other) = (one, other);
        for _ in deep_other..deep_one {
            one = up(one).unwrap_or(one);
        }
        for _ in deep_one..deep_other {
            other = up(other).unwrap_or(other);
        }
        if one == other {
            return deep_one < deep_other;
        }
        // The two that they are, or are in, among the kids of one element.
        while let (Some(over_one), Some(over_other)) = (up(one), up(other)) {
            if over_one == over_other {
                break;
            }
            (one, other) = (over_one, over_other);
        }
        let reads = |at: usize| {
            look_at_kid();
            self.element(at)
                .map(|element| (element.order, element.place))
        };
        reads(one) < reads(other)
    }

    /// Whether the element that is written under `number` has the identifier `id`, which it
    /// carries: as was settled of one that was ended, and else as the first to ask, since the
    /// others are written in reading order.
    fn claim(&mut self, id: &[u8], has_id: Option<bool>, number: ObjRef) -> bool {
        let Some(carried) = self.ids.get_mut(id) else {
            return false;
        };
        let has_id = has_id.unwrap_or(matches!(carried, Carried::By(..)));
        if has_id {
            *carried = Carried::Had(Some(number));
        }
        has_id
    }

    /// Whether an element has the link `link`.
    pub(super) fn holds(&self, link: LinkAt) -> bool {
        self.held.contains_key(&link)
    }

    /// The number of the element that has `link`, where it has one before it is written.
    pub(super) fn holder(&self, link: LinkAt) -> Option<ObjRef> {
        self.held.get(&link).and_then(|(_, number)| *number)
    }

    /// Notes that `link` may come to nothing: the element it belongs to is not written until
    /// it is known.
    pub(super) fn unsettle(&mut self, link: LinkAt) {
        if self.unsettled.insert(link) {
            let held = self.held.get(&link).map(|(at, _)| *at);
            if let Some(element) = held.and_then(|at| self.element_mut(at)) {
                element.waits += 1;
            }
        }
    }

    /// Notes that `link` is written, or came to nothing. Gives the element that waited for
    /// it to be written, where it waits for no other, with the number of the one it is in.
    pub(super) fn settle(&mut self, link: LinkAt) -> Option<(usize, ObjRef)> {
        let held = self.held.remove(&link);
        if !self.unsettled.remove(&link) {
            return None;
        }
        let (at, _) = held?;
        let element = self.element_mut(at)?;
        element.waits = element.waits.saturating_sub(1);
        let within = element.within.filter(|_| element.waits == 0)?;
        Some((at, within))
    }

    /// Has the first element with one of `keys`, and every one under it, get nothing more: a
    /// page that names one of them after this opens another. What the element it is in gets
    /// after it reads after it, whatever order that is given.
    fn end(&mut self, keys: &RangeInclusive<Scoped>) -> Option<usize> {
        let (_, at) = self.first_with.range(keys.clone()).next()?;
        let at = *at;
        let element = self.element(at)?;
        let (parent, order) = (element.parent, element.order);
        if let Some(kids) = self.kids_mut(parent) {
            kids.floor = Some(kids.floor.map_or(order, |floor| floor.max(order)));
        }
        let mut stack = vec![at];
        while let Some(at) = stack.pop() {
            self.identify(at);
            let Some(element) = self.arena.get(at).and_then(Option::as_ref) else {
                continue;
            };
            if let Some(key) = element.key {
                self.keyed.remove(&(element.parent, key));
                if let NodeKey::Caller(key) = key {
                    if self.first_with.get(&key) == Some(&at) {
                        self.first_with.remove(&key);
                    }
                }
            }
            let under = element.kids.rest.iter().filter_map(|kid| match kid {
                MergedKid::Element(child) => Some(*child),
                _ => None,
            });
            stack.extend(under);
        }
        Some(at)
    }

    /// Has the first element with `key` be written in the direction `mode`, where it says
    /// none.
    fn write_in(&mut self, key: Scoped, mode: LayoutWritingMode) {
        let at = self.first_with.get(&key).copied();
        if let Some(element) = at.and_then(|at| self.element_mut(at)) {
            let props = element.props.get_or_insert_default();
            props.writing_mode.get_or_insert(mode);
        }
    }

    /// Has the links whose key is one of `keys`, and which no element has yet, belong to none.
    fn disown(&mut self, keys: &RangeInclusive<Scoped>) {
        while let Some((key, _)) = self.unowned.range(keys.clone()).next() {
            let key = *key;
            self.unowned.remove(&key);
        }
    }

    /// Notes that the kid at `place` of the element at `parent`, or of the outermost
    /// elements, is written.
    ///
    /// Of those that read first and are written nothing is kept but their numbers. Which
    /// they are is looked at once there are twice as many kids as were left the last time,
    /// so that the kids of an element cost their number, however they come and go.
    fn written(&mut self, parent: Option<usize>, place: usize, written: Written) {
        let Some(kids) = self.kids_mut(parent) else {
            return;
        };
        if let Some(kid) = kids.rest.get_mut(place) {
            *kid = MergedKid::Written(written);
        }
        if kids.rest.len() < kids.full.max(FEW) {
            return;
        }
        let mut rest = std::mem::take(&mut kids.rest);
        self.sort(&mut rest);
        let first = rest
            .iter()
            .position(|kid| !matches!(kid, MergedKid::Written(_)));
        let left = rest.split_off(first.unwrap_or(rest.len()));
        for (place, kid) in left.iter().enumerate() {
            if let MergedKid::Element(at) = kid {
                if let Some(element) = self.element_mut(*at) {
                    element.place = place;
                }
            }
        }
        let Some(kids) = self.kids_mut(parent) else {
            return;
        };
        for kid in rest {
            if let MergedKid::Written(written) = kid {
                kids.listed.push(written.number);
                kids.page = kids.page.or(written.page);
            }
        }
        kids.full = left.len().saturating_mul(2);
        kids.rest = left;
    }

    /// Sorts kids into the document's order.
    ///
    /// **Stable**, and that is the whole contract with the caller: kids it gave the same
    /// order keep the order they were drawn in, and only the ones it distinguished move. A
    /// caller that names nothing gets exactly what the per-page builder gave it.
    fn sort(&self, kids: &mut [MergedKid]) {
        crate::sort::by_key(kids, |kid| kid.order(&self.arena));
    }

    /// What claims each sequence of page `at`, and the element that holds each link, of a
    /// document that is written whole.
    pub(super) fn parent_of(&self, key: Keyed) -> Object {
        // An id no element claims cannot happen from this builder — `tagged` opens both
        // together — nor an annotation the walk does not reach, so a null here is a defect
        // in this writer rather than in the caller's document. It is written rather than
        // skipped so the array stays indexed by id, and the keys contiguous.
        let claimed = |claim: Option<&ObjRef>| claim.map_or(Object::Null, |at| Object::Ref(*at));
        match key {
            Keyed::Page(at) => {
                let claims = self.claims.get(&at).into_iter().flatten();
                Object::Array(claims.map(|claim| claimed(claim.as_ref())).collect())
            }
            Keyed::Link(page, link) => claimed(self.objects.get(&(page, link))),
            Keyed::Is(object) => Object::Ref(object),
        }
    }

    /// Each identifier with the element that has it.
    pub(super) fn take_ids(&mut self) -> Vec<(Vec<u8>, Object)> {
        let ids = std::mem::take(&mut self.ids).into_iter();
        let numbered = |carried| match carried {
            Carried::Had(number) => number.map(Object::Ref),
            Carried::By(..) => None,
        };
        ids.filter_map(|(id, carried)| Some((id, numbered(carried)?)))
            .collect()
    }

    /// How many elements there are that are not written.
    #[cfg(test)]
    pub(super) fn open(&self) -> usize {
        self.arena.len() - self.free.len()
    }
}

impl DocumentBuilder {
    /// Says that the structure elements named by `keys` ([`Tag::keyed`],
    /// [`PageBuilder::tagged_keyed`]) have all they will have from the pages there are, and
    /// so has every element under them.
    ///
    /// A document that goes to a sink ([`DocumentBuilder::stream_to`]) holds its structure
    /// until its end, since any page may open any element again. An element that is ended is
    /// written instead, once it is known of each of its links whether it leads anywhere, and
    /// what is held of it is its number: so the rows of a table of any length are tagged,
    /// each ended once it is drawn.
    ///
    /// Whether or not the document goes to a sink, a page that opens one of the keys after
    /// this opens another element, and what comes later to the element around one that was
    /// ended reads after it. A link for one of the keys ([`PageBuilder::link_for`]) that no
    /// element has yet belongs to none, and one that comes later to none of those that were
    /// ended.
    ///
    /// ```
    /// use tinker_pdf_cos::build::{DocumentBuilder, Tag};
    /// use tinker_pdf_cos::write::WriteOptions;
    ///
    /// let mut builder = DocumentBuilder::new();
    /// builder.add_base_font(b"F", b"Helvetica");
    /// let mut builder = builder.stream_to(Vec::new(), &WriteOptions::default())?;
    /// for row in 1..=100 {
    ///     builder.add_page(200.0, 100.0, |page| {
    ///         page.tagged_keyed(b"Table", 0, 0, |page| {
    ///             page.tagged_keyed(b"TR", row, row, |page| {
    ///                 page.text(b"F", 12.0, 20.0, 40.0, &format!("Row {row}"));
    ///             });
    ///         });
    ///     });
    ///     builder.end_elements(row..=row);
    /// }
    /// let file = builder.finish()?;
    /// # assert!(tinker_pdf_cos::CosDocument::open(file).is_ok());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// [`Tag::keyed`]: super::Tag::keyed
    pub fn end_elements(&mut self, keys: RangeInclusive<u64>) {
        if keys.is_empty() {
            return;
        }
        let scope = self.numbers.keys;
        let keys = (scope, *keys.start())..=(scope, *keys.end());
        self.say(Said::Ended(keys));
    }

    /// Says that the lines of the structure element named by `key` are written in the
    /// direction `mode`, where no page said it ([`Tag::writing_mode`]): it may turn on
    /// what of it is on the last. The element has not been ended.
    ///
    /// [`Tag::writing_mode`]: super::Tag::writing_mode
    #[doc(hidden)]
    pub fn state_writing_mode(&mut self, key: u64, mode: LayoutWritingMode) {
        self.say(Said::Written((self.numbers.keys, key), mode));
    }

    /// Has the structure hear `said` between the pages there are and the next.
    pub(super) fn say(&mut self, said: Said) {
        let Some(stream) = &mut self.stream else {
            let all = self.said.entry(self.pages.len()).or_default();
            all.push(said);
            return;
        };
        let mut to = std::mem::take(&mut stream.pages);
        self.hear(&said, &mut to);
        if let Some(stream) = &mut self.stream {
            stream.pages = to;
        }
    }

    /// Has it hear everything that was said as page `at` was the next.
    pub(super) fn hear_before(&mut self, at: usize, to: &mut Pages) {
        for said in self.said.remove(&at).unwrap_or_default() {
            self.hear(&said, to);
        }
    }

    fn hear(&mut self, said: &Said, to: &mut Pages) {
        match said {
            Said::Ended(keys) => self.end_now(keys, to),
            Said::Written(key, mode) => to.structure.write_in(*key, *mode),
        }
    }

    fn end_now(&mut self, keys: &RangeInclusive<Scoped>, to: &mut Pages) {
        while let Some(at) = to.structure.end(keys) {
            // One that is written whole has its elements written when it is.
            let ended = to.structure.element(at);
            let Some((parent, place)) = ended
                .filter(|element| element.number.is_some())
                .map(|element| (element.parent, element.place))
            else {
                continue;
            };
            let around = parent.and_then(|parent| to.structure.element(parent)?.number);
            let around = around.unwrap_or_else(|| self.document_element(to));
            if let Some(written) = self.write_element(at, around, to) {
                to.structure.written(parent, place, written);
            }
        }
        to.structure.disown(keys);
        self.write_disowned(keys, to);
    }

    /// Folds the part `page`, which is the one at `at`, has in the structure into the
    /// document's, and gives the key its marked content has in the `/ParentTree` (14.7.4.4),
    /// where it has any, with the keys of the elements that came.
    pub(super) fn fold_structure(
        &mut self,
        at: usize,
        page: &mut PageBuilder,
        to: &mut Pages,
    ) -> (Option<i64>, Vec<Scoped>) {
        let is_whole = to.is_whole;
        let mut number = || self.allocate();
        let number: Option<&mut dyn FnMut() -> ObjRef> = match is_whole {
            true => None,
            false => Some(&mut number),
        };
        let nodes = std::mem::take(&mut page.tag_roots);
        let (came, claims) = to.structure.fold(at, nodes, page.next_mcid, number);
        to.structure.own_links(at, &page.links);
        // Keyed on whether the page wrote a sequence rather than on whether it holds an
        // element: an element kept empty is an element with no marked content, and a page
        // holding only such elements has no sequence for a `/ParentTree` array to index.
        if page.next_mcid == 0 {
            return (None, came);
        }
        if is_whole {
            to.structure.claims.insert(at, claims);
            return (Some(to.keys.of(Keyed::Page(at))), came);
        }
        let array = self.allocate();
        let claims = claims.into_iter();
        let claims = claims.map(|claim| claim.map_or(Object::Null, Object::Ref));
        self.objects
            .insert(array.num, Object::Array(claims.collect()));
        (Some(to.keys.next(Keyed::Is(array))), came)
    }

    /// The identifiers that more than one element of the pages there are carries.
    pub(super) fn doubled_ids(&self) -> Vec<Vec<u8>> {
        let doubled = |structure: &Structure| structure.duplicates.iter().cloned().collect();
        if let Some(stream) = &self.stream {
            return doubled(&stream.pages.structure);
        }
        let mut structure = Structure::default();
        for (at, page) in self.pages.iter().enumerate() {
            for said in self.said.get(&at).into_iter().flatten() {
                if let Said::Ended(keys) = said {
                    while structure.end(keys).is_some() {}
                }
            }
            structure.fold(at, page.tag_roots.clone(), page.next_mcid, None);
        }
        doubled(&structure)
    }

    /// The number of the element that holds every page's outermost ones.
    pub(super) fn document_element(&mut self, to: &mut Pages) -> ObjRef {
        *to.document.get_or_insert_with(|| self.allocate())
    }

    /// Numbers the dictionary of every namespace there is, so that an element's `/NS` has
    /// one to name.
    pub(super) fn number_namespaces(&mut self, to: &mut Pages) {
        while to.structure.namespaces.len() < self.namespaces.len() {
            let number = self.allocate();
            to.structure.namespaces.push(number);
        }
    }

    /// Writes every element there is, and gives what `document`, the number of the one
    /// around them all, lists as its kids.
    pub(super) fn write_structure(&mut self, document: ObjRef, to: &mut Pages) -> Vec<Object> {
        let mut roots = std::mem::take(&mut to.structure.roots);
        to.structure.sort(&mut roots.rest);
        let mut kids: Vec<Object> = roots.listed.from(0).map(numbered).collect();
        for kid in roots.rest {
            let written = match kid {
                MergedKid::Element(at) => self.write_element(at, document, to),
                MergedKid::Written(written) => Some(written),
                MergedKid::Content { .. } | MergedKid::Object { .. } => None,
            };
            kids.extend(written.map(|written| numbered(written.number)));
        }
        kids
    }

    /// Writes the element at `at` with everything under it, `parent` being the number of the
    /// one it is in, and gives what is left of it. One that waits for a link stays, and is
    /// written when that is settled.
    ///
    /// Each sequence it holds is noted as its — the `/ParentTree` entry 14.7.4.4 asks for:
    /// the same relation as `/K`, stored the other way round, so a consumer holding an id can
    /// find its element without walking the tree. Both directions are written from the same
    /// walk so they cannot disagree; in a document that goes to a sink the other is written
    /// with the page, from the numbers this one has.
    ///
    /// **An element's kids may name different pages**, which is 14.7.2 Table 323's own model.
    /// So `/Pg` is the element's **default** page — the page of its first content, or where it
    /// has none itself of the first under it — and a kid on any other page is written as an
    /// `/MCR` dictionary carrying its own `/Pg`. The one that costs fewest of those is the one
    /// most of its content is on, and the first is a good enough proxy for that while being
    /// stable, which matters more. An element with no content anywhere under it has no
    /// default to give and states none.
    ///
    /// A link annotation the element holds is an `/OBJR` (14.7.4.3) naming the annotation and
    /// its page. Those that name the element by its key come after everything else it has:
    /// an annotation is not a piece of the text the element reads.
    fn write_element(&mut self, at: usize, parent: ObjRef, to: &mut Pages) -> Option<Written> {
        let mut element = to.structure.arena.get_mut(at)?.take()?;
        let reference = element.number.unwrap_or_else(|| self.allocate());
        // An identifier is claimed **before** the element's kids are written, so "the first
        // element to carry it" means the first in reading order, an element before its
        // descendants.
        let id = element.props.as_ref().and_then(|props| props.id.clone());
        let id = id.filter(|id| to.structure.claim(id, element.has_id, reference));
        element.has_id = Some(id.is_some());

        let mut kids = std::mem::take(&mut element.kids.rest);
        to.structure.sort(&mut kids);
        for kid in &mut kids {
            if let MergedKid::Element(child) = kid {
                if let Some(written) = self.write_element(*child, reference, to) {
                    *kid = MergedKid::Written(written);
                }
            }
        }
        let first = element.kids.page;
        let default = first.or_else(|| kids.iter().find_map(MergedKid::page));
        let left = Written {
            number: reference.num,
            page: default,
            order: element.order,
        };
        if element.waits > 0 {
            element.kids.rest = kids;
            element.within = Some(parent);
            element.parent = None;
            if let Some(slot) = to.structure.arena.get_mut(at) {
                *slot = Some(element);
            }
            return Some(left);
        }
        to.structure.free.push(at);

        let owned = std::mem::take(&mut element.owned).into_iter();
        let order = Scoped::default();
        let owned = owned.map(|link| MergedKid::Object { link, order });
        let listed = std::mem::take(&mut element.kids.listed);
        let mut listed: Vec<Object> = listed.from(0).map(numbered).collect();
        listed.reserve_exact(kids.len() + owned.len());
        let mut is_linked = false;
        for kid in kids.into_iter().chain(owned) {
            match kid {
                MergedKid::Content { page, mcid, .. } => {
                    let claims = to.structure.claims.get_mut(&(page as usize));
                    if let Some(slot) = claims.and_then(|slots| slots.get_mut(mcid as usize)) {
                        *slot = Some(reference);
                    }
                    if Some(page) == default {
                        listed.push(Object::Int(i64::from(mcid)));
                    } else {
                        let mut mcr = Dict::new();
                        mcr.insert(Name::TYPE, Object::Name(self.names.intern(b"MCR")));
                        mcr.insert(self.names.intern(b"Pg"), to.object(page as usize));
                        mcr.insert(self.names.intern(b"MCID"), Object::Int(i64::from(mcid)));
                        listed.push(Object::Dict(mcr));
                    }
                }
                MergedKid::Object { link, .. } => {
                    // An annotation `finish` did not write — a link naming a dangling
                    // destination — has nothing to refer to.
                    let Some(annotation) = to.structure.annotations.remove(&link) else {
                        continue;
                    };
                    is_linked = true;
                    if element.number.is_none() {
                        to.structure.objects.insert(link, reference);
                    }
                    // `/Pg` always: Table 325 makes it the page the object is rendered on,
                    // and an element holding nothing but the annotation has no default page
                    // to lend it.
                    let mut objr = Dict::new();
                    objr.insert(Name::TYPE, Object::Name(self.names.intern(b"OBJR")));
                    objr.insert(self.names.intern(b"Pg"), to.object(link.0));
                    objr.insert(self.names.intern(b"Obj"), Object::Ref(annotation));
                    listed.push(Object::Dict(objr));
                }
                MergedKid::Written(written) => listed.push(numbered(written.number)),
                MergedKid::Element(_) => {}
            }
        }

        let props = element.props.as_deref();
        let unlinked = props.and_then(|props| props.unlinked.as_ref());
        let kind = unlinked.filter(|_| !is_linked).unwrap_or(&element.tag);
        let mut dict = Dict::new();
        dict.insert(Name::TYPE, Object::Name(self.names.intern(b"StructElem")));
        dict.insert(
            self.names.intern(b"S"),
            Object::Name(self.names.intern(kind)),
        );
        dict.insert(self.names.intern(b"P"), Object::Ref(parent));
        if let Some(page) = default {
            dict.insert(self.names.intern(b"Pg"), to.object(page as usize));
        }
        // `/K` is optional (Table 323) and an element kept empty states none, rather than an
        // empty array that says the same thing in more bytes.
        if !listed.is_empty() {
            dict.insert(self.names.intern(b"K"), Object::Array(listed));
        }
        if let Some(id) = id {
            dict.insert(
                self.names.intern(b"ID"),
                Object::String(PdfString::literal(id)),
            );
        }
        if let Some(props) = props {
            if props.namespace.is_some() {
                self.number_namespaces(to);
            }
            to.structure.mathml |= props
                .namespace
                .and_then(|namespace| self.own_namespace(namespace))
                .is_some_and(|at| self.namespaces[at].uri == MATHML_NAMESPACE);
            self.write_element_props(&mut dict, props, &to.structure.namespaces);
            // ISO 32000-2 14.13: the files associated with the element, numbered after
            // everything under it.
            if !props.files.is_empty() {
                let af = self.write_associated_files(&props.files);
                dict.insert(self.names.intern(b"AF"), af);
            }
        }
        self.objects.insert(reference.num, Object::Dict(dict));
        self.flush_many();
        Some(left)
    }

    /// Writes the element at `at` where a link it waited for is settled.
    pub(super) fn write_settled(&mut self, link: LinkAt, to: &mut Pages) {
        if let Some((at, within)) = to.structure.settle(link) {
            self.write_element(at, within, to);
        }
    }
}

/// What names the object of number `num` in another.
fn numbered(num: u32) -> Object {
    Object::Ref(ObjRef::new(num, 0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::{StreamedBuilder, Tag, Target, KIDS_LOOKED};
    use crate::dest::DestKind;
    use crate::trees::number_tree_lookup_of;
    use crate::write::WriteOptions;
    use crate::written_support::authored;
    use crate::CosDocument;

    fn streamed(builder: DocumentBuilder) -> StreamedBuilder<Vec<u8>> {
        let options = WriteOptions::default();
        builder
            .stream_to(Vec::new(), &options)
            .expect("nothing is refused")
    }

    /// The structure of a document that is streamed, as far as it is there.
    fn tree(builder: &DocumentBuilder) -> &Structure {
        &builder
            .stream
            .as_ref()
            .expect("it is streamed")
            .pages
            .structure
    }

    /// Every element of `doc`'s structure: how deep it is, its type, its identifier, and its
    /// kids, each sequence by its page and each link by its page and where it is there. Each
    /// is held to be in the `/ParentTree` as the element's.
    fn told(doc: &CosDocument) -> Vec<String> {
        let named = |dict: &Dict, key: &[u8]| doc.resolve_key(dict, doc.intern(key));
        let pages: Vec<ObjRef> = (0..crate::pages::count(doc))
            .map(|at| crate::pages::at(doc, at).expect("a page").reference)
            .collect();
        let place = |page: Option<ObjRef>| pages.iter().position(|at| Some(*at) == page);
        let catalog = doc.catalog().expect("a catalog");
        let root = named(&catalog, b"StructTreeRoot");
        let root = root.as_dict().expect("a structure");
        let parents = root.get(doc.intern(b"ParentTree")).expect("a parent tree");
        let entry = |holder: ObjRef, key: &[u8]| {
            let holder = doc.get(holder).expect("it is there");
            let key = named(holder.as_dict()?, key).as_int()?;
            number_tree_lookup_of(doc, parents, key)
        };
        let mut out = Vec::new();
        let first = root.get(doc.intern(b"K")).and_then(Object::as_array);
        let mut stack: Vec<(ObjRef, usize)> = first
            .and_then(|kids| Some((kids.first()?.as_objref()?, 0)))
            .into_iter()
            .collect();
        while let Some((at, depth)) = stack.pop() {
            let element = doc.get(at).expect("an element");
            let element = element.as_dict().expect("a dictionary");
            let own = element.get_ref(doc.intern(b"Pg"));
            let kids = named(element, b"K");
            let mut said = Vec::new();
            let mut under = Vec::new();
            for kid in kids.as_array().unwrap_or_default() {
                let (page, mcid) = match kid {
                    Object::Ref(kid) => {
                        said.push("element".to_owned());
                        under.push((*kid, depth + 1));
                        continue;
                    }
                    Object::Int(mcid) => (own, *mcid),
                    Object::Dict(kid) => {
                        let page = kid.get_ref(doc.intern(b"Pg"));
                        if let Some(link) = kid.get_ref(doc.intern(b"Obj")) {
                            let annotation = doc.get(link).expect("it is there");
                            let rect = named(annotation.as_dict().expect("a link"), b"Rect");
                            let corners = rect.as_array().unwrap_or_default().iter();
                            let corners: Vec<f64> = corners.filter_map(Object::as_number).collect();
                            let holder = entry(link, b"StructParent");
                            let named = doc.get(at).expect("an element");
                            assert_eq!(holder.as_deref(), Some(&*named), "of its link");
                            said.push(format!(
                                "link {} by {} on {:?}",
                                corners[2],
                                corners[3],
                                place(page)
                            ));
                            continue;
                        }
                        (page, named(kid, b"MCID").as_int().expect("a sequence"))
                    }
                    kid => panic!("a kid that is {kid:?}"),
                };
                let claims = entry(page.expect("a page"), b"StructParents");
                let claims = claims.as_ref().and_then(|claims| claims.as_array());
                let claim = claims.and_then(|claims| claims.get(usize::try_from(mcid).ok()?));
                assert_eq!(
                    claim.and_then(Object::as_objref),
                    Some(at),
                    "of its content"
                );
                said.push(format!("{mcid} on {:?}", place(page)));
            }
            stack.extend(under.into_iter().rev());
            let of = |key: &[u8]| match &*named(element, key) {
                Object::Name(name) => {
                    let name = doc.name_bytes(*name).expect("a name");
                    String::from_utf8_lossy(&name).into_owned()
                }
                Object::String(string) => String::from_utf8_lossy(&string.bytes).into_owned(),
                _ => "-".to_owned(),
            };
            out.push(format!(
                "{}{} {} on {:?}: {}",
                "  ".repeat(depth),
                of(b"S"),
                of(b"ID"),
                place(own),
                said.join(", ")
            ));
        }
        out
    }

    /// What the document `calls` build says of its structure, which is the same whether it
    /// is written whole or goes to a sink from its start.
    fn either_way(what: &str, calls: impl Fn(&mut DocumentBuilder)) -> Vec<String> {
        let mut builder = DocumentBuilder::new();
        calls(&mut builder);
        let doubled = builder.duplicate_element_ids();
        let whole = told(&authored(&format!("{what}, whole"), builder.finish()));
        let mut builder = streamed(DocumentBuilder::new());
        calls(&mut builder);
        assert_eq!(builder.duplicate_element_ids(), doubled, "{what}");
        let file = builder.finish().expect("a vector takes it");
        let told = told(&authored(&format!("{what}, streamed"), file));
        assert_eq!(told, whole, "{what}");
        told
    }

    const MARK: &[u8] = b"0 0 1 1 re f";

    /// Draws a table's rows `rows`, each a cell on this page, within the elements keyed 0
    /// and 1.
    fn rows(page: &mut PageBuilder, rows: std::ops::Range<u64>) {
        page.tagged_keyed(b"Table", 0, 0, |page| {
            page.tagged_keyed(b"TBody", 1, 1, |page| {
                for row in rows {
                    page.tagged_keyed(b"TR", 2 * row, 2 * row, |page| {
                        page.tagged_keyed(b"TD", 2 * row + 1, 2 * row + 1, |page| page.raw(MARK));
                    });
                }
            });
        });
    }

    /// **An element that is ended leaves its number**: of a table whose rows are ended as
    /// they are drawn, the last of each page on the next, the builder holds the table, its
    /// body and the row that goes on, however many rows there were, and of every other one
    /// the number its body lists it by. The document has the structure of the one that is
    /// written whole.
    #[test]
    fn an_ended_element_leaves_its_number() {
        const PAGES: u64 = 200;
        const ROWS: u64 = 5;
        let draw = |builder: &mut DocumentBuilder, page: u64| {
            builder.add_page(200.0, 100.0, |on| {
                rows(on, page * ROWS + 1..(page + 1) * ROWS + 2)
            });
            for row in page * ROWS + 1..=(page + 1) * ROWS {
                builder.end_elements(2 * row..=2 * row);
            }
        };
        let mut builder = streamed(DocumentBuilder::new());
        for page in 0..PAGES {
            draw(&mut builder, page);
            let tree = tree(&builder);
            assert_eq!(
                tree.open(),
                4,
                "the table, its body, and a row with its cell"
            );
            assert_eq!((tree.keyed.len(), tree.first_with.len()), (4, 4));
            let body = tree
                .first_with
                .get(&(0, 1))
                .and_then(|at| tree.element(*at));
            let kids = &body.expect("the body").kids;
            assert!(
                kids.rest.len() <= FEW,
                "{} of them are not listed",
                kids.rest.len()
            );
            let there = usize::try_from((page + 1) * ROWS + 1).expect("few enough");
            assert_eq!(kids.listed.len() + kids.rest.len(), there);
        }
        assert!(
            tree(&builder).arena.len() < 24,
            "an element's place is taken again"
        );
        let said = either_way("rows that are ended", |builder| {
            (0..PAGES).for_each(|page| draw(builder, page));
        });
        assert_eq!(said.len() as u64, 3 + 2 * (PAGES * ROWS + 1));
        // The row that goes on over a page has a cell with a sequence on each.
        assert_eq!(
            said[3..5],
            [
                "      TR - on Some(0): element",
                "        TD - on Some(0): 0 on Some(0)"
            ]
        );
        assert_eq!(
            said[13..15],
            [
                "      TR - on Some(0): element",
                "        TD - on Some(0): 5 on Some(0), 0 on Some(1)"
            ]
        );
    }

    /// **An ended element waits for its links**: one that leads to a name keeps its element
    /// until the name is there or the document ends, and an element whose link came to
    /// nothing is what it is without one. A link that is written whatever comes holds
    /// nothing back.
    #[test]
    fn an_ended_element_waits_for_its_links() {
        let calls = |builder: &mut DocumentBuilder| {
            let view = DestKind::Fit;
            let named = |name: &[u8]| Target::Named(name.to_vec());
            builder.add_page(200.0, 100.0, |page| {
                for (key, target) in [
                    (10, named(b"later")),
                    (20, named(b"never")),
                    (30, Target::Page { index: 2, view }),
                ] {
                    page.tagged_keyed(b"P", key, key, |page| {
                        let link = Tag::new(b"Link").keyed(key + 1, key + 1);
                        page.tagged_with(&link.unlinked(b"Span"), |page| page.raw(MARK));
                        let link = Tag::new(b"Link").keyed(key + 2, key + 2);
                        page.tagged_with(&link.unlinked(b"Span"), |page| {
                            page.raw(MARK);
                            assert!(page.link(0.0, 0.0, 10.0, key as f64, &target));
                        });
                    });
                    assert!(page.link_for(key + 1, 0.0, 0.0, 20.0, key as f64, &target));
                }
            });
            for key in [10, 20, 30] {
                builder.end_elements(key..=key);
            }
            builder.add_page(200.0, 100.0, |page| {
                page.tagged(b"P", |page| page.raw(MARK))
            });
            assert!(builder.add_named_destination(b"later", 1, view));
            // A link for an element that was ended belongs to none.
            builder.add_page(200.0, 100.0, |page| {
                page.tagged_keyed(b"P", 40, 40, |page| page.raw(MARK));
                assert!(page.link_for(11, 0.0, 0.0, 1.0, 1.0, &named(b"later")));
            });
        };
        let said = either_way("elements that wait for links", calls);
        let expected = [
            "Document - on None: element, element, element, element, element",
            "  P - on Some(0): element, element",
            "    Link - on Some(0): 0 on Some(0), link 20 by 10 on Some(0)",
            "    Link - on Some(0): 1 on Some(0), link 10 by 10 on Some(0)",
            "  P - on Some(0): element, element",
            "    Span - on Some(0): 2 on Some(0)",
            "    Span - on Some(0): 3 on Some(0)",
            "  P - on Some(0): element, element",
            "    Link - on Some(0): 4 on Some(0), link 20 by 30 on Some(0)",
            "    Link - on Some(0): 5 on Some(0), link 10 by 30 on Some(0)",
            "  P - on Some(1): 0 on Some(1)",
            "  P - on Some(2): 0 on Some(2)",
        ];
        assert_eq!(said, expected);
        let mut builder = streamed(DocumentBuilder::new());
        calls(&mut builder);
        // The two that lead nowhere yet, and the outermost ones that were not ended.
        assert_eq!(tree(&builder).open(), 2 + 2);
    }

    /// **Nothing waits for what is ended**: a link for an element that has not come when its
    /// key is ended is written and belongs to none, and an element that comes with the key
    /// then is another. Each element with one of the keys is ended, and none with another.
    #[test]
    fn a_link_for_an_element_that_never_came_belongs_to_none() {
        let draw = |page: &mut PageBuilder, keys: &[u64]| {
            for key in keys {
                page.tagged_keyed(b"P", *key, *key, |page| page.raw(MARK));
            }
        };
        let calls = |builder: &mut DocumentBuilder| {
            let target = Target::Uri("https://example.org/".to_owned());
            builder.add_page(200.0, 100.0, |page| {
                draw(page, &[3, 4, 6, 9]);
                for key in [2, 5, 7] {
                    assert!(page.link_for(key, 0.0, 0.0, 1.0, key as f64, &target));
                }
            });
            builder.end_elements(4..=6);
            builder.add_page(200.0, 100.0, |page| draw(page, &[2, 3, 5, 6, 7]));
        };
        let said = either_way("links for what never came", calls);
        let expected = [
            "Document - on None: element, element, element, element, element, element, element, \
             element",
            "  P - on Some(0): 0 on Some(0), 1 on Some(1)",
            "  P - on Some(0): 1 on Some(0)",
            "  P - on Some(0): 2 on Some(0)",
            "  P - on Some(1): 0 on Some(1), link 1 by 2 on Some(0)",
            "  P - on Some(1): 2 on Some(1)",
            "  P - on Some(1): 3 on Some(1)",
            "  P - on Some(1): 4 on Some(1), link 1 by 7 on Some(0)",
            "  P - on Some(0): 3 on Some(0)",
        ];
        assert_eq!(said, expected);
        let mut builder = streamed(DocumentBuilder::new());
        calls(&mut builder);
        assert_eq!(tree(&builder).unowned.len(), 0);
        assert_eq!(tree(&builder).open(), 6, "all but the two that were ended");
    }

    /// **What comes after an ended element reads after it**, whatever order it is given, as
    /// a page that opens the key again opens another; and the first element in reading order
    /// to carry an identifier has it, written before the others or not.
    #[test]
    fn what_was_ended_reads_first() {
        let said = either_way("elements out of their order", |builder| {
            let tag = |key: u64, order: u64| Tag::new(b"P").keyed(key, order);
            builder.add_page(200.0, 100.0, |page| {
                page.tagged_with(&tag(1, 10).id(b"one"), |page| page.raw(MARK));
                page.tagged_with(&tag(2, 30).id(b"two"), |page| page.raw(MARK));
                page.tagged_with(&tag(3, 20).id(b"two"), |page| page.raw(MARK));
                page.tagged_with(&tag(4, 40), |page| page.raw(MARK));
            });
            builder.end_elements(3..=3);
            builder.end_elements(9..=9);
            builder.add_page(200.0, 100.0, |page| {
                page.tagged_with(&tag(3, 5).id(b"one"), |page| page.raw(MARK));
                page.tagged_with(&tag(4, 15), |page| page.raw(MARK));
                page.tagged_with(&tag(5, 35), |page| page.raw(MARK));
            });
        });
        let expected = [
            "Document - on None: element, element, element, element, element, element",
            "  P one on Some(0): 0 on Some(0)",
            "  P two on Some(0): 2 on Some(0)",
            "  P - on Some(1): 0 on Some(1)",
            "  P - on Some(0): 1 on Some(0)",
            "  P - on Some(1): 2 on Some(1)",
            "  P - on Some(1): 1 on Some(1), 3 on Some(0)",
        ];
        assert_eq!(said, expected);
    }

    /// **An element without a key reads where it is drawn**: after what was drawn before it in
    /// the one that it is in, whatever order that has, and before what that draws next; so it
    /// does where the two go on to the next page, on which each goes on from what it has on
    /// this, and where that one was continued at an order between two that it has; and one of
    /// the outermost reads after the others there are. One with a key reads where its order
    /// says.
    #[test]
    fn an_element_without_a_key_reads_where_it_is_drawn() {
        fn mark(page: &mut PageBuilder) {
            page.raw(MARK);
        }
        let said = either_way("elements without a key among some with one", |builder| {
            builder.add_page(200.0, 100.0, |page| {
                page.tagged(b"H1", mark);
                page.tagged_keyed(b"P", 1, 10, |page| {
                    mark(page);
                    page.tagged(b"Span", mark);
                    mark(page);
                });
                page.tagged(b"Note", mark);
                assert!(page.open_tag(&Tag::new(b"P").keyed(2, 20)));
                mark(page);
                page.tagged_keyed(b"Em", 3, 25, mark);
                mark(page);
                assert!(page.open_tag(&Tag::new(b"Span")));
                mark(page);
            });
            builder.add_page(200.0, 100.0, |page| {
                mark(page);
                assert!(page.close_tag());
                page.tagged(b"Em", mark);
                mark(page);
                assert!(page.close_tag());
                page.tagged(b"Note", mark);
                page.tagged_keyed(b"P", 4, 15, mark);
                assert!(page.open_tag(&Tag::new(b"Div")));
                page.tagged_keyed(b"P", 7, 7, mark);
            });
            builder.add_page(200.0, 100.0, |page| {
                mark(page);
                assert!(page.close_tag());
                page.tagged_keyed(b"P", 5, 30, |page| {
                    page.tagged_keyed(b"Figure", 6, 40, mark);
                    assert!(page.continue_at(31));
                    page.tagged(b"Span", mark);
                    assert!(page.continue_at(32));
                    mark(page);
                    page.tagged(b"Em", mark);
                    mark(page);
                });
            });
        });
        let expected = [
            "Document - on None: element, element, element, element, element, element, element, \
             element",
            "  H1 - on Some(0): 0 on Some(0)",
            "  P - on Some(0): 1 on Some(0), element, 3 on Some(0)",
            "    Span - on Some(0): 2 on Some(0)",
            "  Note - on Some(0): 4 on Some(0)",
            "  P - on Some(1): 4 on Some(1)",
            "  P - on Some(0): 5 on Some(0), element, 7 on Some(0), element, element, 2 on Some(1)",
            "    Em - on Some(0): 6 on Some(0)",
            "    Span - on Some(0): 8 on Some(0), 0 on Some(1)",
            "    Em - on Some(1): 1 on Some(1)",
            "  Note - on Some(1): 3 on Some(1)",
            "  Div - on Some(1): element, 0 on Some(2)",
            "    P - on Some(1): 5 on Some(1)",
            "  P - on Some(2): element, 3 on Some(2), element, element, 5 on Some(2)",
            "    Span - on Some(2): 2 on Some(2)",
            "    Em - on Some(2): 4 on Some(2)",
            "    Figure - on Some(2): 1 on Some(2)",
        ];
        assert_eq!(said, expected);
    }

    /// **An identifier is the first's to carry it in reading order**, which is that of the
    /// tree: elements in different ones read as those do, whatever they are given themselves,
    /// and one reads before those in it. One that is ended has it where none that is there
    /// reads before it, and what comes later does not take it. So it is whether the document
    /// is written whole or goes to a sink, and an identifier that is given twice is named by
    /// either.
    #[test]
    fn an_identifier_is_the_first_elements_to_carry_it() {
        fn span(page: &mut PageBuilder, id: &[u8]) {
            page.tagged_with(&Tag::new(b"Span").id(id), |page| page.raw(MARK));
        }
        let calls = |builder: &mut DocumentBuilder| {
            builder.add_page(200.0, 100.0, |page| {
                page.tagged_keyed(b"Div", 1, 1, |page| page.raw(MARK));
                page.tagged_keyed(b"P", 2, 20, |page| span(page, b"open"));
                page.tagged_keyed(b"P", 3, 10, |page| span(page, b"open"));
                page.tagged_keyed(b"P", 4, 40, |page| span(page, b"ended after"));
                page.tagged_keyed(b"P", 5, 30, |page| span(page, b"ended after"));
                page.tagged_keyed(b"P", 6, 50, |page| span(page, b"ended first"));
                page.tagged_with(&Tag::new(b"P").keyed(7, 60).id(b"around"), |page| {
                    span(page, b"around");
                });
                for key in [8, 9] {
                    page.tagged_keyed(b"P", key, 10 * key, |page| {
                        page.tagged_with(
                            &Tag::new(b"Span").keyed(99, 0).id(b"twice keyed"),
                            |on| {
                                on.raw(MARK);
                            },
                        );
                    });
                }
                span(page, b"once");
            });
            builder.end_elements(4..=4);
            builder.end_elements(6..=7);
            builder.add_page(200.0, 100.0, |page| {
                page.tagged_keyed(b"Div", 1, 1, |page| {
                    span(page, b"open");
                    span(page, b"ended first");
                });
            });
        };
        let said = either_way("identifiers given twice", calls);
        let expected = [
            "Document - on None: element, element, element, element, element, element, element, \
             element, element, element",
            "  Div - on Some(0): 0 on Some(0), element, element",
            "    Span open on Some(1): 0 on Some(1)",
            "    Span - on Some(1): 1 on Some(1)",
        ];
        assert_eq!(said[..expected.len()], expected);
        assert_eq!(said[said.len() - 1], "  Span once on Some(0): 9 on Some(0)");
        let having = |id: &str| -> Vec<usize> {
            let having = |line: &String| line.contains(&format!(" {id} on"));
            (0..said.len()).filter(|at| having(&said[*at])).collect()
        };
        let mut builder = DocumentBuilder::new();
        calls(&mut builder);
        let doubled = builder.duplicate_element_ids();
        let doubled: Vec<&str> = doubled
            .iter()
            .map(|id| std::str::from_utf8(id).expect("text"))
            .collect();
        let ids = [
            "around",
            "ended after",
            "ended first",
            "open",
            "twice keyed",
        ];
        assert_eq!(doubled, ids);
        for id in ids {
            assert_eq!(having(id).len(), 1, "{id}: {said:#?}");
        }
        // Of the two that were there the one that was not ended reads first; the one that was
        // ended first keeps its own, whatever comes to read before it; and so does what is
        // around another.
        let at = |id: &str| said[having(id)[0]].as_str();
        assert_eq!(
            at("ended after"),
            "    Span ended after on Some(0): 4 on Some(0)"
        );
        assert_eq!(
            at("ended first"),
            "    Span ended first on Some(0): 5 on Some(0)"
        );
        assert_eq!(at("around"), "  P around on Some(0): element");
        assert_eq!(
            at("twice keyed"),
            "    Span twice keyed on Some(0): 7 on Some(0)"
        );
    }

    /// **An identifier that many elements carry costs what the elements do**: where a heading
    /// has it that reads before them all, each that is ended is held to that one, and not to
    /// all of the others.
    #[test]
    fn an_identifier_of_many_elements_costs_the_elements() {
        const ROWS: u64 = 4096;
        let mut builder = streamed(DocumentBuilder::new());
        builder.add_page(200.0, 100.0, |page| {
            for key in 0..=ROWS {
                let tag = Tag::new(b"P").keyed(key, key).id(b"row");
                page.tagged_with(&tag, |page| page.raw(MARK));
            }
        });
        KIDS_LOOKED.with(|looked| looked.set(0));
        builder.end_elements(1..=ROWS);
        let looked = KIDS_LOOKED.with(core::cell::Cell::get);
        let rows = usize::try_from(ROWS).expect("a number");
        assert!(
            looked <= 16 * rows,
            "{rows} rows looked at {looked} elements"
        );
        assert_eq!(builder.duplicate_element_ids(), [b"row"]);
        let doc = authored(
            "an identifier of many elements",
            builder.finish().expect("a vector takes it"),
        );
        let told = told(&doc);
        assert_eq!(told[1], "  P row on Some(0): 0 on Some(0)");
        assert!(told[2..]
            .iter()
            .all(|line| line.starts_with("  P - on Some(0)")));
        assert_eq!(told.len(), rows + 2);
    }

    /// **The direction of an element may be stated after its pages**, and is written where
    /// none of them said it: before the element is ended, and not after.
    #[test]
    fn a_direction_is_stated_after_the_pages() {
        use LayoutWritingMode::{LrTb, RlTb};
        let calls = |builder: &mut DocumentBuilder| {
            let tag = |key: u64| Tag::new(b"P").keyed(key, key);
            builder.add_page(200.0, 100.0, |page| {
                for key in 1..=4 {
                    page.tagged_with(&tag(key), |page| page.raw(MARK));
                }
                page.tagged_with(&tag(5).writing_mode(LrTb), |page| page.raw(MARK));
            });
            builder.state_writing_mode(1, RlTb);
            builder.state_writing_mode(5, RlTb);
            builder.end_elements(1..=2);
            builder.add_page(200.0, 100.0, |page| {
                page.tagged_with(&tag(3), |page| page.raw(MARK));
            });
            builder.state_writing_mode(2, RlTb);
            builder.state_writing_mode(3, LrTb);
            builder.state_writing_mode(9, RlTb);
        };
        let modes = |doc: &CosDocument| -> Vec<String> {
            let of = |dict: &Dict, key: &[u8]| doc.resolve_key(dict, doc.intern(key));
            let catalog = doc.catalog().expect("a catalog");
            let root = of(&catalog, b"StructTreeRoot");
            let kids = of(root.as_dict().expect("a structure"), b"K");
            let document = doc.resolve(&kids.as_array().expect("one is in it")[0]);
            let kids = of(document.as_dict().expect("an element"), b"K");
            let kids = kids.as_array().expect("some are in it").iter();
            let said = kids.map(|kid| {
                let element = doc.resolve(kid);
                let said = of(element.as_dict().expect("an element"), b"A");
                let mode = said.as_dict().map(|said| of(said, b"WritingMode"));
                match mode.as_deref() {
                    Some(Object::Name(mode)) => {
                        let mode = doc.name_bytes(*mode).expect("a name");
                        String::from_utf8_lossy(&mode).into_owned()
                    }
                    _ => "-".to_owned(),
                }
            });
            said.collect()
        };
        let mut builder = DocumentBuilder::new();
        calls(&mut builder);
        assert_eq!(builder.pages_there(), 2);
        let whole = modes(&authored("directions, whole", builder.finish()));
        assert_eq!(whole, ["RlTb", "-", "LrTb", "-", "LrTb"]);
        let mut builder = streamed(DocumentBuilder::new());
        calls(&mut builder);
        assert_eq!(builder.pages_there(), 2);
        let file = builder.finish().expect("a vector takes it");
        assert_eq!(modes(&authored("directions, streamed", file)), whole);
    }

    /// **A key merges an element with its own siblings only, and a keyed
    /// link goes to the first element in the tree carrying the key** — what
    /// the walks the indexes replaced answered. `Span` 7 is written under
    /// `P` 1 on the first and third pages and under `Div` 2 on the second,
    /// which links to key 7: the two `P`s and their spans merge, the `Div`'s
    /// span stays its own, and the link joins the `P`'s span, the first in
    /// the tree, after both of its sequences.
    #[test]
    fn a_key_merges_among_siblings_and_a_keyed_link_finds_the_first() {
        let target = Target::Uri("https://example.org/".to_string());
        let builder = DocumentBuilder::new();
        let page_with = |parent: &[u8], key: u64, order: u64| {
            let mut page = builder.begin_page(200.0, 200.0);
            page.tagged_keyed(parent, key, order, |page| {
                page.tagged_keyed(b"Span", 7, order + 1, |page| page.raw(b"0 0 1 1 re f"));
            });
            page
        };
        let first = page_with(b"P", 1, 0);
        let mut second = page_with(b"Div", 2, 10);
        assert!(second.link_for(7, 0.0, 0.0, 1.0, 1.0, &target));
        let third = page_with(b"P", 1, 20);

        let mut tree = Structure::default();
        for (at, page) in [first, second, third].into_iter().enumerate() {
            tree.fold(at, page.tag_roots, page.next_mcid, None);
            tree.own_links(at, &page.links);
        }
        let elements: Vec<&Merged> = tree.arena.iter().flatten().collect();
        let tags: Vec<&[u8]> = elements.iter().map(|element| &element.tag[..]).collect();
        assert_eq!(tags, [&b"P"[..], b"Span", b"Div", b"Span"]);
        assert!(matches!(
            tree.roots.rest.as_slice(),
            [MergedKid::Element(0), MergedKid::Element(2)]
        ));
        let kids = |at: usize| -> Vec<(u32, u32)> {
            let kids = elements[at].kids.rest.iter();
            kids.filter_map(|kid| match kid {
                MergedKid::Content { page, mcid, .. } => Some((*page, *mcid)),
                _ => None,
            })
            .collect()
        };
        // Each span's sequence is its page's first id: the paragraph's own
        // sequences around it drew nothing and were taken back.
        assert_eq!(kids(1), [(0, 0), (2, 0)]);
        assert_eq!(kids(3), [(1, 0)]);
        assert_eq!(elements[1].owned, [(1, 0)]);
        assert!(elements[3].owned.is_empty());
    }
}
