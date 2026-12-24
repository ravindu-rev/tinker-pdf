//! What the structure tree says of what is drawn no longer, or no longer whole (14.7).
//!
//! An element says in words what the content in it is, for whoever does not see that (14.9).
//! Where some of the content went, that says what it was: so the element says none of it any
//! more, and neither does one that it is in. An element that is left with nothing goes, out of
//! the one it was in and out of the trees that find it, unless what is around it would then be
//! another table, or a heading would stand too far below the one before it.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use super::trees::{TreeChanges, TreeKey};
use super::{without, DocumentEditor};
use crate::limits;
use crate::object::{Dict, ObjRef, Object};
use crate::resolve::Resolve;
use crate::text_string::{decode_text_string, encode_text_string};

/// Something that is drawn and that an element may have: the marked content of a page or of
/// another stream, by the number of that and the content's own (14.7.4.2), or an object as a
/// whole (14.7.4.3), which has none.
pub type DrawnItem = (u32, Option<i64>);

/// What the elements of a structure tree said of what is drawn no longer.
#[derive(Clone, Debug, Default)]
pub struct Unsaid {
    /// How many of them say no words any more, or went.
    pub elements: usize,
    /// What they had for its text (14.9.4).
    pub texts: Vec<String>,
}

/// How many elements of a tree are read, and how many kids of theirs.
const MOST_ELEMENTS: usize = 1 << 18;
const MOST_KIDS: usize = 1 << 21;

/// What says in words what the content of an element is (14.9.3 to 14.9.6).
const IN_WORDS: [&[u8]; 4] = [b"ActualText", b"Alt", b"E", b"Phoneme"];

/// What stands for a description there is none of any more, where one is asked for.
const NOT_SAID: &str = "[\u{2026}]";

/// The elements of a structure tree, by what they have.
#[derive(Clone, Debug, Default)]
pub struct Holders {
    of: HashMap<DrawnItem, Vec<ObjRef>>,
    places: HashMap<u32, Place>,
    /// The headings, in the order they are read in, and the level of each.
    headings: Vec<(u32, u8)>,
    /// The elements that are in no other, in that order.
    outermost: Vec<u32>,
    /// Those that nothing is left in and that stay for the ones after them.
    kept: BTreeSet<ObjRef>,
}

/// Where an element stands in its tree.
#[derive(Clone, Copy, Debug)]
struct Place {
    /// The element it is in, where that is not the root.
    above: Option<ObjRef>,
    /// The page that its content is on where that does not say so.
    page: Option<u32>,
    kind: Kind,
    /// How many items there are in it, and in what is in it.
    items: usize,
}

/// What an element is, as far as it is a part of something that is not to be broken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// A heading of a level (14.8.4.3.2).
    Heading(u8),
    /// A table, or characters with others that go with them (14.8.4.3.4, 14.8.4.4).
    Whole,
    /// A part of one of those.
    Part,
    /// One that is told by its description.
    Figure,
    /// One that is there for an annotation (14.8.4.4.2).
    Annot,
    Other,
}

/// The types that are one of those.
const KINDS: [(&[u8], Kind); 23] = [
    (b"H1", Kind::Heading(1)),
    (b"H2", Kind::Heading(2)),
    (b"H3", Kind::Heading(3)),
    (b"H4", Kind::Heading(4)),
    (b"H5", Kind::Heading(5)),
    (b"H6", Kind::Heading(6)),
    (b"Table", Kind::Whole),
    (b"Ruby", Kind::Whole),
    (b"Warichu", Kind::Whole),
    (b"TR", Kind::Part),
    (b"TH", Kind::Part),
    (b"TD", Kind::Part),
    (b"THead", Kind::Part),
    (b"TBody", Kind::Part),
    (b"TFoot", Kind::Part),
    (b"RB", Kind::Part),
    (b"RT", Kind::Part),
    (b"RP", Kind::Part),
    (b"WT", Kind::Part),
    (b"WP", Kind::Part),
    (b"Figure", Kind::Figure),
    (b"Formula", Kind::Figure),
    (b"Annot", Kind::Annot),
];

/// One kid of an element.
enum Kid {
    Item(DrawnItem),
    Element(ObjRef),
}

