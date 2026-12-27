//! Copying objects with everything they reach: out of another document, or
//! within this one.
//!
//! One walk does it for a page, a page's resources, a value out of another
//! document and an object of this one. It follows every reference, each source
//! object once whatever names it, so a cycle ends and what two objects share
//! their copies share; it holds its place in a list of its own rather than on
//! the stack, so a chain of a million references is copied whole; and it costs
//! what it visits. (What is drawn as part of other content, a page made a form
//! or placed on another, is copied by rules of its own, `copy.rs`'s.)
//!
//! **A page is copied by importing it and never by naming it.** What an object
//! says of a page — a link's destination, an annotation's `/P`, a structure
//! element's `/Pg` — would otherwise bring that page along as an object outside
//! the page tree, its `/Parent` after it, and the whole tree after that. So a
//! reference to a page of the source is one to that page's import, which takes
//! its object number the first time anything names it and stands as null until
//! the page arrives.
//!
//! **A copy claims no place in this document's structure tree.** The number a
//! page, an annotation or an XObject files itself under in its own document's
//! parent tree (`/StructParent`, `/StructParents`, 14.7.4.4) is an entry of this
//! document's here, if of anything, so what comes out of another document comes
//! without it, and without the document part a page says it is of (`/DPart`,
//! ISO 32000-2 14.12), whose tree stays behind.
//!
//! **A layer is the document's, and not of what is drawn in it.** One that comes
//! out of another document is listed among this document's (8.11.4.2), shown or
//! hidden as its own has it, since a reader shows a group that no document
//! lists whatever it was meant to be. A copy within the document is drawn in
//! the layers that its original is drawn in.
//!
//! **A merge has the last word on each object** ([`GraftMap::of_whole`]): it
//! brings the trees too, and says of an object about to be copied what it is to
//! say here.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use super::page_ops::rect_array;
use super::{without, DocumentEditor};
use crate::copy::Shown;
use crate::doc::CosDocument;
use crate::limits;
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object, StreamObj};
use crate::pages;
use crate::resolve::Resolve;
use crate::write::StreamData;

/// What one document's objects have become in another's editor.
///
/// Copies made through one map share what their sources share: the font two
/// pages draw with is copied for the first and named by the second, and a link
/// on one lands on the other. A map belongs to the document its objects come
/// from and to the editor they go to;
/// [`DocumentEditor::graft`] and [`DocumentEditor::graft_page`] read it and
/// add to it.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor, GraftMap};
/// # let mut two = DocumentBuilder::new();
/// # two.add_page(200.0, 100.0, |_| {});
/// # two.add_page(200.0, 100.0, |_| {});
/// # let source = Arc::new(CosDocument::open(two.finish())?);
/// # let mut one = DocumentBuilder::new();
/// # one.add_page(200.0, 100.0, |_| {});
/// let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(one.finish())?));
/// let mut map = GraftMap::new(Arc::clone(&source));
/// for page in 0..2 {
///     let end = editor.page_count();
///     editor.graft_page(&mut map, page, end).ok_or("no such page")?;
/// }
/// assert_eq!(editor.page_count(), 3);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// A rollback that takes back a copy is noticed, and so is a copy deleted: the
/// map's word is held to what the editor made through it, so an object whose
/// copy is gone is copied again, and a map used with another editor starts anew
/// there.
#[derive(Clone)]
pub struct GraftMap {
    source: Arc<CosDocument>,
    grafts: Grafts,
}

/// What an object of the source, or of a value handed to
/// [`DocumentEditor::graft`], which has no reference, is to be copied as; `None`
/// where that is what it is. A stream is asked about as itself and answered for
/// by its dictionary.
#[doc(hidden)]
pub type Rewrite = dyn Fn(&CosDocument, Option<ObjRef>, &Object) -> Option<Object> + Send + Sync;

impl std::fmt::Debug for GraftMap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The source is a whole document, which is not what a caller printing
        // a map wants to see.
        f.debug_struct("GraftMap")
            .field("copied", &self.grafts.copies.len())
            .field("pages", &self.grafts.pages.len())
            .field("given", &self.grafts.given.len())
            .finish_non_exhaustive()
    }
}

impl GraftMap {
    /// A map for `source`, which has copied nothing.
    #[must_use]
    pub fn new(source: Arc<CosDocument>) -> GraftMap {
        static MAPS: AtomicU64 = AtomicU64::new(1);
        GraftMap {
            source,
            grafts: Grafts {
                map: Some(MAPS.fetch_add(1, Ordering::Relaxed)),
                ..Grafts::default()
            },
        }
    }

