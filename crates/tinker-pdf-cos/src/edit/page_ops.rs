//! Page operations: the page order, page boxes and content, and copying a
//! page in from another document.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use super::{without, DocumentEditor};
use crate::copy::{Copies, CopyInto};
use crate::doc::CosDocument;
use crate::limits;
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};
use crate::pages::{self, Rect, Stated};
use crate::resolve::Resolve;
use crate::write::StreamData;

/// A rectangle as 7.9.5 writes one.
fn rectangle(rect: &Rect) -> Object {
    Object::Array(
        [rect.x0, rect.y0, rect.x1, rect.y1]
            .map(Object::Real)
            .to_vec(),
    )
}

impl CopyInto for DocumentEditor {
    fn next_number(&mut self) -> ObjRef {
        self.allocate()
    }

    fn symbol(&self, bytes: &[u8]) -> Name {
        self.intern(bytes)
    }

    // Every number of a copy is the source's own.
    fn write(&mut self, at: ObjRef, object: Object) {
        self.put_stated(at, object);
    }

    fn write_stream(&mut self, at: ObjRef, stream: StreamData) {
        self.put_stream_stated(at, stream);
    }

    fn copying(&mut self, source: &CosDocument, from: ObjRef, to: ObjRef) {
        if self.is_own(source) {
            self.record_copy(to, from);
        }
    }

    fn has(&self, source: &CosDocument, object: ObjRef) -> bool {
        self.is_own(source) && !self.deleted.contains(&object.num)
    }
}

impl DocumentEditor {
    /// The page references, in order, including any reordering done here.
    ///
    /// The editor's own order once an edit has made one; until then the
    /// document's page index, which this builds when nothing has, each
    /// reference counted as an entry copied. A caller after one page or the
    /// count reads [`DocumentEditor::page_ref`] or
    /// [`DocumentEditor::page_count`], which copy nothing.
    #[must_use]
    pub fn page_refs(&self) -> Vec<ObjRef> {
        match &self.page_order {
            Some(order) => order.clone(),
            None => pages::references_counted(&self.doc, self.work.as_deref()),
        }
    }

    /// The number of pages, including any added or removed here: the length
    /// of the editor's own order once an edit has made one, and until then
    /// the document's page count, which builds its page index when nothing
    /// has ([`pages::count`]).
    #[must_use]
    pub fn page_count(&self) -> u32 {
        match &self.page_order {
            Some(order) => u32::try_from(order.len()).unwrap_or(u32::MAX),
            None => pages::count_counted(&self.doc, self.work.as_deref()),
        }
    }

    /// The reference of page `index`, including any reordering done here:
    /// from the editor's own order once an edit has made one, and until then
    /// out of the document's page index, which this builds when nothing has,
    /// counted as one entry copied. `None` past the last page.
    #[must_use]
    pub fn page_ref(&self, index: u32) -> Option<ObjRef> {
        match &self.page_order {
            Some(order) => order.get(index as usize).copied(),
            None => pages::reference_counted(&self.doc, index, self.work.as_deref()),
        }
    }

    pub(super) fn ensure_order(&mut self) -> &mut Vec<ObjRef> {
        self.changes();
        if self.page_order.is_none() {
            let order = self.page_refs();
            self.share_resources_of_nodes(&order);
            self.page_order = Some(order);
        }
        self.page_order.get_or_insert_with(Vec::new)
    }

    /// Gives the resources a node between the page tree's root and the pages
    /// of `order` holds itself an object of their own, for the node to name.
    ///
    /// Such a node goes when a save writes the tree over a page order, and
    /// what it gave a page the page then states as the node did
    /// ([`DocumentEditor::placed`]): this way the pages under it go on sharing
    /// one dictionary.
    fn share_resources_of_nodes(&mut self, order: &[ObjRef]) {
        let catalog = self.catalog();
        let Some(tree) = catalog.and_then(|catalog| catalog.get_ref(Name::PAGES)) else {
            return;
        };
        let pages: HashSet<u32> = order.iter().map(|page| page.num).collect();
        let mut seen = HashSet::from([tree.num]);
        let mut open = vec![tree];
        while let Some(reference) = open.pop() {
            let Some(Object::Dict(mut node)) = self.get(reference) else {
                continue;
            };
            let kids = self.resolve_key(&node, Name::KIDS);
            let kids = kids.as_array().unwrap_or_default().iter();
            let nodes = kids.filter_map(Object::as_objref);
            open.extend(nodes.filter(|kid| !pages.contains(&kid.num) && seen.insert(kid.num)));
            let own = match node.get(Name::RESOURCES) {
                Some(Object::Dict(own)) if reference != tree => own.clone(),
                _ => continue,
            };
            let shared = self.allocate();
            self.put_stated(shared, Object::Dict(own));
            node.insert(Name::RESOURCES, Object::Ref(shared));
            self.put_stated(reference, Object::Dict(node));
        }
    }

