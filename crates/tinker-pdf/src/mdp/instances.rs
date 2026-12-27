//! What later revisions make of the page templates that the signed one has (12.7.6): pages of
//! their own, which a certification of level 2 or 3 permits (12.8.2.2 Table 254).
//!
//! A page says which template it is of, by its `/TemplateInstantiated` (7.7.3.3 Table 30), and is
//! taken for one of it where it is drawn as the signed revision has that drawn: by the same
//! content and resources, in the same boxes and turned as it is, and with nothing else on it but
//! annotations, which are judged by themselves. A page that is only said to be of a template is a
//! page that was added.
//!
//! The tree of the pages changes for such a page to be in it. That is no more than this where all
//! the pages that there were are in it still, in their order, each reading as it did.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use tinker_pdf_cos::pages::Page;
use tinker_pdf_cos::templates::page_templates;
use tinker_pdf_cos::{CosDocument, Dict, Name, ObjRef, Object, Resolve, StreamObj};

use super::{entries, moved, same, Kinds};

/// The entries that a page has of its place in the tree, or by it (7.7.3.4).
const BY_PLACE: [&[u8]; 5] = [b"Parent", b"Resources", b"MediaBox", b"CropBox", b"Rotate"];

/// The entries of a template that a page made of it may do without (7.7.3.3 Table 30): its place
/// in the structure tree, in an article or in a part of the document, and what programs keep of it.
const MAY_LACK: [&[u8]; 9] = [
    b"StructParents",
    b"B",
    b"DPart",
    b"Thumb",
    b"LastModified",
    b"PieceInfo",
    b"Metadata",
    b"ID",
    b"PZ",
];

/// The filters whose output is a picture (Table 6), and what an inline image calls them.
const PICTURES: [&[u8]; 6] = [
    b"DCTDecode",
    b"DCT",
    b"JPXDecode",
    b"JBIG2Decode",
    b"CCITTFaxDecode",
    b"CCF",
];

/// How much two drawings are compared for, in the objects and entries that are looked at.
const MOST_STEPS: usize = 1 << 16;

/// The entries of an annotation that are its own, whatever it is a copy of (12.5.2 Table 164).
const ITS_OWN: [&[u8]; 4] = [b"P", b"NM", b"M", b"StructParent"];

/// What is of a page that a later revision made of a template, by its number.
#[derive(Default)]
pub(super) struct Instances {
    /// The pages, what only they draw with, their copies of the template's annotations, and
    /// the tree that has them.
    pub(super) own: BTreeSet<u32>,
    /// The fields that are on them.
    pub(super) fields: BTreeSet<u32>,
}

/// The pages that later revisions made of the templates of the signed one.
pub(super) fn instances(are: &Kinds<'_>, were: &Kinds<'_>) -> Instances {
    let (after, before) = (are.document, were.document);
    let templates = page_templates(before);
    let mut found = Instances::default();
    if templates.is_empty() {
        return found;
    }
    let (new, old) = (
        tinker_pdf_cos::pages::collect(after),
        tinker_pdf_cos::pages::collect(before),
    );
    let key = after.intern(b"TemplateInstantiated");
    let mut made = BTreeSet::new();
    for page in &new {
        if were.classify(page.reference).is_some() {
            continue;
        }
        let Some(dict) = dictionary(after, page.reference) else {
            continue;
        };
        let named = after.resolve_key(&dict, key).as_name();
        let Some(named) = named.and_then(|name| after.name_bytes(name)) else {
            continue;
        };
        let template = templates.iter().find(|template| *template.name == *named);
        let Some(template) = template else {
            continue;
        };
        let mut twins = Twins::new(are, were, (page.reference, template.reference));
        let seen = old.iter().find(|page| page.reference == template.reference);
        if twins.is_drawn_alike((page, &dict), seen) {
            made.insert(page.reference.num);
            found
                .own
                .extend(twins.met.into_keys().chain(twins.fields.iter().copied()));
            found.own.insert(page.reference.num);
            found.fields.extend(twins.fields);
        }
    }
    if !made.is_empty() {
        found.own.extend(tree(are, were, (&new, &old), &made));
    }
    found
}

fn dictionary(document: &CosDocument, at: ObjRef) -> Option<Dict> {
    document.get(at).ok()?.as_dict().cloned()
}