    /// A map for a merge, which copies `source` **whole**: its pages, and what
    /// its catalog holds of them.
    ///
    /// Each object is copied as `rewrite` has it, asked once and before anything
    /// the object names is copied, so that nothing is brought along by what the
    /// answer leaves out. An entry of a structure tree stays for `rewrite` to
    /// renumber. And `source` may be the document the editor edits: what a copy
    /// says of a page is then of that page's copy, where a map of
    /// [`GraftMap::new`] leaves it at the page that is there.
    ///
    /// **Plumbing, not the surface**: the merge is the facade's, which is in
    /// another crate (`docs/design/merge.md`).
    #[doc(hidden)]
    #[must_use]
    pub fn of_whole(source: Arc<CosDocument>, rewrite: Arc<Rewrite>) -> GraftMap {
        let mut map = GraftMap::new(source);
        map.grafts.whole = Some(rewrite);
        map
    }

    /// The document whose objects it copies.
    #[must_use]
    pub fn source(&self) -> &CosDocument {
        &self.source
    }

    /// The same document, as the share of it this map holds.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{pages, CosDocument, DocumentBuilder, DocumentEditor, GraftMap};
    /// # let mut builder = DocumentBuilder::new();
    /// # for width in [200.0, 600.0, 400.0] {
    /// #     builder.add_page(width, 300.0, |_| {});
    /// # }
    /// # let source = Arc::new(CosDocument::open(builder.finish())?);
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 300.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// let mut map = GraftMap::new(source);
    /// // The pages of the source that are wider than they are high.
    /// let source = map.shared_source();
    /// for page in pages::collect(&source) {
    ///     let (width, height) = page.display_size();
    ///     if width > height {
    ///         let end = editor.page_count();
    ///         editor.graft_page(&mut map, page.index, end).ok_or("no such page")?;
    ///     }
    /// }
    /// assert_eq!(editor.page_count(), 3);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn shared_source(&self) -> Arc<CosDocument> {
        Arc::clone(&self.source)
    }

    /// Says that `source`, an object of the source, is `target` in the
    /// editor's document: a reference to it copied from now on names `target`,
    /// and it is not copied itself.
    ///
    /// For an object the two documents are to have one of: a structure tree's
    /// root, or a layer both have.
    ///
    /// Two documents set their text in the same font, and what is copied from one is set in the
    /// other's:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     pages, CosDocument, DocumentBuilder, DocumentEditor, GraftMap, Name, ObjRef,
    /// # };
    /// # let document = || {
    /// #     let mut builder = DocumentBuilder::new();
    /// #     builder.add_base_font(b"F", b"Helvetica");
    /// #     builder.add_page(200.0, 100.0, |page| page.text(b"F", 12.0, 20.0, 40.0, "Text"));
    /// #     CosDocument::open(builder.finish()).map(Arc::new)
    /// # };
    /// # let font_of = |document: &CosDocument, page: u32| {
    /// #     let page = pages::at(document, page)?;
    /// #     let fonts = page.resources.as_ref()?.get_dict(Name::FONT)?.clone();
    /// #     fonts.get_ref(document.intern(b"F"))
    /// # };
    /// # let (source, own) = (document()?, document()?);
    /// let mut editor = DocumentEditor::new(Arc::clone(&own));
    /// let mut map = GraftMap::new(source);
    /// let theirs = font_of(map.source(), 0).ok_or("no font")?;
    /// let ours = font_of(&own, 0).ok_or("no font")?;
    /// map.set(theirs, ours);
    /// editor.graft_page(&mut map, 0, 1).ok_or("no such page")?;
    /// assert_eq!(font_of(&*editor.view()?, 1), Some(ours));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn set(&mut self, source: ObjRef, target: ObjRef) {
        self.grafts.given.insert(source.num, target);
    }

    /// What `source`, an object of the source, was copied to by the editor that it was last
    /// used with; `None` for one that nothing copied so far has reached.
    ///
    /// Plumbing, hidden as [`GraftMap::of_whole`] is: the facade has more to say of some of
    /// the objects that a copy brings along.
    #[doc(hidden)]
    #[must_use]
    pub fn copy_of(&self, source: ObjRef) -> Option<ObjRef> {
        self.grafts.copies.get(&source.num).copied()
    }

    /// Takes back all that [`GraftMap::set`] has said.
    pub(super) fn unset(&mut self) {
        self.grafts.given.clear();
    }

    /// Says that `source` is a page of the source, which its page tree need not have, as a page
    /// that has a name need not be in it (12.7.6): it is not copied for being named.
    pub(super) fn has_page(&mut self, source: ObjRef) {
        self.grafts.unlisted.insert(source.num);
    }

    /// Has each of `instead` read for what the source has at its number: for a stream, for its
    /// dictionary.
    pub(super) fn reads(&mut self, instead: BTreeMap<u32, Object>) {
        self.grafts.instead = Arc::new(instead);
    }
}