    /// Removes a page. Returns false when the index does not exist.
    ///
    /// Bounds are checked **before** the page order is materialized, so a
    /// refused operation leaves the editor genuinely unchanged rather than
    /// merely unchanged in content — `is_dirty` must not become true because
    /// someone asked for a page that is not there.
    pub fn delete_page(&mut self, index: u32) -> bool {
        if index >= self.page_count() {
            return false;
        }
        self.ensure_order().remove(index as usize);
        true
    }

    /// Moves a page to a new position.
    pub fn move_page(&mut self, from: u32, to: u32) -> bool {
        let len = self.page_count();
        if from >= len || to >= len {
            return false;
        }
        let order = self.ensure_order();
        let page = order.remove(from as usize);
        order.insert(to as usize, page);
        true
    }

    /// Rotates a page by a quarter-turn multiple, relative to its current
    /// rotation: its own `/Rotate`, or the nearest a node above it states
    /// (7.7.3.4).
    ///
    /// Returns false, having changed nothing, for a turn that is not a
    /// multiple of 90 (7.7.3.3: `/Rotate` "shall be a multiple of 90"): the
    /// nearest quarter is no turn a caller passing 45 asked for. A `/Rotate` the
    /// *document* states that is not a multiple is still read leniently,
    /// rounded, as [`crate::pages::normalize_rotation`] reads it.
    pub fn rotate_page(&mut self, index: u32, degrees: i64) -> bool {
        if degrees % 90 != 0 {
            return false;
        }
        let Some(reference) = self.page_ref(index) else {
            return false;
        };
        let Some(Object::Dict(mut dict)) = self.get(reference) else {
            return false;
        };

        let rotate = self.intern(b"Rotate");
        let current = self.inherited(&dict, rotate, Object::as_int).unwrap_or(0);
        // Each reduced before the sum: `/Rotate` is the document's to state,
        // and one near `i64::MAX` overflowed it (ruling 1). Reducing first
        // leaves the turn as it was, since the sum is taken modulo 360 anyway.
        let next = pages::normalize_rotation(current.rem_euclid(360) + degrees.rem_euclid(360));
        dict.insert(rotate, Object::Int(i64::from(next)));
        self.put(reference, Object::Dict(dict));
        true
    }

    /// Sets a page's `/CropBox` (14.11.2), in the page's own user space.
    ///
    /// The rectangle is written as the caller gives it. It is **not** clipped
    /// to the media box here, because 14.11.2 lets the two disagree and a
    /// reader is the one that reconciles them — `Page::crop_box` already does,
    /// and doing it twice would mean an editor could not write the document
    /// its caller asked for.
    ///
    /// A degenerate rectangle is refused rather than written: a crop box of no
    /// area is a page a viewer cannot show, and 7.9.5 wants two distinct
    /// corners.
    pub fn set_crop_box(&mut self, index: u32, x0: f64, y0: f64, x1: f64, y1: f64) -> bool {
        if ![x0, y0, x1, y1].iter().all(|v| v.is_finite()) {
            return false;
        }
        let (left, right) = (x0.min(x1), x0.max(x1));
        let (bottom, top) = (y0.min(y1), y0.max(y1));
        if right - left <= 0.0 || top - bottom <= 0.0 {
            return false;
        }
        let Some(reference) = self.page_ref(index) else {
            return false;
        };
        let Some(Object::Dict(mut dict)) = self.get(reference) else {
            return false;
        };
        let key = self.intern(b"CropBox");
        dict.insert(
            key,
            Object::Array(vec![
                Object::Real(left),
                Object::Real(bottom),
                Object::Real(right),
                Object::Real(top),
            ]),
        );
        self.put(reference, Object::Dict(dict));
        true
    }