impl Holders {
    /// Whether no element has anything that is drawn.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.of.is_empty()
    }

    /// What the elements have, in no order.
    pub fn items(&self) -> impl Iterator<Item = DrawnItem> + '_ {
        self.of.keys().copied()
    }

    /// Whether an element has `item`.
    #[must_use]
    pub fn has(&self, item: DrawnItem) -> bool {
        self.of.contains_key(&item)
    }

    /// The element that `element` is in, and those that is in.
    fn around(&self, element: u32) -> impl Iterator<Item = ObjRef> + '_ {
        let above = |element: u32| self.places.get(&element)?.above;
        std::iter::successors(above(element), move |element| above(element.num))
    }

    /// Counts `items` more in `element`, and so in those that is in.
    fn have_more(&mut self, element: ObjRef, items: usize) {
        let around: Vec<ObjRef> = self.around(element.num).collect();
        for element in around.iter().chain([&element]) {
            if let Some(place) = self.places.get_mut(&element.num) {
                place.items += items;
            }
        }
    }

    fn is_bare(&self, element: u32) -> bool {
        self.places
            .get(&element)
            .is_none_or(|place| place.items == 0)
    }

    /// Whether the part `element` is one of something that something is left of.
    fn is_part_of_more(&self, element: u32) -> bool {
        let is = |element: u32, kind: Kind| {
            self.places
                .get(&element)
                .is_some_and(|place| place.kind == kind)
        };
        let whole = || {
            self.around(element)
                .find(|around| is(around.num, Kind::Whole))
        };
        is(element, Kind::Part) && whole().is_some_and(|whole| !self.is_bare(whole.num))
    }

    /// The elements left with nothing that stay: the headings without which the next one that
    /// is not would stand more than a level below the one before it, what those are in, and
    /// the first of the tree where nothing is left in any.
    fn standing(&self) -> HashSet<u32> {
        // The level of the next heading that is not bare, for each.
        let mut after: Vec<Option<u8>> = Vec::with_capacity(self.headings.len());
        let mut next = None;
        for (heading, level) in self.headings.iter().rev() {
            after.push(next);
            if !self.is_bare(*heading) {
                next = Some(*level);
            }
        }
        let mut standing = HashSet::new();
        if self.outermost.iter().all(|element| self.is_bare(*element)) {
            standing.extend(self.outermost.first());
        }
        let mut before = 0u8;
        for ((heading, level), next) in self.headings.iter().zip(after.iter().rev()) {
            if self.is_bare(*heading) {
                let is_let = next.is_none_or(|next| next <= before + 1);
                if is_let || *level > before + 1 {
                    continue;
                }
                standing.insert(*heading);
                standing.extend(self.around(*heading).map(|around| around.num));
            }
            before = *level;
        }
        standing
    }
}

impl DocumentEditor {
    /// The structure tree's root and what it is.
    pub(super) fn structure_root(&self) -> Option<(ObjRef, Dict)> {
        let catalog = self.catalog()?;
        self.dictionary_at(catalog.get_ref(self.intern(b"StructTreeRoot"))?)
    }

    /// The elements of the structure tree by what they have, as far as that is read.
    ///
    /// Plumbing, hidden as [`DocumentEditor::record_copy`] is and for its reason: a
    /// redaction reads it once for all the pages that it is of.
    #[doc(hidden)]
    #[must_use]
    pub fn holders(&self) -> Holders {
        let mut holders = Holders::default();
        let Some((_, tree)) = self.structure_root() else {
            return holders;
        };
        let kinds = KINDS.map(|(name, kind)| (self.intern(name), kind));
        let roles = Resolve::resolve_key(self, &tree, self.intern(b"RoleMap"));
        let (mut kids_left, page_key) = (MOST_KIDS, self.intern(b"Pg"));
        // What says no page is on the one there is.
        let only = match self.page_refs()[..] {
            [page] => Some(page.num),
            _ => None,
        };
        // The next is the last. With each is what it is in and the page that has, and how
        // deep it is.
        let mut next: Vec<(ObjRef, Option<ObjRef>, Option<u32>, u32)> = Vec::new();
        for kid in self.kids_of(&tree).iter().rev() {
            if let Some(Kid::Element(element)) = self.kid(kid, None) {
                next.push((element, None, only, 0));
            }
        }
        let mut unread: HashSet<u32> = HashSet::new();
        while let Some((element, above, page, depth)) = next.pop() {
            if holders.places.contains_key(&element.num) {
                continue;
            }
            // What is not read may have something, and so what it is in has.
            let is_over = kids_left == 0 || holders.places.len() >= MOST_ELEMENTS;
            if is_over || depth > limits::MAX_NEST_DEPTH {
                if let Some(above) = above.filter(|above| unread.insert(above.num)) {
                    holders.have_more(above, 1);
                }
                continue;
            }
            let Some((_, dict)) = self.dictionary_at(element) else {
                continue;
            };
            let page = dict.get_ref(page_key).map(|page| page.num).or(page);
            let kind = self
                .type_among(&roles, &dict, &kinds)
                .unwrap_or(Kind::Other);
            let place = Place {
                above,
                page,
                kind,
                items: 0,
            };
            holders.places.insert(element.num, place);
            if above.is_none() {
                holders.outermost.push(element.num);
            }
            if let Kind::Heading(level) = kind {
                holders.headings.push((element.num, level));
            }
            let kids = self.kids_of(&dict);
            kids_left = kids_left.saturating_sub(kids.len());
            if kids_left == 0 {
                holders.have_more(element, 1);
                continue;
            }
            let mut items = 0;
            for kid in kids.iter().rev() {
                match self.kid(kid, page) {
                    Some(Kid::Item(item)) => {
                        let having = holders.of.entry(item).or_default();
                        if having.last() != Some(&element) {
                            having.push(element);
                        }
                        items += 1;
                    }
                    Some(Kid::Element(kid)) => {
                        next.push((kid, Some(element), page, depth + 1));
                    }
                    None => {}
                }
            }
            if items > 0 {
                holders.have_more(element, items);
            }
        }
        holders
    }