/// What a walk has made of its source's objects, by their numbers there.
#[derive(Clone, Default)]
pub(super) struct Grafts {
    /// Which map this is, which each object made through it is marked with in
    /// the editor; `None` for one that ends with the call it is made in, whose
    /// word nothing can have taken back.
    map: Option<u64>,
    /// Objects copied.
    copies: HashMap<u32, ObjRef>,
    /// Pages, each at the number of its import, whether that has come yet.
    pages: HashMap<u32, ObjRef>,
    /// Objects a caller said stand for others ([`GraftMap::set`]).
    given: HashMap<u32, ObjRef>,
    /// Pages that a caller said are so ([`GraftMap::has_page`]).
    unlisted: HashSet<u32>,
    /// What a caller has read for what is there ([`GraftMap::reads`]).
    instead: Arc<BTreeMap<u32, Object>>,
    /// What says how each object is copied, where the source is copied whole
    /// ([`GraftMap::of_whole`]).
    whole: Option<Arc<Rewrite>>,
    /// Which layers the source shows, read when the first is copied.
    shown: Option<Shown>,
}

/// Where a walk reads.
#[derive(Clone, Copy)]
pub(super) enum From<'s> {
    /// A document: another, or the one this editor edits, as it was opened.
    Document(&'s CosDocument),
    /// This editor's own state.
    Editor,
}

/// One walk, over as many values as it is given.
pub(super) struct Graft<'g> {
    from: From<'g>,
    grafts: &'g mut Grafts,
    /// The page being imported, by its number in the source, and the number of
    /// the import once anything has named it.
    page: Option<(u32, Option<ObjRef>)>,
    /// Pages and layers of this editor's own document that something copied
    /// names, which are here already.
    here: HashSet<u32>,
    /// The editor's own pages, once a walk of its state has had to ask.
    pages: Option<HashSet<u32>>,
    /// The entries of the source's dictionaries that are not copied, by their
    /// names there.
    left_out: Vec<Name>,
    /// An object of the source, by its number there, and the number here that its
    /// copy takes in the place of a new one ([`DocumentEditor::graft_as`]).
    awaited: Option<(u32, ObjRef)>,
    /// The layers among the copies, and whether the source shows each, until they
    /// are listed here.
    layers: Vec<(ObjRef, bool)>,
}

impl<'g> Graft<'g> {
    fn new(from: From<'g>, grafts: &'g mut Grafts, left_out: Vec<Name>) -> Graft<'g> {
        Graft {
            from,
            grafts,
            page: None,
            here: HashSet::new(),
            pages: None,
            left_out,
            awaited: None,
            layers: Vec::new(),
        }
    }

    /// The entries of `dict` that are copied.
    fn entries<'d>(&'d self, dict: &'d Dict) -> impl Iterator<Item = &'d (Name, Object)> + 'd {
        dict.entries()
            .iter()
            .filter(|(key, _)| !self.left_out.contains(key))
    }

    /// What `object`, `r` of the source, is copied as, where that is not what it
    /// is.
    fn rewritten(&self, r: Option<ObjRef>, object: &Object) -> Option<Object> {
        let (From::Document(source), Some(rewrite)) = (self.from, &self.grafts.whole) else {
            return None;
        };
        Some(standing_for(object, rewrite(source, r, object)?))
    }

    /// The object `r` of `source`, or what is read for it.
    fn read(&self, source: &CosDocument, r: ObjRef) -> Option<Arc<Object>> {
        let object = source.get(r).ok()?;
        let instead = self.grafts.instead.get(&r.num);
        let instead = instead.map(|new| Arc::new(standing_for(&object, new.clone())));
        Some(instead.unwrap_or(object))
    }
}

/// `new` in the place of `object`: a stream has the data that it has.
fn standing_for(object: &Object, new: Object) -> Object {
    match (object, new) {
        (Object::Stream(stream), Object::Dict(dict)) => Object::Stream(StreamObj {
            dict,
            data_start: stream.data_start,
            len_hint: stream.len_hint,
        }),
        (_, new) => new,
    }
}