    /// Inserts a blank page of the given size at `index`.
    ///
    /// `index` may equal the page count, which appends. A larger one is
    /// refused rather than clamped: a caller who miscounted wants to know,
    /// not to have the page land somewhere plausible.
    pub fn insert_page(&mut self, index: u32, width: f64, height: f64) -> Option<ObjRef> {
        let at = index as usize;
        if index > self.page_count() || !width.is_finite() || !height.is_finite() {
            return None;
        }
        if width <= 0.0 || height <= 0.0 {
            return None;
        }

        let reference = self.allocate();
        let mut dict = Dict::new();
        dict.insert(Name::TYPE, Object::Name(self.intern(b"Page")));
        dict.insert(
            Name::MEDIA_BOX,
            Object::Array(vec![
                Object::Int(0),
                Object::Int(0),
                Object::Real(width),
                Object::Real(height),
            ]),
        );
        dict.insert(Name::RESOURCES, Object::Dict(Dict::new()));
        // /Parent is written by `save`, which is the only place that knows
        // what the tree will look like once every operation has been applied.
        self.put(reference, Object::Dict(dict));

        self.ensure_order().insert(at, reference);
        Some(reference)
    }

    /// Copies a page from another document into this one, at `index`.
    ///
    /// Every object the page reaches is copied with it and renumbered, because
    /// the two documents number independently and the source's numbers mean
    /// nothing here. A shared resource copied twice is copied twice here;
    /// a rewrite with [`crate::write::WriteOptions::deduplicate_streams`]
    /// merges the streams among the copies, by dictionary and content, since a
    /// guess at sameness silently merges two different fonts.
    ///
    /// `source` may be the document this editor edits: the page is then
    /// duplicated.
    ///
    /// Returns the new page's reference, or `None` when the source has no such
    /// page.
    pub fn import_page(&mut self, source: &CosDocument, page: u32, index: u32) -> Option<ObjRef> {
        self.import_pages(source, &[page], index)?.pop()
    }

    /// Copies pages of another document into this one, in the order given,
    /// the first of them at `index`: each as
    /// [`DocumentEditor::import_page`] copies it, with what several of them
    /// reach — a font, an image, a form — copied once for all of them.
    ///
    /// Returns the new pages' references, or `None`, having changed nothing,
    /// when the source does not have one of the pages or `index` is past the
    /// end of this document.
    pub fn import_pages(
        &mut self,
        source: &CosDocument,
        pages: &[u32],
        index: u32,
    ) -> Option<Vec<ObjRef>> {
        if index > self.page_count() {
            return None;
        }
        // Counting builds the source's page index, which each of many pages
        // is then looked up in rather than walked to.
        if pages.len() > 1 {
            let _ = pages::count_counted(source, self.work.as_deref());
        }
        let mut read = Vec::with_capacity(pages.len());
        for page in pages {
            let from = pages::at_counted(source, *page, self.work.as_deref())?;
            // The page's own dictionary, minus the entries that describe
            // where it sat in a tree it is leaving.
            let object = source.get(from.reference).ok()?;
            let dict = without(object.as_dict()?, Name::PARENT);
            read.push((from, dict));
        }

        self.hold_encrypted(source);
        let mut copies = Copies::default();
        let mut brought = Vec::with_capacity(pages.len());
        for (from, mut dict) in read {
            // Inheritable attributes are resolved rather than inherited,
            // because the ancestors that carried them are not coming along.
            let [_, media_box, crop_box, rotate] = pages::inheritable_keys(source);
            let [_, _, own_crop, _] = pages::stated(source, &dict);
            dict.insert(media_box, rectangle(&from.media_box));
            if own_crop.is_none() && from.crop_box != from.media_box {
                dict.insert(crop_box, rectangle(&from.crop_box));
            }
            let resources = from.resources.clone().unwrap_or_default();
            dict.insert(Name::RESOURCES, Object::Dict(resources));
            if from.rotation != 0 {
                dict.insert(rotate, Object::Int(i64::from(from.rotation)));
            }
            let copied = copies.dict(self, source, &dict, 0)?;

            let reference = self.allocate();
            // Every number is the source's own.
            self.put_stated(reference, Object::Dict(copied));
            // A duplicate of one of the document's own pages, and every object
            // it reaches, is recorded with what it copies, for the save path's
            // readers (`DocumentEditor::record_copy`).
            if self.is_own(source) {
                self.record_copy(reference, from.reference);
            }
            brought.push(reference);
        }
        let at = index as usize;
        self.ensure_order().splice(at..at, brought.iter().copied());
        Some(brought)
    }

