//! Page operations: the page order, page boxes and content, and copying a
//! page in from another document.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use super::graft::Grafts;
use super::{without, DocumentEditor};
use crate::build::image::image_xobject;
use crate::build::ImageData;
use crate::copy::CopyInto;
use crate::doc::CosDocument;
use crate::limits;
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};
use crate::pages::{self, Rect, Stated};
use crate::resolve::{array_at, integer, Resolve};
use crate::transition::PageTransition;
use crate::write::{self, StreamData, Written};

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

    fn written(&self, at: ObjRef) -> Option<&Dict> {
        match self.overlay.get(&at.num) {
            Some(Written::Object(Object::Dict(dict))) => Some(dict),
            _ => None,
        }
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
            Some(order) => order.to_vec(),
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

    /// Whether `page` is a page of the document, as this editor has it.
    pub(super) fn has_page(&self, page: ObjRef) -> bool {
        match &self.page_order {
            Some(order) => order.contains(&page),
            None => pages::index_counted(&self.doc, self.work.as_deref())
                .position(page)
                .is_some(),
        }
    }

    pub(super) fn ensure_order(&mut self) -> &mut Vec<ObjRef> {
        self.changes();
        if self.page_order.is_none() {
            let order = self.page_refs();
            self.root_for(&order);
            self.share_resources_of_nodes(&order);
            self.page_order = Some(Arc::new(order));
        }
        Arc::make_mut(self.page_order.get_or_insert_default())
    }

    /// Sees that the catalog names a node for a save to write the pages of
    /// `order` under (7.7.2).
    ///
    /// A damaged document may have none, and no page then, or no catalog; and
    /// one whose catalog names a page is read as that page alone, which can
    /// have no other beside it. Each is given what it lacks.
    fn root_for(&mut self, order: &[ObjRef]) {
        let named = self.catalog();
        let named = named.and_then(|catalog| catalog.get_ref(Name::PAGES));
        let is_node = |root| !order.contains(&root) && self.reading(root, |_| ()).is_some();
        if named.is_some_and(is_node) {
            return;
        }
        let mut node = Dict::new();
        node.insert(Name::TYPE, Object::Name(Name::PAGES));
        let root = self.allocate();
        self.put(root, Object::Dict(over(node, order)));
        let name_it = |catalog: &mut Dict| {
            catalog.insert(Name::PAGES, Object::Ref(root));
        };
        if !self.update_catalog(name_it) {
            let mut catalog = Dict::new();
            catalog.insert(Name::TYPE, Object::Name(self.intern(b"Catalog")));
            name_it(&mut catalog);
            let at = self.allocate();
            self.put(at, Object::Dict(catalog));
            Arc::make_mut(&mut self.trailer).insert(Name::ROOT, Object::Ref(at));
        }
    }

    /// Gives the resources a node between the page tree's root and the pages
    /// of `order` holds itself an object of their own, for the node to name.
    ///
    /// Such a node goes when a save writes the tree over a page order, and
    /// what it gave a page the page then states as the node did
    /// ([`DocumentEditor::placed`]): this way the pages under it go on sharing
    /// one dictionary.
    pub(super) fn share_resources_of_nodes(&mut self, order: &[ObjRef]) {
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
    /// What else the document says of the page, an item of the outline that
    /// goes there or a link, stands in the editor and is left out by a save
    /// ([`DocumentEditor::save`]), so a page put back before one is as it was.
    ///
    /// Bounds are checked **before** the page order is materialized, so a
    /// refused operation leaves the editor genuinely unchanged rather than
    /// merely unchanged in content — `is_dirty` must not become true because
    /// someone asked for a page that is not there.
    ///
    /// The pages with nothing on them go, from the last to the first, so that the others keep their
    /// places until each is looked at:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor};
    /// # let mut builder = DocumentBuilder::new();
    /// # for content in [&b"0 0 100 50 re f"[..], b"", b"50 0 100 50 re f", b""] {
    /// #     builder.add_page(200.0, 100.0, |page| page.raw(content));
    /// # }
    /// # let document = Arc::new(CosDocument::open(builder.finish())?);
    /// let mut editor = DocumentEditor::new(document);
    /// for index in (0..editor.page_count()).rev() {
    ///     let page = editor.page_ref(index).ok_or("no such page")?;
    ///     let contents = editor.page_contents(page).into_iter();
    ///     let operators = contents.filter_map(|content| editor.stream_bytes(content)).flatten();
    ///     if operators.collect::<Vec<u8>>().trim_ascii().is_empty() {
    ///         editor.delete_page(index);
    ///     }
    /// }
    /// assert_eq!(editor.page_count(), 2);
    /// assert!(!editor.delete_page(2), "there is none any more");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn delete_page(&mut self, index: u32) -> bool {
        let _entry = self.enter("delete_page");
        if index >= self.page_count() {
            return false;
        }
        let page = self.ensure_order().remove(index as usize);
        self.removed_pages.insert(page.num);
        true
    }

    /// Moves a page to a new position.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor};
    /// # let mut builder = DocumentBuilder::new();
    /// # for _ in 0..3 {
    /// #     builder.add_page(200.0, 100.0, |_| {});
    /// # }
    /// # let document = Arc::new(CosDocument::open(builder.finish())?);
    /// let mut editor = DocumentEditor::new(document);
    /// let before = editor.page_refs();
    /// // The last page comes first.
    /// assert!(editor.move_page(2, 0));
    /// assert_eq!(editor.page_refs(), [before[2], before[0], before[1]]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn move_page(&mut self, from: u32, to: u32) -> bool {
        let _entry = self.enter("move_page");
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
        let _entry = self.enter("rotate_page");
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

    /// Sets how a page comes to the screen in a presentation, its `/Trans`
    /// (12.4.4), or with `None` takes out what it says of that. A transition it had
    /// is replaced whole.
    ///
    /// Returns false, having changed nothing, for one that Table 162 does not have
    /// ([`PageTransition::is_writable`]) and for a page there is not.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::transition::{page_duration, page_transition};
    /// # use tinker_pdf_cos::{
    /// #     CosDocument, DocumentBuilder, DocumentEditor, PageTransition, TransitionStyle,
    /// #     WriteOptions,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # for _ in 0..3 {
    /// #     builder.add_page(200.0, 100.0, |_| {});
    /// # }
    /// # let document = Arc::new(CosDocument::open(builder.finish())?);
    /// let mut editor = DocumentEditor::new(document);
    /// // Each page fades in for half a second and stays for ten.
    /// let fade = PageTransition { style: TransitionStyle::Fade, duration: 0.5 };
    /// for index in 0..editor.page_count() {
    ///     editor.set_page_transition(index, Some(&fade));
    ///     editor.set_page_duration(index, Some(10.0));
    /// }
    /// let page = editor.page_ref(2).ok_or("no such page")?;
    /// let saved = CosDocument::open(editor.save(&WriteOptions::default()))?;
    /// assert_eq!(page_transition(&saved, page), Some(fade));
    /// assert_eq!(page_duration(&saved, page), Some(10.0));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn set_page_transition(&mut self, index: u32, transition: Option<&PageTransition>) -> bool {
        let _entry = self.enter("set_page_transition");
        if transition.is_some_and(|transition| !transition.is_writable()) {
            return false;
        }
        let transition = transition.map(|to| Object::Dict(to.dictionary(self.doc.names_table())));
        self.set_page_entry(index, b"Trans", transition)
    }

    /// Sets how many seconds a page stays on the screen in a presentation before the
    /// next one comes unasked, its `/Dur` (12.4.4), or with `None` that it stays
    /// until it is left.
    ///
    /// Returns false, having changed nothing, for a number that is none or below
    /// nothing, and for a page there is not.
    pub fn set_page_duration(&mut self, index: u32, seconds: Option<f64>) -> bool {
        let _entry = self.enter("set_page_duration");
        if !seconds.is_none_or(|seconds| seconds.is_finite() && seconds >= 0.0) {
            return false;
        }
        self.set_page_entry(index, b"Dur", seconds.map(Object::Real))
    }

    /// Has a page state `value` for `key`, its numbers as the caller has them, or
    /// nothing.
    fn set_page_entry(&mut self, index: u32, key: &[u8], value: Option<Object>) -> bool {
        let Some(reference) = self.page_ref(index) else {
            return false;
        };
        let Some(Object::Dict(mut dict)) = self.get(reference) else {
            return false;
        };
        let key = self.intern(key);
        let mut stated = Vec::new();
        match value {
            Some(value) => {
                write::long_reals(&value, &mut stated);
                dict.insert(key, value);
            }
            None if !dict.contains_key(key) => return true,
            None => dict = without(&dict, key),
        }
        self.put_among(reference, Object::Dict(dict), stated);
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
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{pages, CosDocument, DocumentBuilder, DocumentEditor, WriteOptions};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let document = Arc::new(CosDocument::open(builder.finish())?);
    /// let mut editor = DocumentEditor::new(document);
    /// // Ten units of the page are cut off on every side.
    /// let sheet = editor.page_box(0).ok_or("no such page")?;
    /// editor.set_crop_box(0, sheet.x0 + 10.0, sheet.y0 + 10.0, sheet.x1 - 10.0, sheet.y1 - 10.0);
    /// let saved = CosDocument::open(editor.save(&WriteOptions::default()))?;
    /// let page = pages::at(&saved, 0).ok_or("no such page")?;
    /// assert_eq!(page.display_size(), (180.0, 80.0));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn set_crop_box(&mut self, index: u32, x0: f64, y0: f64, x1: f64, y1: f64) -> bool {
        let _entry = self.enter("set_crop_box");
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

    /// Has `image` be the thumbnail of page `index`, its picture in small
    /// (12.3.4), and returns the image it is written as. One the page has goes,
    /// and out of the document where nothing else has it.
    ///
    /// A thumbnail is in `/DeviceGray` or `/DeviceRGB`, or indices into colours of
    /// either, and has no opacity.
    ///
    /// Returns `None`, changing nothing, for an image that is anything else or
    /// that is not of the size it claims, and for a page that is not there.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{pages, CosDocument, DocumentBuilder, DocumentEditor, ImageData};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let document = Arc::new(CosDocument::open(builder.finish())?);
    /// let mut editor = DocumentEditor::new(document);
    /// // Two pixels by one, as a picture of a page would be a hundred by fifty.
    /// let small = ImageData::Gray8 { width: 2, height: 1, data: &[40, 220] };
    /// let picture = editor.set_page_thumbnail(0, &small).ok_or("no such page")?;
    /// let page = editor.page_ref(0).ok_or("no such page")?;
    /// assert_eq!(pages::thumbnail(&editor, page), Some(picture));
    ///
    /// assert_eq!(editor.remove_page_thumbnails(&[0, 1]), 1, "one of the two had one");
    /// assert_eq!(pages::thumbnail(&editor, page), None);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn set_page_thumbnail(&mut self, index: u32, image: &ImageData<'_>) -> Option<ObjRef> {
        let _entry = self.enter("set_page_thumbnail");
        let page = self.page_ref(index)?;
        let Object::Dict(mut dict) = self.get(page)? else {
            return None;
        };
        let written = image_xobject(self.doc.names_table(), image, &|_| None)?;
        if written.mask.is_some() || !self.is_for_a_thumbnail(&written.image.dict) {
            return None;
        }
        let key = self.intern(b"Thumb");
        let old = dict.get_ref(key);
        let picture = self.allocate();
        self.put_stream(picture, written.image);
        dict.insert(key, Object::Ref(picture));
        self.put_dict_stated(page, dict);
        self.delete_unreached(old.as_slice());
        Some(picture)
    }

    /// Whether the image `dict` is in a space that 12.3.4 has a thumbnail be in.
    fn is_for_a_thumbnail(&self, dict: &Dict) -> bool {
        let is_let = |space: &Object| {
            let name = space.as_name().and_then(|name| self.doc.name_bytes(name));
            matches!(name.as_deref(), Some(b"DeviceGray" | b"DeviceRGB"))
        };
        match dict.get(Name::COLOR_SPACE) {
            // 8.6.6.3: `[/Indexed base hival lookup]`.
            Some(Object::Array(indexed)) => indexed.get(1).is_some_and(is_let),
            space => space.is_some_and(is_let),
        }
    }

    /// Takes the thumbnails off the pages `pages` (12.3.4), and out of the document
    /// each that nothing else has. Returns how many pages had one.
    ///
    /// The whole document is looked through for what else has them, once for all
    /// the pages.
    pub fn remove_page_thumbnails(&mut self, pages: &[u32]) -> usize {
        let _entry = self.enter("remove_page_thumbnails");
        let key = self.intern(b"Thumb");
        let (mut removed, mut loose) = (0, Vec::new());
        for index in pages {
            let Some(page) = self.page_ref(*index) else {
                continue;
            };
            let Some(Object::Dict(dict)) = self.get(page) else {
                continue;
            };
            if !dict.contains_key(key) {
                continue;
            }
            loose.extend(dict.get_ref(key));
            self.put_dict_stated(page, without(&dict, key));
            removed += 1;
        }
        self.delete_unreached(&loose);
        removed
    }

    /// Inserts a blank page of the given size at `index`.
    ///
    /// `index` may equal the page count, which appends. A larger one is
    /// refused rather than clamped: a caller who miscounted wants to know,
    /// not to have the page land somewhere plausible.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(595.0, 842.0, |_| {});
    /// # let document = Arc::new(CosDocument::open(builder.finish())?);
    /// let mut editor = DocumentEditor::new(document);
    /// // A cover as large as the first page, with a bar across it.
    /// let sheet = editor.page_box(0).ok_or("no page")?;
    /// let cover = editor.insert_page(0, sheet.width(), sheet.height()).ok_or("not inserted")?;
    /// editor.append_content(0, b"0.2 0.3 0.6 rg 0 600 595 80 re f");
    /// assert_eq!(editor.page_ref(0), Some(cover));
    /// assert_eq!(editor.page_count(), 2);
    /// assert_eq!(editor.insert_page(9, 595.0, 842.0), None, "there are not nine");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn insert_page(&mut self, index: u32, width: f64, height: f64) -> Option<ObjRef> {
        let _entry = self.enter("insert_page");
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
    /// nothing here. A resource two imports share is copied for each;
    /// a rewrite with [`crate::write::WriteOptions::deduplicate_streams`]
    /// merges the streams among the copies, by dictionary and content, since a
    /// guess at sameness silently merges two different fonts.
    /// [`DocumentEditor::graft_page`] shares it between them instead.
    ///
    /// Other pages of the source are not copied. A link to one leads nowhere
    /// here, its destination null, where `graft_page` has the pages of one
    /// document know each other.
    ///
    /// The layers the page is drawn in (8.11) come along and are listed in this
    /// document's `/OCProperties`, shown or hidden as the source's default
    /// configuration has them.
    ///
    /// `source` may be the document this editor edits: the page is then
    /// duplicated, a link on it to another page of the document leads there
    /// still, and it is drawn in the layers the page is.
    ///
    /// Returns the new page's reference, or `None` when the source has no such
    /// page, or something it reaches has not arrived.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(595.0, 842.0, |_| {});
    /// # let letter = Arc::new(CosDocument::open(builder.finish())?);
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(842.0, 595.0, |page| page.raw(b"100 100 400 200 re f"));
    /// # let terms = CosDocument::open(builder.finish())?;
    /// let mut editor = DocumentEditor::new(letter);
    /// let end = editor.page_count();
    /// let added = editor.import_page(&terms, 0, end).ok_or("no such page")?;
    /// assert_eq!(editor.page_ref(1), Some(added));
    /// assert_eq!(editor.page_box(1).map(|sheet| sheet.width()), Some(842.0));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn import_page(&mut self, source: &CosDocument, page: u32, index: u32) -> Option<ObjRef> {
        let _entry = self.enter("import_page");
        self.import_pages(source, &[page], index)?.pop()
    }

    /// Copies pages of another document into this one, in the order given,
    /// the first of them at `index`: each as
    /// [`DocumentEditor::import_page`] copies it, but knowing each other, as
    /// pages grafted through one map do ([`DocumentEditor::graft_page`]). What
    /// several of them reach — a font, an image, a form — is copied once for
    /// all of them, and a link from one to another leads there.
    ///
    /// Returns the new pages' references, or `None`, having changed nothing,
    /// when the source does not have one of the pages, `index` is past the end of
    /// this document, or something of the pages has not arrived
    /// (`docs/design/streaming-open.md`, *An edit*).
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     links, Action, CosDocument, DestKind, Destination, DocumentBuilder, DocumentEditor,
    /// #     Target, WriteOptions,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let document = Arc::new(CosDocument::open(builder.finish())?);
    /// # let mut builder = DocumentBuilder::new();
    /// # let to_the_third = Target::Page { index: 2, view: DestKind::Fit };
    /// # builder.add_page(200.0, 100.0, |page| {
    /// #     page.link(10.0, 10.0, 50.0, 20.0, &to_the_third);
    /// # });
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let source = CosDocument::open(builder.finish())?;
    /// let mut editor = DocumentEditor::new(document);
    /// // Two pages of three, the first of which has a link to the other.
    /// let added = editor.import_pages(&source, &[0, 2], 1).ok_or("no such page")?;
    /// assert_eq!(editor.page_count(), 3);
    ///
    /// let saved = CosDocument::open(editor.save(&WriteOptions::default()))?;
    /// let target = links(&saved, added[0]).remove(0).target;
    /// let Some(Action::GoTo(Destination::Explicit { page_ref, .. })) = target else {
    ///     return Err("the link leads nowhere".into());
    /// };
    /// assert_eq!(page_ref, Some(added[1]));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn import_pages(
        &mut self,
        source: &CosDocument,
        pages: &[u32],
        index: u32,
    ) -> Option<Vec<ObjRef>> {
        let _entry = self.enter("import_pages");
        let brought = self.if_whole(source, |editor| {
            editor.import_through(source, pages, index, &mut Grafts::default())
        });
        brought.ok()?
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

    /// Remembers that something of `source` is copied here: what an encrypted
    /// document's objects say arrives decrypted, and a save that writes no
    /// encryption writes it so.
    pub(super) fn hold_encrypted(&mut self, source: &CosDocument) {
        self.encrypted_source |= source.is_encrypted();
    }

    /// Keeps only the pages in `keep`, in that order.
    ///
    /// The split half of split-and-merge: saving the result with different
    /// selections divides a document. What it says of a page it no longer has
    /// a save leaves out, as after [`DocumentEditor::delete_page`]; the page
    /// itself goes **on a rewrite with
    /// [`crate::write::WriteOptions::garbage_collect`]**, and without it a
    /// rewrite keeps every object, so each piece still carries every dropped
    /// page and its content, unreferenced and readable by anyone who scans the
    /// file. Pages appear in the order given, so this reorders as well, and a
    /// repeated index appears twice — both are what a caller asking for an
    /// explicit order means. A page has one place in the page tree (7.7.3.2),
    /// so the second time it is a copy ([`DocumentEditor::part_page`]).
    ///
    /// Returns false when any index is out of range, having changed nothing.
    ///
    /// A document is parted in two, the pages with odd numbers and those with even ones:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{pages, CosDocument, DocumentBuilder, DocumentEditor, WriteOptions};
    /// # let mut builder = DocumentBuilder::new();
    /// # for _ in 0..5 {
    /// #     builder.add_page(200.0, 100.0, |_| {});
    /// # }
    /// # let document = Arc::new(CosDocument::open(builder.finish())?);
    /// let options = WriteOptions {
    ///     garbage_collect: true,
    ///     ..WriteOptions::default()
    /// };
    /// let mut counts = Vec::new();
    /// for first in [0, 1] {
    ///     let mut editor = DocumentEditor::new(Arc::clone(&document));
    ///     let half: Vec<u32> = (first..editor.page_count()).step_by(2).collect();
    ///     editor.keep_pages(&half);
    ///     counts.push(pages::count(&CosDocument::open(editor.save(&options))?));
    /// }
    /// assert_eq!(counts, [3, 2]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn keep_pages(&mut self, keep: &[u32]) -> bool {
        let _entry = self.enter("keep_pages");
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
        let removed = order.iter().filter(|page| !met.contains(page));
        self.removed_pages.extend(removed.map(|page| page.num));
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
    ///
    /// Returns `false`, changing nothing, for a page there is not, and for one
    /// with more content than is read ([`crate::limits::MAX_PAGE_CONTENT`]),
    /// which would be left without the rest of it.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{pages, CosDocument, DocumentBuilder, DocumentEditor, WriteOptions};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |page| page.raw(b"2 0 0 2 0 0 cm 0 0 50 50 re f"));
    /// # let document = Arc::new(CosDocument::open(builder.finish())?);
    /// // The page's own content leaves its space doubled.
    /// let mut editor = DocumentEditor::new(document);
    /// editor.append_content(0, b"1 0 0 RG 10 10 180 80 re S");
    /// let saved = CosDocument::open(editor.save(&WriteOptions::default()))?;
    /// let page = pages::at(&saved, 0).ok_or("no page")?;
    /// let content = String::from_utf8(pages::content_bytes(&saved, &page))?;
    /// // It is restored before what is added, whose frame is where it was asked for.
    /// let restored = content.find('Q').ok_or("nothing is restored")?;
    /// let added = content.find("1 0 0 RG").ok_or("nothing was added")?;
    /// assert!(restored < added);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn append_content(&mut self, page: u32, operators: &[u8]) -> bool {
        let _entry = self.enter("append_content");
        let Some(reference) = self.page_ref(page) else {
            return false;
        };
        let Some(Object::Dict(mut dict)) = self.get(reference) else {
            return false;
        };

        let existing = self.joined_contents(reference);
        if existing.is_cut {
            return false;
        }
        let existing = existing.bytes;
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

    /// The media box of page `index` as this editor has it, for callers
    /// placing things on the page: its own or the one the page tree hands it,
    /// and US Letter for a page with neither, which is how one is read.
    /// `None` past the last page.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |page| {
    /// #     page.set_rotation(90);
    /// # });
    /// # let document = Arc::new(CosDocument::open(builder.finish())?);
    /// let editor = DocumentEditor::new(document);
    /// let sheet = editor.page_box(0).ok_or("no page")?;
    /// let is_on_its_side = editor.page_rotation(0).is_some_and(|degrees| degrees % 180 != 0);
    /// let shown = if is_on_its_side {
    ///     (sheet.height(), sheet.width())
    /// } else {
    ///     (sheet.width(), sheet.height())
    /// };
    /// assert_eq!(shown, (100.0, 200.0));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn page_box(&self, index: u32) -> Option<Rect> {
        let Some(Object::Dict(page)) = self.get(self.page_ref(index)?) else {
            return None;
        };
        let rect = |value: &Object| Rect::of(self, value);
        let stated = self.inherited(&page, Name::MEDIA_BOX, rect);
        let stated = stated.filter(|stated| !stated.is_empty());
        Some(stated.unwrap_or(Rect::US_LETTER))
    }

    /// How far page `index` is shown turned clockwise as this editor has it, in degrees
    /// (Table 30, `/Rotate`): the quarter turns that it has or inherits, and 0 where there
    /// are none. `None` past the last page.
    #[must_use]
    pub fn page_rotation(&self, index: u32) -> Option<u16> {
        let Object::Dict(page) = self.get(self.page_ref(index)?)? else {
            return None;
        };
        let stated = self.inherited(&page, self.intern(b"Rotate"), Object::as_int);
        Some(stated.map_or(0, pages::normalize_rotation))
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
    /// has them. What it says of a page that is gone is still in it.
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
        let order = self.page_order.as_ref()?.as_slice();
        let root = self.catalog()?.get_ref(Name::PAGES)?;
        match self.get(root)? {
            Object::Dict(node) => Some((root, node, order)),
            _ => None,
        }
    }

    /// What stands over the pages of `order` in the tree as this editor has
    /// it, whose root is `tree`.
    fn above_pages(&self, tree: &Dict, order: &[ObjRef]) -> AbovePages {
        let mut held = None;
        let (_, kids) = array_at(self, tree, Name::KIDS, &mut held).unwrap_or_default();
        let direct: HashSet<u32> = kids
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
        let rect = |object: &Object| Rect::of(self, object);
        if let (None, Some(crop), Some(media)) = (own_crop, root_crop, page.get(media_box).cloned())
        {
            let shown = rect(crop).zip(rect(&media));
            if shown.is_some_and(|(crop, media)| {
                crop.intersect(&media).is_some_and(|shown| shown != media)
            }) {
                page.insert(crop_box, media);
            }
        }
        let turned = root_rotate.as_ref().and_then(|turn| integer(self, turn));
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

/// `rect` as a file states one: four reals, the corners ordered.
pub(super) fn rect_array(rect: Rect) -> Object {
    Object::Array(
        [rect.x0, rect.y0, rect.x1, rect.y1]
            .map(Object::Real)
            .to_vec(),
    )
}