impl DocumentEditor {
    /// Copies `value`, a value of `map`'s source, into this document, and
    /// returns it as it is here: every object it reaches copied and renumbered,
    /// each once however many name it, and those the map has copied before
    /// named and not copied again.
    ///
    /// Pages are not copied. A reference to one is a reference to its import by
    /// [`DocumentEditor::graft_page`] through the same map, before or after
    /// this; a page never imported is null. A layer copied is listed in this
    /// document's `/OCProperties` (8.11.4.2), shown or hidden as the source's
    /// default configuration has it. In the editor's own document a page or a
    /// layer is there already, and stays what a copy names.
    ///
    /// Numbers are written as the source states them.
    ///
    /// Null, having copied nothing, where something it reaches has not arrived
    /// (`docs/design/streaming-open.md`, *An edit*).
    ///
    /// A font of another document is brought into this one, with all that it is made of:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     pages, CosDocument, DocumentBuilder, DocumentEditor, GraftMap, Name, Object,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_base_font(b"F", b"Times-Roman");
    /// # builder.add_page(200.0, 100.0, |page| page.text(b"F", 12.0, 20.0, 40.0, "Text"));
    /// # let source = Arc::new(CosDocument::open(builder.finish())?);
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// let page = pages::at(&source, 0).ok_or("no page")?;
    /// let resources = page.resources.ok_or("no resources")?;
    /// let fonts = resources.get_dict(Name::FONT).ok_or("no fonts")?;
    /// let font = fonts.get(source.intern(b"F")).ok_or("no such font")?;
    ///
    /// let mut map = GraftMap::new(Arc::clone(&source));
    /// let font = editor.graft(&mut map, font);
    /// let name = editor.add_resource(0, b"Font", b"F", font).ok_or("no page")?;
    /// let text = format!("BT /{} 12 Tf 20 40 Td (Text) Tj ET", String::from_utf8_lossy(&name));
    /// assert!(editor.append_content(0, text.as_bytes()));
    /// let base = editor.object_at("/Root/Pages/Kids/0/Resources/Font/F0/BaseFont")?;
    /// assert_eq!(base, Object::Name(editor.intern(b"Times-Roman")));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn graft(&mut self, map: &mut GraftMap, value: &Object) -> Object {
        let _entry = self.enter("graft");
        let copied = self.if_grafted(map, |editor, source, grafts| {
            let mut graft = editor.graft_from(source, grafts);
            let rewritten = graft.rewritten(None, value);
            let copied = editor.copy_reached(&mut graft, rewritten.as_ref().unwrap_or(value));
            editor.list_layers(&graft.layers);
            copied
        });
        copied.unwrap_or(Object::Null)
    }

    /// What `copy` answers, which copies out of `map`'s source through what `map` has made
    /// of it, as [`DocumentEditor::if_whole`] has it. What the map says of a copy that is
    /// taken back is held to what the editor has ([`GraftMap`]).
    fn if_grafted<T>(
        &mut self,
        map: &mut GraftMap,
        copy: impl FnOnce(&mut DocumentEditor, &CosDocument, &mut Grafts) -> T,
    ) -> Option<T> {
        let source = Arc::clone(&map.source);
        let knew = map.grafts.shown.is_some();
        let copied = self.if_whole(&source, |editor| copy(editor, &source, &mut map.grafts));
        if copied.is_err() && !knew {
            map.grafts.shown = None;
        }
        copied.ok()
    }

    /// Copies `from`, an object of `map`'s source, with everything it reaches, as
    /// [`DocumentEditor::graft`] does, but to `to`, a number that
    /// [`DocumentEditor::allocate`] has given out: what is written already can name
    /// it before it is there.
    ///
    /// Returns false where the map has something for `from` already, and where
    /// `from` is a page, which is imported and never copied; and, having copied
    /// nothing, where something it reaches has not arrived.
    ///
    /// **Plumbing, not the surface**: for the facade, whose edits name a font in the
    /// content they write before the font is made.
    #[doc(hidden)]
    pub fn graft_as(&mut self, map: &mut GraftMap, from: ObjRef, to: ObjRef) -> bool {
        let _entry = self.enter("graft_as");
        let copied = self.if_grafted(map, |editor, source, grafts| {
            let mut graft = editor.graft_from(source, grafts);
            if editor.became(&graft, from).is_some() {
                return false;
            }
            graft.awaited = Some((from.num, to));
            editor.copy_reached(&mut graft, &Object::Ref(from));
            editor.list_layers(&graft.layers);
            graft.awaited.is_none()
        });
        copied.unwrap_or(false)
    }

    /// Copies page `page` of `map`'s source into this document at `index`, as
    /// [`DocumentEditor::import_page`] does, sharing with what the map has
    /// copied: a font, an image or a form two pages draw is copied once, and a
    /// link from one page of the source to another lands on that page's import,
    /// whichever comes first.
    ///
    /// A page imported again through one map is a second page: it shares the
    /// first's content and resources, and its annotations are copied again with
    /// everything they reach, since an annotation belongs to one page (12.5.2).
    ///
    /// Returns the new page's reference, or `None`, having changed nothing,
    /// when the source has no such page, `index` is past the end, or something the
    /// page reaches has not arrived (`docs/design/streaming-open.md`, *An edit*).
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{pages, CosDocument, DocumentBuilder, DocumentEditor, GraftMap, Name};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_base_font(b"F", b"Times-Roman");
    /// # for _ in 0..2 {
    /// #     builder.add_page(200.0, 100.0, |page| page.text(b"F", 12.0, 20.0, 40.0, "Text"));
    /// # }
    /// # let source = Arc::new(CosDocument::open(builder.finish())?);
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// let mut map = GraftMap::new(source);
    /// editor.graft_page(&mut map, 0, 1).ok_or("no such page")?;
    /// editor.graft_page(&mut map, 1, 2).ok_or("no such page")?;
    /// // Both draw with the one font that was copied.
    /// let font = editor.entry_at("/Root/Pages/Kids/1/Resources/Font/F")?;
    /// assert_eq!(editor.entry_at("/Root/Pages/Kids/2/Resources/Font/F")?, font);
    /// assert!(font.as_objref().is_some());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn graft_page(&mut self, map: &mut GraftMap, page: u32, index: u32) -> Option<ObjRef> {
        let _entry = self.enter("graft_page");
        let brought = self.if_grafted(map, |editor, source, grafts| {
            editor.import_through(source, &[page], index, grafts)
        });
        brought??.pop()
    }

    /// Copies `object`, a value as this editor has it, with everything it
    /// reaches, so that either can be changed and the other stays as it was.
    ///
    /// A reference comes back as one to the copy. Pages and layers are not
    /// copied: what `object` says of one, its copy says too.
    /// ([`DocumentEditor::import_page`] duplicates a page.)
    ///
    /// Null, having copied nothing, where something it reaches has not arrived.
    ///
    /// A picture on two pages is to be another on the second:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor, ImageData, Object};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_image(b"Im", &ImageData::Gray8 { width: 1, height: 1, data: &[90] });
    /// # for _ in 0..2 {
    /// #     builder.add_page(200.0, 100.0, |page| page.image(b"Im", 0.0, 0.0, 50.0, 50.0));
    /// # }
    /// # let document = Arc::new(CosDocument::open(builder.finish())?);
    /// let mut editor = DocumentEditor::new(document);
    /// let picture = |page: u32| format!("/Root/Pages/Kids/{page}/Resources/XObject/Im");
    /// let (first, second) = (picture(0), picture(1));
    /// let shared = editor.entry_at(&second)?;
    /// assert_eq!(editor.entry_at(&first)?, shared);
    ///
    /// let own = editor.copy_object(&shared);
    /// editor.set_entry(&second, own)?;
    /// editor.set_entry(&format!("{second}/Interpolate"), Object::Bool(true))?;
    /// assert!(editor.object_at(&format!("{first}/Interpolate")).is_err(), "as it was");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn copy_object(&mut self, object: &Object) -> Object {
        let _entry = self.enter("copy_object");
        let doc = Arc::clone(&self.doc);
        let copied = self.if_whole(&doc, |editor| {
            let mut grafts = Grafts::default();
            let mut graft = Graft::new(From::Editor, &mut grafts, Vec::new());
            editor.copy_reached(&mut graft, object)
        });
        copied.unwrap_or(Object::Null)
    }

    /// A walk that copies out of `source` through `grafts`.
    fn graft_from<'g>(&self, source: &'g CosDocument, grafts: &'g mut Grafts) -> Graft<'g> {
        let left_out: &[&[u8]] = match (&grafts.whole, self.is_own(source)) {
            (Some(_), _) => &[b"DPart"],
            (None, false) => &[b"DPart", b"StructParent", b"StructParents"],
            (None, true) => &[],
        };
        let left_out = left_out.iter().map(|key| source.intern(key)).collect();
        Graft::new(From::Document(source), grafts, left_out)
    }

    /// Imports `pages` of `source` through `grafts`, the first at `index` and
    /// the others after it. `None`, having changed nothing, where the source
    /// does not have one of them or `index` is past the end.
    pub(super) fn import_through(
        &mut self,
        source: &CosDocument,
        pages: &[u32],
        index: u32,
        grafts: &mut Grafts,
    ) -> Option<Vec<ObjRef>> {
        if index > self.page_count() {
            return None;
        }
        // Counting builds the source's page index, which each of many pages
        // is then looked up in rather than walked to.
        if pages.len() > 1 {
            let _ = pages::count_counted(source, self.work.as_deref());
        }
        let mut graft = self.graft_from(source, grafts);
        let mut read = Vec::with_capacity(pages.len());
        for page in pages {
            let from = pages::at_counted(source, *page, self.work.as_deref())?;
            // The page's own dictionary, minus the entries that describe where
            // it sat in a tree it is leaving.
            let object = graft.read(source, from.reference)?;
            let mut dict = without(object.as_dict()?, Name::PARENT);
            // Inheritable attributes are resolved rather than inherited,
            // because the ancestors that carried them are not coming along.
            let [resources, media_box, crop_box, rotate] = pages::inheritable_keys(source);
            let [_, _, own_crop, _] = pages::stated(source, &dict);
            dict.insert(media_box, rect_array(from.media_box));
            if own_crop.is_none() && from.crop_box != from.media_box {
                dict.insert(crop_box, rect_array(from.crop_box));
            }
            let drawn_with = from.resources.unwrap_or_default();
            dict.insert(resources, Object::Dict(Arc::unwrap_or_clone(drawn_with)));
            if from.rotation != 0 {
                dict.insert(rotate, Object::Int(i64::from(from.rotation)));
            }
            let mut page = Object::Dict(dict);
            if let Some(rewritten) = graft.rewritten(Some(from.reference), &page) {
                page = rewritten;
            }
            let Object::Dict(dict) = page else {
                return None;
            };
            read.push((from.reference, dict));
        }

        let mut brought = Vec::with_capacity(read.len());
        for (from, dict) in read {
            brought.push(self.import(&mut graft, source, from, &dict));
        }
        self.list_layers(&graft.layers);
        let at = index as usize;
        self.ensure_order().splice(at..at, brought.iter().copied());
        Some(brought)
    }

    /// Copies `dict`, what page `from` of `source` is brought here as, and
    /// returns where it is.
    fn import(
        &mut self,
        graft: &mut Graft<'_>,
        source: &CosDocument,
        from: ObjRef,
        dict: &Dict,
    ) -> ObjRef {
        // A number the page took when something named it is this import's; one
        // a page already stands at is an earlier import's.
        let number = from.num;
        let taken = graft.grafts.pages.get(&number).copied();
        let taken = taken.filter(|at| self.made(graft.grafts, number, *at));
        let awaited = taken.filter(|at| self.get(*at).is_none_or(|object| object.is_null()));
        let again = taken.is_some() && awaited.is_none();
        let of_one_page = [source.intern(b"Annots"), source.intern(b"B")];

        graft.page = Some((number, awaited));
        let mut copied = Dict::with_capacity(dict.len());
        for (key, value) in dict.iter() {
            if graft.left_out.contains(key) {
                continue;
            }
            // What belongs to one page is copied for each import of it.
            let apart = again && of_one_page.contains(key);
            let shared = apart.then(|| std::mem::take(&mut graft.grafts.copies));
            let value = self.copy_reached(graft, value);
            if let Some(shared) = shared {
                graft.grafts.copies = shared;
            }
            copied.insert(self.named(source, *key), value);
        }
        let reference = match graft.page.take() {
            Some((_, Some(reference))) => reference,
            _ => self.allocate(),
        };
        // Every number is the source's own.
        self.put_stated(reference, Object::Dict(copied));
        if !again {
            graft.grafts.pages.insert(number, reference);
            self.mark(graft.grafts, number, reference);
        }
        // A duplicate of one of the document's own pages, and every object it
        // reaches, is recorded with what it copies, for the save path's
        // readers (`DocumentEditor::record_copy`).
        if self.is_own(source) {
            self.record_copy(reference, from);
        }
        reference
    }

    /// Whether `source` is the very document this editor edits, so that what
    /// is copied from it is a copy of one of its own objects.
    pub(super) fn is_own(&self, source: &CosDocument) -> bool {
        std::ptr::eq(source, Arc::as_ptr(&self.doc))
    }

    /// Whether `from` reads this editor's own document, so that what is copied
    /// is a copy of an object here.
    fn is_here(&self, from: From<'_>) -> bool {
        match from {
            From::Document(source) => self.is_own(source),
            From::Editor => true,
        }
    }

    /// Copies everything `value` reaches that `graft` has not copied, and
    /// returns `value` with each reference naming the copy.
    ///
    /// Each object takes its number as the walk first meets it, before what it
    /// refers to is walked, depth first: the numbering follows the source's
    /// own reading order, and a cycle finds a number and not a way round.
    pub(super) fn copy_reached(&mut self, graft: &mut Graft<'_>, value: &Object) -> Object {
        if let From::Document(source) = graft.from {
            self.hold_encrypted(source);
        }
        let mut fresh = Vec::new();
        let mut open = vec![references(graft, value).into_iter()];
        while let Some(names) = open.last_mut() {
            let Some(r) = names.next() else {
                open.pop();
                continue;
            };
            if self.became(graft, r).is_some() {
                continue;
            }
            if self.names_the_import(graft, r.num) {
                continue;
            }
            let read = match graft.from {
                From::Document(source) => graft.read(source, r),
                From::Editor => Resolve::get(self, r).ok(),
            };
            let mut object = read.unwrap_or_else(|| Arc::new(Object::Null));
            if self.is_page(graft, r, &object) {
                self.name_a_page(graft, r);
                continue;
            }
            // A document copied whole brings its layers as its merge has them.
            let is_layer = graft.grafts.whole.is_none() && self.is_group(graft.from, &object);
            if is_layer && self.is_here(graft.from) {
                graft.here.insert(r.num);
                continue;
            }
            if let Some(rewritten) = graft.rewritten(Some(r), &object) {
                object = Arc::new(rewritten);
            }
            let awaited = graft.awaited.take_if(|(number, _)| *number == r.num);
            let target = awaited.map_or_else(|| self.allocate(), |(_, target)| target);
            graft.grafts.copies.insert(r.num, target);
            self.mark(graft.grafts, r.num, target);
            if let From::Document(source) = graft.from {
                if is_layer {
                    let shown = &mut graft.grafts.shown;
                    let shown = shown.get_or_insert_with(|| Shown::of(source)).has(r);
                    graft.layers.push((target, shown));
                }
            }
            if self.is_here(graft.from) {
                self.record_copy(target, r);
            }
            open.push(references(graft, &object).into_iter());
            fresh.push((r, target, object));
        }

        for (r, target, object) in fresh {
            // The stored bytes, which are plaintext once the source has been
            // authenticated, plus the dictionary with the references inside it
            // renumbered.
            let data = match graft.from {
                From::Document(source) if object.as_stream().is_some() => {
                    Some(source.stream_raw(r).unwrap_or_default())
                }
                From::Document(_) => None,
                From::Editor => self.stored_data(r).unwrap_or_else(|_| Some(Vec::new())),
            };
            let copied = match object.as_stream() {
                Some(stream) => Object::Dict(self.renumbered_dict(graft, &stream.dict, 0)),
                None => self.renumbered(graft, &object, 0),
            };
            match (data, copied) {
                (Some(data), Object::Dict(dict)) => {
                    self.put_stream_stated(target, StreamData { dict, data });
                }
                (_, copied) => self.put_stated(target, copied),
            }
        }
        self.renumbered(graft, value, 0)
    }

    /// What `r`, an object of the source, is here, where that is settled.
    fn became(&self, graft: &Graft<'_>, r: ObjRef) -> Option<ObjRef> {
        let grafts = &*graft.grafts;
        if let Some((_, import)) = graft.page.filter(|(number, _)| *number == r.num) {
            return import;
        }
        if let Some(target) = grafts.given.get(&r.num) {
            return Some(*target);
        }
        let made = grafts.pages.get(&r.num).or(grafts.copies.get(&r.num));
        made.copied()
            .filter(|target| self.made(grafts, r.num, *target))
            .or_else(|| graft.here.contains(&r.num).then_some(r))
    }

    /// Gives the page being imported its number, where `num` is that page's:
    /// something it reaches names it.
    fn names_the_import(&mut self, graft: &mut Graft<'_>, num: u32) -> bool {
        match &mut graft.page {
            Some((number, import @ None)) if *number == num => {
                *import = Some(self.allocate());
                true
            }
            _ => false,
        }
    }

    /// Settles what `r`, a page of the source that is not being imported, is
    /// here: itself, in its own document, and elsewhere, or where the document
    /// is copied whole, the import that has yet to come.
    fn name_a_page(&mut self, graft: &mut Graft<'_>, r: ObjRef) {
        if self.is_here(graft.from) && graft.grafts.whole.is_none() {
            graft.here.insert(r.num);
            return;
        }
        let target = self.allocate();
        self.put_stated(target, Object::Null);
        graft.grafts.pages.insert(r.num, target);
        self.mark(graft.grafts, r.num, target);
    }

    /// Whether `object`, `r` of the source, is one of its pages: a leaf its
    /// page tree reaches, or one that the map was told of.
    ///
    /// The tree is asked only of a dictionary that could be one, so that a walk
    /// which meets none costs no pass over the pages.
    fn is_page(&self, graft: &mut Graft<'_>, r: ObjRef, object: &Object) -> bool {
        let Object::Dict(dict) = object else {
            return false;
        };
        if graft.grafts.unlisted.contains(&r.num) {
            return true;
        }
        let typed = self.type_in(graft.from, dict);
        let page = self.named_in(graft.from, b"Page");
        let shaped = [Name::PARENT, Name::MEDIA_BOX, Name::CONTENTS];
        if typed != Some(page) && !shaped.iter().any(|key| dict.contains_key(*key)) {
            return false;
        }
        match graft.from {
            From::Document(source) => {
                let index = pages::index_counted(source, self.work.as_deref());
                index.position(r).is_some() || index.position(ObjRef::new(r.num, 0)).is_some()
            }
            From::Editor => graft
                .pages
                .get_or_insert_with(|| self.page_refs().iter().map(|page| page.num).collect())
                .contains(&r.num),
        }
    }

    /// Whether `object`, read where `from` reads, is an optional content group
    /// (8.11.2.1).
    fn is_group(&self, from: From<'_>, object: &Object) -> bool {
        let typed = match object {
            Object::Dict(dict) => self.type_in(from, dict),
            _ => None,
        };
        typed.is_some_and(|typed| typed == self.named_in(from, b"OCG"))
    }

    /// The `/Type` of `dict`, read where `from` reads.
    fn type_in(&self, from: From<'_>, dict: &Dict) -> Option<Name> {
        let typed = match from {
            From::Document(source) => source.resolve_key(dict, Name::TYPE),
            From::Editor => Resolve::resolve_key(self, dict, Name::TYPE),
        };
        typed.as_name()
    }

    /// The symbol for `bytes` where `from` reads.
    fn named_in(&self, from: From<'_>, bytes: &[u8]) -> Name {
        match from {
            From::Document(source) => source.intern(bytes),
            From::Editor => self.intern(bytes),
        }
    }

    /// Marks `target` as what `grafts` made of object `num` of its source.
    fn mark(&mut self, grafts: &Grafts, num: u32, target: ObjRef) {
        if let Some(map) = grafts.map {
            self.grafted.insert(target.num, (map, num));
        }
    }

    /// Whether `target` is still what `grafts` made of object `num` of its
    /// source, in this editor.
    fn made(&self, grafts: &Grafts, num: u32, target: ObjRef) -> bool {
        let Some(map) = grafts.map else {
            return true;
        };
        self.grafted.get(&target.num) == Some(&(map, num))
    }

    /// `value` with each reference in it naming what `graft` made of the
    /// object, and each name one of this document's.
    fn renumbered(&self, graft: &Graft<'_>, value: &Object, depth: u32) -> Object {
        // No value a file states nests so deep (the parser's own cap).
        if depth > limits::MAX_NEST_DEPTH {
            return Object::Null;
        }
        match value {
            Object::Ref(r) => self.became(graft, *r).map_or(Object::Null, Object::Ref),
            Object::Array(items) => Object::Array(
                items
                    .iter()
                    .map(|item| self.renumbered(graft, item, depth + 1))
                    .collect(),
            ),
            Object::Dict(dict) => Object::Dict(self.renumbered_dict(graft, dict, depth + 1)),
            Object::Name(name) => Object::Name(match graft.from {
                From::Document(source) => self.named(source, *name),
                From::Editor => *name,
            }),
            other => other.clone(),
        }
    }

    fn renumbered_dict(&self, graft: &Graft<'_>, dict: &Dict, depth: u32) -> Dict {
        let mut out = Dict::with_capacity(dict.len());
        for (key, value) in graft.entries(dict) {
            let key = match graft.from {
                From::Document(source) => self.named(source, *key),
                From::Editor => *key,
            };
            out.insert(key, self.renumbered(graft, value, depth));
        }
        out
    }

    /// `name`, one of `source`'s, in this document's table.
    ///
    /// Names are interned per document, so the *bytes* travel and the number
    /// is found again: copying the number would name whatever this document
    /// happens to have at that index.
    fn named(&self, source: &CosDocument, name: Name) -> Name {
        if self.is_own(source) {
            return name;
        }
        self.intern(&source.name_bytes(name).unwrap_or_default())
    }
}

/// Every reference in what `graft` copies of `value`, in the order they are
/// written.
fn references(graft: &Graft<'_>, value: &Object) -> Vec<ObjRef> {
    fn within(graft: &Graft<'_>, value: &Object, out: &mut Vec<ObjRef>, depth: u32) {
        if depth > limits::MAX_NEST_DEPTH {
            return;
        }
        match value {
            Object::Ref(r) => out.push(*r),
            Object::Array(items) => {
                for item in items {
                    within(graft, item, out, depth + 1);
                }
            }
            other => {
                for (_, value) in other.as_dict().into_iter().flat_map(|d| graft.entries(d)) {
                    within(graft, value, out, depth + 1);
                }
            }
        }
    }
    let mut out = Vec::new();
    within(graft, value, &mut out, 0);
    out
}