    /// An inheritable attribute of `page`, a page or a node of the page tree,
    /// as this editor has it: the page's own value, or the nearest ancestor's
    /// (7.7.3.4), that `read` makes something of.
    pub(super) fn inherited<T>(
        &self,
        page: &Dict,
        key: Name,
        read: impl Fn(&Object) -> Option<T>,
    ) -> Option<T> {
        // What one node says: the value, or else which node is above it.
        let says = |node: &Dict| match read(&self.resolve_key(node, key)) {
            Some(value) => Ok(value),
            None => Err(node.get_ref(Name::PARENT)),
        };
        let mut said = says(page);
        for _ in 0..limits::MAX_NEST_DEPTH {
            let Err(Some(parent)) = said else {
                break;
            };
            said = self.reading(parent, says)?;
        }
        said.ok()
    }

    /// Whether `source` is the very document this editor edits, so that what
    /// is copied from it is a copy of one of its own objects.
    pub(super) fn is_own(&self, source: &CosDocument) -> bool {
        std::ptr::eq(source, Arc::as_ptr(&self.doc))
    }

    /// Remembers that something of `source` is copied here: what an encrypted
    /// document's objects say arrives decrypted, and a save that writes no
    /// encryption writes it so.
    pub(super) fn hold_encrypted(&mut self, source: &CosDocument) {
        self.encrypted_source |= source.is_encrypted();
    }

    /// Keeps only the pages in `keep`, in that order.
    ///
    /// The split half of split-and-merge: saving the result with different
    /// selections divides a document, **on a rewrite with
    /// [`crate::write::WriteOptions::garbage_collect`]** — without it a
    /// rewrite keeps every object, so each piece still carries every dropped
    /// page and its content, unreferenced and readable by anyone who scans the
    /// file. Even collected, a dropped page that something this call leaves —
    /// an outline item, a named destination, a link on a kept page — still
    /// names is reached and kept, outside the page tree, so a piece is not a
    /// redaction (`docs/features/editing.md`, refused by name). Pages appear
    /// in the order given, so this reorders as well, and a repeated index
    /// appears twice — both are what a caller asking for an explicit order
    /// means. A page has one place in the page tree (7.7.3.2), so the second
    /// time it is a copy ([`DocumentEditor::part_page`]).
    ///
    /// Returns false when any index is out of range, having changed nothing.
    pub fn keep_pages(&mut self, keep: &[u32]) -> bool {
        let order = self.page_refs();
        if keep.iter().any(|i| *i as usize >= order.len()) {
            return false;
        }
        let kept: Vec<ObjRef> = keep
            .iter()
            .filter_map(|i| order.get(*i as usize).copied())
            .collect();
        let mut met = HashSet::with_capacity(kept.len());
        let again: Vec<u32> = (0u32..)
            .zip(&kept)
            .filter(|(_, page)| !met.insert(**page))
            .map(|(place, _)| place)
            .collect();
        *self.ensure_order() = kept;
        for place in again {
            self.part_page(place);
        }
        true
    }