    /// What `kid` is, one of an element whose content is on `page` where that says nothing
    /// else.
    fn kid(&self, kid: &Object, page: Option<u32>) -> Option<Kid> {
        let (end, held) = match kid.as_objref() {
            Some(kid) => {
                let (end, held) = self.object_behind(kid)?;
                (Some(end), held)
            }
            None => (None, Arc::new(kid.clone())),
        };
        if let Some(mcid) = held.as_int() {
            return Some(Kid::Item((page?, Some(mcid))));
        }
        let held = held.as_dict()?;
        let named = |key: &[u8]| {
            let end = held.get_ref(self.intern(key))?;
            self.object_behind(end).map(|(end, _)| end.num)
        };
        if self.is_of_type(held, b"MCR") {
            let mcid = Resolve::resolve_key(self, held, self.intern(b"MCID")).as_int()?;
            let within = named(b"Stm").or_else(|| named(b"Pg")).or(page)?;
            return Some(Kid::Item((within, Some(mcid))));
        }
        if self.is_of_type(held, b"OBJR") {
            return Some(Kid::Item((named(b"Obj")?, None)));
        }
        end.map(Kid::Element)
    }

    /// Has the structure tree say no more of the items `lost` than is left of them: of one
    /// that is `true` nothing is. Returns what they said.
    ///
    /// What says in words what they are goes from the elements that have them, and from those
    /// around these; a `Figure` or a `Formula`, which is told by its description, is given
    /// one that says nothing. What nothing is left of goes from its element, and an element
    /// with nothing in it from the tree, but for
    ///
    /// - a cell or a row of a table that something is left of, and what is like that: the
    ///   others would be another table;
    /// - a heading without which the next would stand more than a level below the one before;
    /// - the first element of a tree that nothing is left in.
    ///
    /// An `Annot` that is left with something and with no annotation is a `Span`.
    ///
    /// Plumbing, hidden as [`DocumentEditor::record_copy`] is and for its reason: that
    /// something is drawn no longer is the redaction's to know.
    #[doc(hidden)]
    pub fn leave_items(
        &mut self,
        holders: &mut Holders,
        lost: &BTreeMap<DrawnItem, bool>,
    ) -> Unsaid {
        let _entry = self.enter("leave_items");
        let mut unsaid = Unsaid::default();
        let Some((root, tree)) = self.structure_root() else {
            return unsaid;
        };
        let mut having: BTreeMap<ObjRef, BTreeSet<DrawnItem>> = BTreeMap::new();
        let mut told: BTreeSet<ObjRef> = BTreeSet::new();
        for (item, is_gone) in lost {
            let of = match is_gone {
                true => holders.of.remove(item),
                false => holders.of.get(item).cloned(),
            };
            for element in of.unwrap_or_default() {
                let gone = having.entry(element).or_default();
                if *is_gone {
                    gone.insert(*item);
                }
                told.insert(element);
                told.extend(holders.around(element.num));
            }
        }
        if told.is_empty() {
            return unsaid;
        }

        // What is left in each.
        let mut left: BTreeMap<ObjRef, (Dict, Vec<Object>)> = BTreeMap::new();
        let mut references: Vec<ObjRef> = Vec::new();
        for (element, gone) in &having {
            let Some((_, mut dict)) = self.dictionary_at(*element).filter(|_| !gone.is_empty())
            else {
                continue;
            };
            let page = holders
                .places
                .get(&element.num)
                .and_then(|place| place.page);
            let mut kids = self.kids_of(&dict);
            let before = kids.len();
            kids.retain(|kid| {
                let item = match self.kid(kid, page) {
                    Some(Kid::Item(item)) => gone.contains(&item),
                    _ => false,
                };
                references.extend(kid.as_objref().filter(|_| item));
                !item
            });
            let fewer = before - kids.len();
            let place = holders.places.get_mut(&element.num);
            if let Some(place) = place.filter(|place| place.kind == Kind::Annot) {
                let is_there =
                    |kid: &Object| matches!(self.kid(kid, page), Some(Kid::Item((_, None))));
                if !kids.iter().any(is_there) {
                    place.kind = Kind::Other;
                    let span = Object::Name(self.intern(b"Span"));
                    dict.insert(self.intern(b"S"), span);
                }
            }
            let around: Vec<ObjRef> = holders.around(element.num).collect();
            for element in around.iter().chain([element]) {
                if let Some(place) = holders.places.get_mut(&element.num) {
                    place.items = place.items.saturating_sub(fewer);
                }
            }
            left.insert(*element, (dict, kids));
        }

        // Those that nothing is left in: the ones that stayed for one that may be gone by now
        // among them. The outermost go, with what is in them.
        let mut bare = crate::sort::set(left.keys().copied());
        if !bare.is_empty() {
            bare.append(&mut holders.kept);
            bare.retain(|element| holders.is_bare(element.num));
        }
        let standing = match bare.is_empty() {
            true => HashSet::new(),
            false => holders.standing(),
        };
        let mut goes: BTreeMap<Option<ObjRef>, BTreeSet<ObjRef>> = BTreeMap::new();
        for element in &bare {
            let within = std::iter::once(*element).chain(holders.around(element.num));
            let its = within.take_while(|element| {
                let stays = standing.contains(&element.num) || holders.is_part_of_more(element.num);
                holders.is_bare(element.num) && !stays
            });
            if let Some(element) = its.last() {
                let place = holders.places.get(&element.num);
                let above = place.and_then(|place| place.above);
                goes.entry(above).or_default().insert(element);
            }
        }
        let mut removed: BTreeMap<u32, Dict> = BTreeMap::new();
        for (above, its) in goes {
            let around = above.unwrap_or(root);
            if let Entry::Vacant(new) = left.entry(around) {
                let Some((_, dict)) = self.dictionary_at(around) else {
                    continue;
                };
                let kids = self.kids_of(&dict);
                new.insert((dict, kids));
            }
            let Some((_, kids)) = left.get_mut(&around) else {
                continue;
            };
            // A reference to one leads there itself, but for one to another reference.
            let named = crate::sort::set(kids.iter().filter_map(Object::as_objref));
            let is_led = !its.is_subset(&named);
            let end = |kid: &Object| {
                let kid = kid.as_objref()?;
                match is_led {
                    true => self.object_behind(kid).map(|(end, _)| end),
                    false => Some(kid),
                }
            };
            let ends: Vec<Option<ObjRef>> = kids.iter().map(end).collect();
            let mut ends = ends.into_iter();
            kids.retain(|_| ends.next().flatten().is_none_or(|end| !its.contains(&end)));
            for element in its {
                self.all_below(holders, element, &mut removed);
            }
        }

        for element in removed.values() {
            unsaid.texts.extend(self.text_of_element(element));
        }
        let words = IN_WORDS.map(|key| self.intern(key));
        let version = self.text_version();
        for element in &told {
            if removed.contains_key(&element.num) {
                continue;
            }
            let held = left.get(element).map(|(dict, _)| dict.clone());
            let held = held.or_else(|| self.dictionary_at(*element).map(|(_, dict)| dict));
            let Some(mut dict) = held else {
                continue;
            };
            if !words.iter().any(|key| dict.contains_key(*key)) {
                continue;
            }
            unsaid.texts.extend(self.text_of_element(&dict));
            for key in words {
                dict = without(&dict, key);
            }
            let place = holders.places.get(&element.num);
            if place.is_some_and(|place| place.kind == Kind::Figure) {
                let not_said = encode_text_string(NOT_SAID, version);
                dict.insert(self.intern(b"Alt"), Object::String(not_said));
            }
            unsaid.elements += 1;
            match left.get_mut(element) {
                Some((held, _)) => *held = dict,
                None => {
                    self.put_dict_stated(*element, dict);
                }
            }
        }
        for (element, (dict, kids)) in left {
            if !removed.contains_key(&element.num) {
                self.put_kids(element, &dict, kids);
            }
        }
        unsaid.elements += removed.len();

        self.forget_lost(root, &tree, lost);
        let ids = removed.values().filter_map(|element| {
            let id = Resolve::resolve_key(self, element, self.intern(b"ID"));
            id.as_string().map(|id| id.bytes.to_vec())
        });
        let ids = ids.collect();
        let removed: HashSet<u32> = removed.into_keys().collect();
        self.forget_ids((root, &tree), &removed, ids);
        for element in &removed {
            self.delete(ObjRef::new(*element, 0));
            holders.places.remove(element);
        }
        for reference in references {
            self.delete(reference);
        }
        if !removed.is_empty() {
            let is_left = |element: &u32| !removed.contains(element);
            holders.headings.retain(|(heading, _)| is_left(heading));
            holders.outermost.retain(is_left);
        }
        bare.retain(|element| standing.contains(&element.num) && !removed.contains(&element.num));
        holders.kept.append(&mut bare);
        unsaid
    }