/// A comparison of a page with the template that it is of.
struct Twins<'k, 'd> {
    are: &'k Kinds<'d>,
    were: &'k Kinds<'d>,
    /// The page and the template: what names the one there names the other here.
    both: (ObjRef, ObjRef),
    /// The new objects that say what those of the template say, each with the one it is of.
    met: BTreeMap<u32, Option<ObjRef>>,
    /// The fields that are on the page.
    fields: BTreeSet<u32>,
    steps: usize,
}

impl<'k, 'd> Twins<'k, 'd> {
    fn new(are: &'k Kinds<'d>, were: &'k Kinds<'d>, both: (ObjRef, ObjRef)) -> Twins<'k, 'd> {
        Twins {
            are,
            were,
            both,
            met: BTreeMap::new(),
            fields: BTreeSet::new(),
            steps: MOST_STEPS,
        }
    }

    /// Whether `page` is drawn as its template is, which is a page of the signed revision itself
    /// where it was `seen` there. Its annotations that are copies of the template's are met then.
    fn is_drawn_alike(&mut self, page: (&Page, &Dict), seen: Option<&Page>) -> bool {
        let (after, before) = (self.are.document, self.were.document);
        let (page, dict) = page;
        let Some(template) = dictionary(before, self.both.1) else {
            return false;
        };
        let nothing = Arc::new(Dict::new());
        let resources = page.resources.as_ref().unwrap_or(&nothing);
        let its = match seen {
            Some(seen) => {
                let boxes = [seen.media_box, seen.crop_box];
                let resources = seen.resources.clone().unwrap_or_default();
                (boxes, seen.rotation, resources)
            }
            // One that is hidden is in no tree, and has what it states.
            None => {
                let boxed = |key: Name| tinker_pdf_cos::Rect::read(before, &template, key);
                let Some(media) = boxed(Name::MEDIA_BOX) else {
                    return false;
                };
                let crop = boxed(before.intern(b"CropBox"));
                let crop = crop
                    .and_then(|crop| crop.intersect(&media))
                    .unwrap_or(media);
                let turned = before.resolve_key(&template, before.intern(b"Rotate"));
                let turned =
                    tinker_pdf_cos::pages::normalize_rotation(turned.as_int().unwrap_or(0));
                let resources = before.resolve_key(&template, Name::RESOURCES);
                let resources = resources.as_dict().cloned().unwrap_or_default();
                ([media, crop], turned, Arc::new(resources))
            }
        };
        let is_placed_alike = [page.media_box, page.crop_box] == its.0 && page.rotation == its.1;
        if !is_placed_alike || !self.are_alike(resources, &its.2, &[]) {
            return false;
        }
        // The rest of it, but for what is judged by itself or says which page it is.
        let own: [&[u8]; 3] = [b"Type", b"TemplateInstantiated", b"Annots"];
        let is_own = |key: &[u8]| own.contains(&key) || BY_PLACE.contains(&key);
        let (is, was) = (entries(after, dict), entries(before, &template));
        let is_whole = was.keys().all(|key| {
            let key = key.as_slice();
            is_own(key) || MAY_LACK.contains(&key) || is.contains_key(key)
        });
        let mut rest = is.iter().filter(|(key, _)| !is_own(key));
        let is_alike = |(key, is): (&Vec<u8>, &Object)| {
            let was = was.get(key);
            was.is_some_and(|was| self.is_alike(is, was))
        };
        is_whole && rest.all(is_alike) && self.annotations(dict, &template)
    }

    /// Goes through the annotations of the page and of its template, and says whether each that is
    /// written in the page itself is one of the template's. Those that are objects of their own
    /// are judged as what they are, unless they are copies, which are met.
    fn annotations(&mut self, page: &Dict, template: &Dict) -> bool {
        let (after, before) = (self.are.document, self.were.document);
        let new = after.resolve_key(page, after.intern(b"Annots"));
        let old = before.resolve_key(template, before.intern(b"Annots"));
        let mut old = old.as_array().unwrap_or_default().iter();
        for annotation in new.as_array().unwrap_or_default() {
            let at = annotation.as_objref();
            let field = at.and_then(|at| self.are.of.get(&at.num));
            if let (Some(at), Some((_, super::Touched::FormField { .. }))) = (at, field) {
                self.fields_of(at);
                continue;
            }
            // Copies come in the order of what they are of, some of which may have none.
            let mut others = old.clone();
            let is_copy = others.any(|own| {
                let kept = self.met.clone();
                let is_copy = self.is_a_copy(annotation, own);
                if !is_copy {
                    self.met = kept;
                }
                is_copy
            });
            match (is_copy, at) {
                (true, _) => old = others,
                (false, Some(_)) => {}
                (false, None) => return false,
            }
        }
        true
    }