    /// Appends operators to a page's content, wrapped so they cannot disturb
    /// what is already there.
    ///
    /// 8.10.1: a content stream may leave the graphics state unbalanced, so
    /// the existing content is bracketed with `q`/`Q` before anything is
    /// added — without that, a page whose content ends inside a `q` would
    /// apply its transform to the addition.
    pub fn append_content(&mut self, page: u32, operators: &[u8]) -> bool {
        let Some(reference) = self.page_ref(page) else {
            return false;
        };
        let Some(Object::Dict(mut dict)) = self.get(reference) else {
            return false;
        };

        let existing = self.page_content(reference);
        let mut data = Vec::with_capacity(existing.len() + operators.len() + 8);
        data.extend_from_slice(b"q\n");
        data.extend_from_slice(&existing);
        data.extend_from_slice(b"\nQ\nq\n");
        data.extend_from_slice(operators);
        data.extend_from_slice(b"\nQ\n");

        let content_ref = self.allocate();
        self.put_stream(
            content_ref,
            StreamData {
                dict: Dict::new(),
                data,
            },
        );
        dict.insert(Name::CONTENTS, Object::Ref(content_ref));
        self.put(reference, Object::Dict(dict));
        true
    }

    /// A page's current content, joined.
    fn page_content(&self, reference: ObjRef) -> Vec<u8> {
        let mut out = Vec::new();
        for r in self.page_contents(reference) {
            // An overlay stream is this editor's own work; otherwise the
            // document's decoded bytes. One reader for both, so that a caller
            // asking the same question through `stream_bytes` cannot get a
            // different answer from the one this uses.
            if let Some(bytes) = self.stream_bytes(r) {
                out.extend_from_slice(&bytes);
            }
            out.push(b'\n');
        }
        out
    }

    /// The media box of page `index` as this editor has it, for callers
    /// placing things on the page: its own or the one the page tree hands it,
    /// and US Letter for a page with neither, which is how one is read.
    /// `None` past the last page.
    #[must_use]
    pub fn page_box(&self, index: u32) -> Option<Rect> {
        let Some(Object::Dict(page)) = self.get(self.page_ref(index)?) else {
            return None;
        };
        let rect = |value: &Object| Rect::from_array(value.as_array()?);
        let stated = self.inherited(&page, Name::MEDIA_BOX, rect);
        Some(
            stated
                .filter(|rect| !rect.is_empty())
                .unwrap_or(Rect::US_LETTER),
        )
    }

    /// The page tree and page dictionaries a reordering changes.
    ///
    /// Returned rather than applied, because the two save modes build
    /// different object sets and both need them.
    ///
    /// The tree written is one node, the root, over every page in order, and
    /// a page reads under it as it read where it was
    /// ([`DocumentEditor::placed`]). Finding out what the nodes that go gave
    /// their pages takes a walk of the tree, counted, and only a tree that has
    /// such nodes over a page that stays is walked.
    pub(super) fn page_tree_updates(&self) -> Vec<(u32, Object)> {
        let Some((root, node, order)) = self.pending_tree() else {
            return Vec::new();
        };
        let above = self.above_pages(&node, order);
        let mut out = Vec::with_capacity(order.len() + 1);
        out.push((root.num, Object::Dict(over(node, order))));
        for reference in order {
            if let Some(Object::Dict(page)) = self.get(*reference) {
                let page = self.placed(reference.num, page, root, &above);
                out.push((reference.num, Object::Dict(page)));
            }
        }
        out
    }

    /// Object `r` as a save of this editor writes it: as the editor has it,
    /// and, while a page operation's order waits for a save to write it, the
    /// page tree's root and each page under it as [`Self::page_tree_updates`]
    /// has them.
    pub(super) fn as_saved(&self, r: ObjRef) -> Option<Arc<Object>> {
        let object = Resolve::get(self, r).ok()?;
        let (Some((root, node, order)), Object::Dict(dict)) = (self.pending_tree(), &*object)
        else {
            return Some(object);
        };
        let saved = if r.num == root.num {
            over(node, order)
        } else if order.iter().any(|page| page.num == r.num) {
            let above = self.above_pages(&node, order);
            self.placed(r.num, dict.clone(), root, &above)
        } else {
            return Some(object);
        };
        Some(Arc::new(Object::Dict(saved)))
    }

    /// The page tree a save is to write over the page order an edit has made:
    /// its root, the root's dictionary as this editor has it, and the order.
    fn pending_tree(&self) -> Option<(ObjRef, Dict, &[ObjRef])> {
        let order = self.page_order.as_deref()?;
        let root = self.catalog()?.get_ref(Name::PAGES)?;
        match self.get(root)? {
            Object::Dict(node) => Some((root, node, order)),
            _ => None,
        }
    }