    /// What `element` has for the text of its content.
    fn text_of_element(&self, element: &Dict) -> Option<String> {
        let text = Resolve::resolve_key(self, element, self.intern(b"ActualText"));
        text.as_string().map(|text| decode_text_string(&text.bytes))
    }

    /// `element` and the elements that stand in it, however deep, that are not in `out` yet.
    fn all_below(&self, holders: &Holders, element: ObjRef, out: &mut BTreeMap<u32, Dict>) {
        let mut next = vec![element];
        while let Some(element) = next.pop() {
            if out.contains_key(&element.num) {
                continue;
            }
            let Some((_, dict)) = self.dictionary_at(element) else {
                continue;
            };
            // One may be named by another as well than the one it stands in.
            let stands_in = |kid: &ObjRef| {
                let place = holders.places.get(&kid.num);
                place.is_some_and(|place| place.above == Some(element))
            };
            let kids = self.kids_of(&dict);
            next.extend(kids.iter().filter_map(|kid| match self.kid(kid, None) {
                Some(Kid::Element(kid)) => Some(kid).filter(stands_in),
                _ => None,
            }));
            out.insert(element.num, dict);
        }
    }

    /// Has the parent tree of `tree`, whose root is `root`, have no element for those of
    /// `lost` that nothing is left of (14.7.4.4).
    fn forget_lost(&mut self, root: ObjRef, tree: &Dict, lost: &BTreeMap<DrawnItem, bool>) {
        let parents = self.intern(b"ParentTree");
        let Some(parent_tree) = tree.get(parents) else {
            return;
        };
        let [of_many, of_one] =
            [&b"StructParents"[..], b"StructParent"].map(|key| self.intern(key));
        let mut gone: BTreeMap<TreeKey<'static>, Vec<i64>> = BTreeMap::new();
        for ((within, mcid), _) in lost.iter().filter(|(_, is_gone)| **is_gone) {
            let held = self.object_behind(ObjRef::new(*within, 0));
            let Some(dict) = held.as_ref().and_then(|(_, held)| held.as_dict()) else {
                continue;
            };
            let key = if mcid.is_some() { of_many } else { of_one };
            if let Some(key) = Resolve::resolve_key(self, dict, key).as_int() {
                let its = gone.entry(TreeKey::Number(key)).or_default();
                its.extend(*mcid);
            }
        }
        let keys = gone.keys().copied().collect();
        let mut changes: TreeChanges<'_> = BTreeMap::new();
        for (key, value) in self.tree_values(parent_tree, &keys) {
            let its = gone.remove(&key).unwrap_or_default();
            let held = Resolve::resolve(self, &value);
            let Some(list) = held.as_array().filter(|_| !its.is_empty()) else {
                // It is an object's, which has one element.
                if its.is_empty() && held.as_array().is_none() {
                    changes.insert(key, None);
                }
                continue;
            };
            let mut list = list.to_vec();
            for mcid in its {
                let at = usize::try_from(mcid).ok();
                if let Some(entry) = at.and_then(|at| list.get_mut(at)) {
                    *entry = Object::Null;
                }
            }
            match value
                .as_objref()
                .and_then(|value| self.object_behind(value))
            {
                Some((at, _)) => self.put_stated(at, Object::Array(list)),
                None => {
                    changes.insert(key, Some(Object::Array(list)));
                }
            }
        }
        if let Some(changed) = self.change_tree(parent_tree, &changes) {
            self.put_entry(root, parents, changed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::CosDocument;

    /// A tagged page: a heading, a paragraph with a span in it and a form as a whole, a
    /// heading below that, a table, a figure, and a heading that has a heading's place.
    const TAGGED: [&str; 20] = [
        "<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 4 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /StructParents 0 >>",
        "<< /Type /StructTreeRoot /K 5 0 R /ParentTree << /Nums [0 [7 0 R 9 0 R 10 0 R 14 0 R \
         15 0 R 16 0 R 17 0 R 8 0 R] 1 8 0 R 2 [18 0 R]] >> /RoleMap << /Sub /H2 /Box /Figure >> \
         /IDTree << /Names [(a) 8 0 R (b) 10 0 R] >> >>",
        "<< /Type /StructElem /S /Document /P 4 0 R /T (All) /K [6 0 R 10 0 R 11 0 R 16 0 R 17 0 R] >>",
        "<< /Type /StructElem /S /Sect /P 5 0 R /Alt (A part) /K [7 0 R 8 0 R] >>",
        "<< /Type /StructElem /S /H1 /P 6 0 R /Pg 3 0 R /E (One) /K 0 >>",
        "<< /Type /StructElem /S /P /P 6 0 R /ID (a) /ActualText (Two) \
         /K [9 0 R << /Type /MCR /Pg 3 0 R /MCID 7 >> 20 0 R] >>",
        "<< /Type /StructElem /S /Span /P 8 0 R /Phoneme (tu) /K [1 18 0 R] >>",
        "<< /Type /StructElem /S /Sub /P 5 0 R /ID (b) /K [2] >>",
        "<< /Type /StructElem /S /Table /P 5 0 R /K 12 0 R >>",
        "<< /Type /StructElem /S /TBody /P 11 0 R /K 13 0 R >>",
        "<< /Type /StructElem /S /TR /P 12 0 R /K [14 0 R 15 0 R] >>",
        "<< /Type /StructElem /S /TD /P 13 0 R /Alt (Left) /K 3 >>",
        "<< /Type /StructElem /S /TD /P 13 0 R /Alt (Right) /K 4 >>",
        "<< /Type /StructElem /S /Box /P 5 0 R /Alt (Drawn) /K [5] >>",
        "<< /Type /StructElem /S /H3 /P 5 0 R /K [6] >>",
        "<< /Type /MCR /Stm 19 0 R /MCID 0 >>",
        "<< /Type /XObject /Subtype /Form /StructParents 2 /StructParent 1 >>",
        "<< /Type /OBJR /Obj 19 0 R >>",
    ];

    fn of(objects: &[&str]) -> DocumentEditor {
        let mut file = String::from("%PDF-1.7\n");
        for (i, object) in objects.iter().enumerate() {
            file.push_str(&format!("{} 0 obj\n{object}\nendobj\n", i + 1));
        }
        let size = objects.len() + 1;
        file.push_str(&format!("trailer\n<< /Size {size} /Root 1 0 R >>\n%%EOF\n"));
        let doc = CosDocument::open(file.into_bytes()).expect("it opens");
        DocumentEditor::new(Arc::new(doc))
    }

    /// The elements in short, each with its kids and what it says in words, then the parent
    /// tree and the keys of the `/IDTree`.
    fn tree(editor: &DocumentEditor) -> String {
        let mut said = Vec::new();
        for num in 5..=17 {
            let Some((_, element)) = editor.dictionary_at(ObjRef::new(num, 0)) else {
                continue;
            };
            let kids = editor.kids_of(&element);
            let kids = kids.iter().map(|kid| match kid {
                Object::Ref(kid) => kid.num.to_string(),
                Object::Int(mcid) => format!("#{mcid}"),
                _ => "()".to_owned(),
            });
            let kids: Vec<String> = kids.collect();
            let words = IN_WORDS.iter().filter_map(|key| {
                let words = element.get(editor.intern(key))?.as_string()?.bytes.to_vec();
                Some(crate::decode_text_string(&words))
            });
            let words: Vec<String> = words.collect();
            said.push(
                format!("{num}: {} {}", kids.join(" "), words.join(" "))
                    .trim()
                    .to_owned(),
            );
        }
        let (_, root) = editor.dictionary_at(ObjRef::new(4, 0)).expect("the root");
        for (tree, leaf) in [(&b"ParentTree"[..], &b"Nums"[..]), (b"IDTree", b"Names")] {
            let tree = root.get_dict(editor.intern(tree)).expect("a tree");
            let pairs = tree.get_array(editor.intern(leaf)).expect("a leaf");
            let pairs = pairs.iter().map(|entry| match entry {
                Object::Int(key) => key.to_string(),
                Object::String(key) => String::from_utf8_lossy(&key.bytes).into_owned(),
                Object::Ref(element) => format!("={}", element.num),
                Object::Array(of) => {
                    let of = of.iter().map(|one| match one {
                        Object::Ref(element) => element.num.to_string(),
                        _ => "-".to_owned(),
                    });
                    format!("[{}]", of.collect::<Vec<_>>().join(" "))
                }
                other => format!("{other:?}"),
            });
            said.push(pairs.collect::<Vec<_>>().join(" "));
        }
        said.join("; ")
    }

    const WHOLE: &str = "5: 6 10 11 16 17; 6: 7 8 A part; 7: #0 One; 8: 9 () 20 Two; \
                         9: #1 18 tu; 10: #2; 11: 12; 12: 13; 13: 14 15; 14: #3 Left; \
                         15: #4 Right; 16: #5 Drawn; 17: #6; \
                         0 [7 9 10 14 15 16 17 8] 1 =8 2 [18]; a =8 b =10";

    /// What of the page's marked content goes, or loses something.
    fn page(items: &[(i64, bool)]) -> BTreeMap<DrawnItem, bool> {
        let items = items.iter();
        items
            .map(|(mcid, is_gone)| ((3, Some(*mcid)), *is_gone))
            .collect()
    }

    #[test]
    fn an_element_says_no_more_than_is_left_of_what_it_has() {
        let editor = of(&TAGGED);
        assert_eq!(tree(&editor), WHOLE);
        let holders = editor.holders();
        assert!(!holders.is_empty());
        for item in [(3, Some(0)), (3, Some(7)), (19, Some(0)), (19, None)] {
            assert!(holders.has(item), "{item:?}");
        }
        for item in [(3, Some(8)), (3, None), (19, Some(1)), (5, Some(0))] {
            assert!(!holders.has(item), "{item:?}");
        }

        for (lost, count, changes) in [
            // The words of an element and of what it is in, and no other's.
            (
                page(&[(1, false)]),
                3,
                &[
                    (" 7 8 A part", " 7 8"),
                    (" 20 Two", " 20"),
                    (" 18 tu", " 18"),
                ][..],
            ),
            // Nothing says a number that no element has.
            (page(&[(8, true)]), 0, &[]),
            // A figure is told by its description.
            (page(&[(5, false)]), 1, &[("Drawn", "[\u{2026}]")]),
            // An item goes, and what is left in the element stays.
            (
                page(&[(7, true)]),
                2,
                &[
                    (" 7 8 A part", " 7 8"),
                    (" 9 () 20 Two", " 9 20"),
                    (" 17 8] 1", " 17 -] 1"),
                ],
            ),
            (
                BTreeMap::from([((19, None), true)]),
                2,
                &[
                    (" 7 8 A part", " 7 8"),
                    (" 9 () 20 Two", " 9 ()"),
                    (" 1 =8 2", " 2"),
                ],
            ),
            (
                BTreeMap::from([((19, Some(0)), true)]),
                3,
                &[
                    (" 7 8 A part", " 7 8"),
                    (" 9 () 20 Two", " 9 () 20"),
                    (" #1 18 tu", " #1"),
                    ("2 [18]", "2 [-]"),
                ],
            ),
            // The element with it.
            (
                page(&[(6, true)]),
                1,
                &[
                    ("16 17; 6", "16; 6"),
                    ("; 17: #6", ""),
                    ("16 17 8]", "16 - 8]"),
                ],
            ),
            // And what is in one, and is one of the document's identifiers.
            (
                BTreeMap::from([
                    ((3, Some(1)), true),
                    ((3, Some(7)), true),
                    ((19, None), true),
                    ((19, Some(0)), true),
                ]),
                3,
                &[
                    ("6: 7 8 A part", "6: 7"),
                    ("; 8: 9 () 20 Two; 9: #1 18 tu", ""),
                    ("[7 9 10", "[7 - 10"),
                    ("17 8] 1 =8 2 [18]", "17 -] 2 [-]"),
                    ("a =8 b", "b"),
                ],
            ),
            // A cell stays while there is anything in its table, and goes with that.
            (
                page(&[(3, true)]),
                1,
                &[(" #3 Left", ""), ("10 14 15", "10 - 15")],
            ),
            (
                page(&[(3, true), (4, true)]),
                5,
                &[
                    (" 11 16", " 16"),
                    ("; 11: 12; 12: 13; 13: 14 15; 14: #3 Left; 15: #4 Right", ""),
                    ("10 14 15 16", "10 - - 16"),
                ],
            ),
            // A heading stays where the one after it would be too far below the one before.
            (
                page(&[(2, true)]),
                0,
                &[(": #2", ":"), ("9 10 14", "9 - 14")],
            ),
            (
                page(&[(2, true), (6, true)]),
                2,
                &[
                    ("6 10 11 16 17;", "6 11 16;"),
                    ("; 10: #2", ""),
                    ("; 17: #6", ""),
                    ("9 10 14", "9 - 14"),
                    ("16 17 8]", "16 - 8]"),
                    (" b =10", ""),
                ],
            ),
        ] {
            let mut editor = of(&TAGGED);
            let mut holders = editor.holders();
            let unsaid = editor.leave_items(&mut holders, &lost);
            assert_eq!(unsaid.elements, count, "{lost:?}");
            let had = WHOLE.contains(" Two") && !tree(&editor).contains(" Two");
            let texts = if had { vec!["Two"] } else { Vec::new() };
            assert_eq!(unsaid.texts, texts, "{lost:?}");
            let mut expected = WHOLE.to_owned();
            for (from, to) in changes {
                assert_eq!(expected.matches(from).count(), 1, "{from}");
                expected = expected.replace(from, to);
            }
            assert_eq!(tree(&editor), expected, "{lost:?}");
            // What is known of the tree is what it is.
            for (item, is_gone) in &lost {
                assert!(!is_gone || !holders.has(*item), "{item:?}");
            }
            let read = editor.holders();
            let held = |holders: &Holders| {
                let places = holders.places.iter();
                let mut held: Vec<(u32, usize)> = places.map(|(at, of)| (*at, of.items)).collect();
                held.sort_unstable();
                (held, holders.headings.clone(), holders.outermost.clone())
            };
            assert_eq!(held(&holders), held(&read), "{lost:?}");
        }
    }

    /// One after the other as at once, down to an element that is there because a tree has
    /// one.
    #[test]
    fn a_tree_that_loses_everything_has_an_element_yet() {
        let mut all: BTreeMap<DrawnItem, bool> =
            (0..8).map(|mcid| ((3, Some(mcid)), true)).collect();
        all.extend([((19, None), true), ((19, Some(0)), true)]);
        let left = "5:; 0 [- - - - - - - -] 2 [-];";
        let mut at_once = of(&TAGGED);
        let mut holders = at_once.holders();
        assert_eq!(at_once.leave_items(&mut holders, &all).elements, 12);
        assert_eq!(tree(&at_once).trim(), left);
        assert!(holders.is_empty());
        let mut one_by_one = of(&TAGGED);
        let mut holders = one_by_one.holders();
        for item in all {
            one_by_one.leave_items(&mut holders, &BTreeMap::from([item]));
        }
        assert_eq!(tree(&one_by_one).trim(), left);
        assert!(one_by_one.dictionary_at(ObjRef::new(18, 0)).is_none());
        assert!(one_by_one.dictionary_at(ObjRef::new(20, 0)).is_none());
        // The object that was drawn is not the tree's.
        assert!(one_by_one.dictionary_at(ObjRef::new(19, 0)).is_some());
    }

    /// Elements that go round are gone round once, a tree that is no tree has no elements,
    /// and one deeper than elements are read is read as deep as that.
    #[test]
    fn a_tree_that_goes_round_ends() {
        let mut round = TAGGED;
        round[8] = "<< /Type /StructElem /S /Span /P 8 0 R /K [1 6 0 R 9 0 R 8 0 R] >>";
        let mut editor = of(&round);
        let mut holders = editor.holders();
        let gone = page(&[(1, true), (7, true)]);
        assert_eq!(editor.leave_items(&mut holders, &gone).elements, 3);

        for root in [
            "",
            "/StructTreeRoot 9 0 R",
            "/StructTreeRoot 1",
            "/StructTreeRoot 1 0 R",
        ] {
            let catalog = format!("<< /Type /Catalog /Pages 2 0 R {root} >>");
            let mut objects = TAGGED;
            objects[0] = &catalog;
            objects[8] = "(no element)";
            let mut editor = of(&objects);
            let mut holders = editor.holders();
            assert!(holders.is_empty(), "{root}");
            let unsaid = editor.leave_items(&mut holders, &page(&[(1, true)]));
            assert_eq!((unsaid.elements, unsaid.texts), (0, Vec::new()));
            assert!(!editor.is_dirty(), "{root}");
        }

        let deep = 2 * limits::MAX_NEST_DEPTH;
        let mut objects: Vec<String> = TAGGED.iter().map(|&object| object.to_owned()).collect();
        objects[4] = "<< /Type /StructElem /S /Document /P 4 0 R /K 21 0 R >>".to_owned();
        objects.extend((0..deep).map(|at| {
            format!(
                "<< /Type /StructElem /S /Div /Pg 3 0 R /K [{at} {} 0 R] >>",
                at + 22
            )
        }));
        let objects: Vec<&str> = objects.iter().map(String::as_str).collect();
        let mut editor = of(&objects);
        let mut holders = editor.holders();
        let last = i64::from(limits::MAX_NEST_DEPTH) - 1;
        assert!(holders.has((3, Some(last))));
        assert!(!holders.has((3, Some(last + 1))));
        // The last that is read has more in it, and so it stays, and what it is in.
        let all: Vec<(i64, bool)> = (0..=last).map(|mcid| (mcid, true)).collect();
        assert_eq!(editor.leave_items(&mut holders, &page(&all)).elements, 0);
        let (_, element) = editor.dictionary_at(ObjRef::new(21, 0)).expect("the first");
        assert_eq!(editor.kids_of(&element), [Object::Ref(ObjRef::new(22, 0))]);
    }

    /// An annotation is an element's as a whole, which is there for it or is not: a link that
    /// has no text goes, one that has is a link yet, and an `Annot` is a `Span` then.
    #[test]
    fn an_element_loses_its_annotation() {
        let annotation = |key: u32| format!("<< /Subtype /Link /StructParent {key} >>");
        let [one, two, three] = [0, 1, 2].map(annotation);
        let mut editor = of(&[
            "<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 4 0 R >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /StructParents 3 \
             /Annots [10 0 R 11 0 R 12 0 R] >>",
            "<< /Type /StructTreeRoot /K 5 0 R /ParentTree << /Nums [0 6 0 R 1 7 0 R 2 9 0 R \
             3 [7 0 R 9 0 R]] >> >>",
            "<< /Type /StructElem /S /Document /P 4 0 R /K [8 0 R 7 0 R 9 0 R] >>",
            "<< /Type /StructElem /S /Link /P 8 0 R /K << /Type /OBJR /Obj 10 0 R >> >>",
            "<< /Type /StructElem /S /Link /P 5 0 R /K [0 << /Type /OBJR /Obj 11 0 R >>] >>",
            "<< /Type /StructElem /S /P /P 5 0 R /K 6 0 R >>",
            "<< /Type /StructElem /S /Annot /P 5 0 R /K [1 << /Type /OBJR /Obj 12 0 R >>] >>",
            &one,
            &two,
            &three,
        ]);
        let page = ObjRef::new(3, 0);
        let kind = |editor: &DocumentEditor, num: u32| {
            let (_, element) = editor.dictionary_at(ObjRef::new(num, 0))?;
            let kind = element.get(editor.intern(b"S"))?.as_name()?;
            let kind = Resolve::name_bytes(editor, kind)?;
            let kids = editor.kids_of(&element).len();
            Some(format!("{} {kids}", String::from_utf8_lossy(&kind)))
        };
        let mut holders = editor.holders();
        for (at, left) in [
            (0, [None, Some("Link 2"), None, Some("Annot 2")]),
            (0, [None, Some("Link 1"), None, Some("Annot 2")]),
            (0, [None, Some("Link 1"), None, Some("Span 1")]),
        ] {
            let gone = editor.annotations_with(page, &[at]);
            let gone = gone.iter().map(|annotation| ((annotation.num, None), true));
            editor.leave_items(&mut holders, &gone.collect());
            assert_eq!(editor.take_annotations(page, &[at]), 1);
            let is = [6, 7, 8, 9].map(|num| kind(&editor, num));
            assert_eq!(is, left.map(|left| left.map(str::to_owned)));
        }
        let (_, root) = editor.dictionary_at(ObjRef::new(4, 0)).expect("the root");
        let parents = root.get_dict(editor.intern(b"ParentTree")).expect("a tree");
        let parents = parents.get_array(editor.intern(b"Nums")).expect("a leaf");
        assert_eq!(parents.len(), 2, "the page's alone");
    }
}