    /// Whether the annotation `new` is `old` on the page.
    fn is_a_copy(&mut self, new: &Object, old: &Object) -> bool {
        let (after, before) = (self.are.document, self.were.document);
        let at = after.object_named(new);
        if at.is_some_and(|at| self.were.classify(at).is_some()) {
            return false;
        }
        let (is, was) = (after.resolve(new), before.resolve(old));
        let (Some(is), Some(was)) = (is.as_dict(), was.as_dict()) else {
            return false;
        };
        // It is known first, for what is of it to name it.
        if let Some(at) = at {
            self.met.insert(at.num, before.object_named(old));
        }
        self.are_alike(is, was, &ITS_OWN)
    }

    /// Counts `widget`, and the fields that it is in that are as new, among those on the page.
    fn fields_of(&mut self, widget: ObjRef) {
        let mut at = Some(widget);
        while let Some(own) = at.filter(|own| self.were.classify(*own).is_none()) {
            if !self.fields.insert(own.num) {
                break;
            }
            let document = self.are.document;
            let dict = dictionary(document, own);
            let parent = dict.and_then(|dict| dict.get(Name::PARENT).cloned());
            at = parent.and_then(|parent| document.object_named(&parent));
        }
    }

    /// Whether the two dictionaries say the same of what is drawn, but for the entries `but`.
    fn are_alike(&mut self, new: &Dict, old: &Dict, but: &[&[u8]]) -> bool {
        let read = |document: &CosDocument, dict: &Dict| {
            let mut all = entries(document, dict);
            but.iter().for_each(|key| {
                all.remove(*key);
            });
            all
        };
        let new = read(self.are.document, new);
        let old: BTreeMap<Vec<u8>, Object> = read(self.were.document, old);
        new.len() == old.len()
            && new.iter().all(|(key, new)| {
                let old = old.get(key);
                old.is_some_and(|old| self.is_alike(new, old))
            })
    }

    /// Whether the stream `new` holds what `old` does: as that is stored, or as it is where the
    /// two are stored otherwise.
    fn hold_alike(&mut self, new: (&StreamObj, ObjRef), old: (&StreamObj, ObjRef)) -> bool {
        let (after, before) = (self.are.document, self.were.document);
        let ((new, at), (old, was_at)) = (new, old);
        // Once, since what is met in it is not compared again.
        let how: [&[u8]; 3] = [b"Length", b"Filter", b"DecodeParms"];
        if !self.are_alike(&new.dict, &old.dict, &how) {
            return false;
        }
        let [_, filter, parameters] = how;
        let is_stored_alike = [filter, parameters].iter().all(|key| {
            let said = (
                new.dict.get(after.intern(key)),
                old.dict.get(before.intern(key)),
            );
            match said {
                (Some(new), Some(old)) => self.is_alike(new, old),
                (new, old) => new.is_none() && old.is_none(),
            }
        });
        if is_stored_alike {
            let stored = after.stream_raw(at).ok();
            if stored.is_some() && stored == before.stream_raw(was_at).ok() {
                return true;
            }
        }
        is_whole(after, &new.dict) && is_whole(before, &old.dict) && {
            let holds = after.stream_decoded(at).ok();
            holds.is_some() && holds == before.stream_decoded(was_at).ok()
        }
    }

    /// Whether `new` says what `old` does: by the same objects, or by new ones that say what
    /// those say.
    fn is_alike(&mut self, new: &Object, old: &Object) -> bool {
        let Some(steps) = self.steps.checked_sub(1) else {
            return false;
        };
        self.steps = steps;
        let (after, before) = (self.are.document, self.were.document);
        let named = |document: &CosDocument, value: &Object| document.object_named(value);
        let (at, was_at) = (named(after, new), named(before, old));
        if let Some(at) = at {
            // One object, and what became of it is judged by itself.
            if was_at == Some(at) || (at, was_at) == (self.both.0, Some(self.both.1)) {
                return true;
            }
            if let Some(met) = self.met.get(&at.num) {
                return *met == was_at;
            }
            // One that was there, and is another.
            if self.were.classify(at).is_some() {
                return false;
            }
            self.met.insert(at.num, was_at);
        }
        let (is, was) = (after.resolve(new), before.resolve(old));
        match (&*is, &*was) {
            (Object::Stream(is), Object::Stream(was)) => match (at, was_at) {
                (Some(at), Some(was_at)) => self.hold_alike((is, at), (was, was_at)),
                _ => false,
            },
            (Object::Dict(is), Object::Dict(was)) => self.are_alike(is, was, &[]),
            (Object::Array(is), Object::Array(was)) => {
                let mut pairs = is.iter().zip(was);
                is.len() == was.len() && pairs.all(|(is, was)| self.is_alike(is, was))
            }
            (is, was) => same(after, before, is, was),
        }
    }
}