    /// What stands over the pages of `order` in the tree as this editor has
    /// it, whose root is `tree`.
    fn above_pages(&self, tree: &Dict, order: &[ObjRef]) -> AbovePages {
        let direct: HashSet<u32> = self
            .resolve_key(tree, Name::KIDS)
            .as_array()
            .unwrap_or_default()
            .iter()
            .filter_map(Object::as_objref)
            .map(|kid| kid.num)
            .collect();
        // A page of the document's own that is not the root's own kid stands
        // under a node between them; one with a number past the document's is
        // new, and stands nowhere yet.
        let last = self.doc.max_object_number();
        let inner = order
            .iter()
            .any(|page| page.num <= last && !direct.contains(&page.num))
            .then(|| pages::from_inner_nodes(self, self.work.as_deref()));
        AbovePages {
            root: pages::stated(self, tree),
            direct,
            inner: inner.unwrap_or_default(),
        }
    }

    /// `page`, object `num`, as it stands under the tree's root alone.
    ///
    /// 7.7.3.2: every page names its parent, and a reader walking upward from
    /// a page — for an inherited attribute, or to find which document it
    /// belongs to — needs it. An inserted or imported page has never had one,
    /// and a moved page may have belonged to a node that is no longer in the
    /// tree, so every page is pointed at the root rather than only the new
    /// arrivals.
    ///
    /// It is given what it needs of its own to read there as it read where it
    /// was (7.7.3.4): what a node that goes gave it, as that node states it;
    /// and, for a page new to the tree, its own default for what the root
    /// states and the page never had — its whole media box shown, no turn, no
    /// resources.
    fn placed(&self, num: u32, mut page: Dict, root: ObjRef, above: &AbovePages) -> Dict {
        page.insert(Name::PARENT, Object::Ref(root));
        if above.direct.contains(&num) {
            return page;
        }
        let keys = pages::inheritable_keys(&self.doc);
        if let Some(taken) = above.inner.get(&num) {
            for (key, value) in keys.into_iter().zip(taken) {
                if let Some(value) = value {
                    page.insert(key, value.clone());
                }
            }
            return page;
        }
        let [resources, media_box, crop_box, rotate] = keys;
        let [own_resources, _, own_crop, own_rotate] = pages::stated(self, &page);
        let [root_resources, _, root_crop, root_rotate] = &above.root;
        if own_resources.is_none() && root_resources.is_some() {
            page.insert(resources, Object::Dict(Dict::new()));
        }
        let rect = |object: &Object| {
            let read = Resolve::resolve(self, object);
            read.as_array().and_then(Rect::from_array)
        };
        if let (None, Some(crop), Some(media)) = (own_crop, root_crop, page.get(media_box).cloned())
        {
            let shown = rect(crop).zip(rect(&media));
            if shown.is_some_and(|(crop, media)| {
                crop.intersect(&media).is_some_and(|shown| shown != media)
            }) {
                page.insert(crop_box, media);
            }
        }
        let turned = root_rotate.as_ref().map(|turn| self.resolve(turn));
        let turned = turned.and_then(|turn| turn.as_int());
        if own_rotate.is_none() && turned.is_some_and(|turn| pages::normalize_rotation(turn) != 0) {
            page.insert(rotate, Object::Int(0));
        }
        page
    }
}

/// `node`, a page tree's root, over the pages of `order` and nothing else.
fn over(mut node: Dict, order: &[ObjRef]) -> Dict {
    node.insert(
        Name::KIDS,
        Object::Array(order.iter().map(|r| Object::Ref(*r)).collect()),
    );
    node.insert(Name::COUNT, Object::Int(order.len() as i64));
    node
}

/// What stands over the pages of a tree that is about to be one node
/// ([`DocumentEditor::placed`]).
struct AbovePages {
    /// What the root states of what a page inherits.
    root: Stated,
    /// The root's own kids.
    direct: HashSet<u32>,
    /// What each page takes from the nodes between it and the root, where a
    /// page of the order has any.
    inner: HashMap<u32, Stated>,
}