/// Whether the filters of a stream (7.4) leave what it holds, and not what is still for a
/// decoder of pictures.
fn is_whole(document: &CosDocument, stream: &Dict) -> bool {
    let filters = document.resolve_key(stream, document.intern(b"Filter"));
    let filters = filters
        .as_array()
        .unwrap_or(std::slice::from_ref(&*filters));
    let is_of_a_picture = |filter: &Object| {
        let name = document.resolve(filter).as_name();
        let name = name.and_then(|name| document.name_bytes(name));
        let name = name.as_deref();
        name.is_some_and(|name| PICTURES.contains(&name))
    };
    !filters.iter().any(is_of_a_picture)
}

/// The nodes of the tree of pages that later revisions wrote, and the pages that were written
/// again for it, where `made` are the only ones that it has more: the pages that there were are
/// there, in their order, and each reads as it did.
fn tree(
    are: &Kinds<'_>,
    were: &Kinds<'_>,
    (new, old): (&[Page], &[Page]),
    made: &BTreeSet<u32>,
) -> BTreeSet<u32> {
    let (after, before) = (are.document, were.document);
    let kept: Vec<&Page> = new
        .iter()
        .filter(|page| !made.contains(&page.reference.num))
        .collect();
    // A dictionary of resources that many pages have is compared once.
    let mut compared: BTreeMap<(usize, usize), bool> = BTreeMap::new();
    let mut reads_alike = |new: &Page, old: &Page| {
        let is_placed_alike = new.reference == old.reference
            && [new.media_box, new.crop_box] == [old.media_box, old.crop_box]
            && new.rotation == old.rotation;
        let resources = match (&new.resources, &old.resources) {
            (Some(new), Some(old)) => {
                let both = (Arc::as_ptr(new) as usize, Arc::as_ptr(old) as usize);
                let is_same = || moved(after, before, new, old).is_empty();
                *compared.entry(both).or_insert_with(is_same)
            }
            (new, old) => new.is_none() == old.is_none(),
        };
        is_placed_alike && resources
    };
    let mut pairs = kept.iter().zip(old);
    if kept.len() != old.len() || !pairs.all(|(new, old)| reads_alike(new, old)) {
        return BTreeSet::new();
    }

    let mut own = BTreeSet::new();
    // The pages that there were: what is said of each of its place may be said otherwise.
    for page in old {
        let page = page.reference;
        let (Some(is), Some(was)) = (dictionary(after, page), dictionary(before, page)) else {
            continue;
        };
        let mut moved = moved(after, before, &is, &was).into_iter();
        if moved.all(|key| key == b"Annots" || BY_PLACE.contains(&key.as_slice())) {
            own.insert(page.num);
        }
    }
    // The nodes, each by what it has beside its kids and their number.
    let root = |document: &CosDocument| document.catalog()?.get_ref(Name::PAGES);
    let mut open: Vec<ObjRef> = root(after).into_iter().collect();
    while let Some(node) = open.pop() {
        let Some(is) = dictionary(after, node).filter(|_| own.insert(node.num)) else {
            continue;
        };
        let was = dictionary(before, node).unwrap_or_default();
        let is_of_the_tree = |key: &Vec<u8>| {
            let key = key.as_slice();
            BY_PLACE.contains(&key) || matches!(key, b"Type" | b"Kids" | b"Count")
        };
        if !moved(after, before, &is, &was).iter().all(is_of_the_tree) {
            own.remove(&node.num);
        }
        let kids = after.resolve_key(&is, Name::KIDS);
        for kid in kids.as_array().unwrap_or_default() {
            let kid = after.object_named(kid);
            let is_node = |kid: &ObjRef| {
                let kind = dictionary(after, *kid);
                kind.is_some_and(|kid| kid.contains_key(Name::KIDS))
            };
            open.extend(kid.filter(is_node));
        }
    }
    own
}
