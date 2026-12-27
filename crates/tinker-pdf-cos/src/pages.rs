//! The page tree (7.7.3).
//!
//! One walk builds the index: page references in document order, each with its
//! inherited attributes already resolved. Doing it once means the geometry of
//! a thousand-page document costs one traversal, and a page's `/Resources`
//! never has to be chased up the tree again at render time. A resource
//! dictionary is held once for all the pages that read it.
//!
//! What a node states, its list of kids too, is read in its dictionary or
//! behind a reference, as any value may be written (7.3.10).

use crate::doc::CosDocument;
use crate::kids::Walked;
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};
use crate::resolve::{array_at, first_numbers, integer, integer_at, Resolve};
use crate::store::MutexExt;
use crate::warn::WarningKind;
use crate::work::{Counter, Work};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

/// A rectangle in PDF units, normalized so the corners are ordered.
///
/// How much of a picture is on the page that it hangs over the edge of:
///
/// ```
/// use tinker_pdf_cos::Rect;
///
/// let page = Rect { x0: 0.0, y0: 0.0, x1: 200.0, y1: 100.0 };
/// let picture = Rect { x0: 150.0, y0: 20.0, x1: 250.0, y1: 80.0 };
/// let shown = picture.intersect(&page).ok_or("it is off the page")?;
/// assert_eq!((shown.width(), shown.height()), (50.0, 60.0));
///
/// let beyond = Rect { x0: 300.0, x1: 400.0, ..picture };
/// assert_eq!(beyond.intersect(&page), None);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    /// Left edge.
    pub x0: f64,
    /// Bottom edge.
    pub y0: f64,
    /// Right edge.
    pub x1: f64,
    /// Top edge.
    pub y1: f64,
}

impl Rect {
    /// US Letter, the fallback when `/MediaBox` is absent or unusable.
    ///
    /// 7.7.3.3 makes `/MediaBox` required, so reaching this means the document
    /// is malformed; every surviving reader guesses rather than refuses.
    ///
    /// A page whose box has got lost:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{pages, CosDocument, DocumentBuilder, DocumentEditor, Rect};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// editor.remove_entry("/Root/Pages/Kids/0/MediaBox")?;
    /// let doc = editor.view()?;
    /// let page = pages::at(&doc, 0).ok_or("no page")?;
    /// assert_eq!(page.media_box, Rect::US_LETTER);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub const US_LETTER: Rect = Rect {
        x0: 0.0,
        y0: 0.0,
        x1: 612.0,
        y1: 792.0,
    };

    /// Builds a rectangle from a `/MediaBox`-style array, ordering the corners.
    ///
    /// Any two opposite corners make one, whichever comes first (7.9.5), and there may be
    /// nothing in it:
    ///
    /// ```
    /// # use tinker_pdf_cos::{Object, Rect};
    /// let rect = Rect::from_array(&[200, 100, 0, 0].map(Object::Int)).ok_or("no rectangle")?;
    /// assert_eq!(rect, Rect { x0: 0.0, y0: 0.0, x1: 200.0, y1: 100.0 });
    /// assert!(!rect.is_empty() && rect.is_finite());
    ///
    /// let line = Rect::from_array(&[20, 50, 180, 50].map(Object::Int)).ok_or("no rectangle")?;
    /// assert!(line.is_empty());
    /// assert_eq!(Rect::from_array(&[Object::Int(20)]), None);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn from_array(values: &[Object]) -> Option<Rect> {
        let n = |i: usize| values.get(i).and_then(Object::as_number);
        Rect::between([n(0)?, n(1)?, n(2)?, n(3)?])
    }

    /// The rectangle `dict` has under `key`: [`Rect::of`] what is there.
    ///
    /// Where the first annotation of a page is, whose sides are an object of their own:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     CosDocument, DocumentBuilder, DocumentEditor, Object, Rect, Target,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |page| {
    /// #     page.link(20.0, 20.0, 80.0, 40.0, &Target::Uri("https://example.org/".into()));
    /// # });
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// # let sides = editor.object_at("/Root/Pages/Kids/0/Annots/0/Rect")?;
    /// # let r = editor.allocate();
    /// # editor.put(r, sides);
    /// # editor.set_entry("/Root/Pages/Kids/0/Annots/0/Rect", Object::Ref(r))?;
    /// let link = editor.object_at("/Root/Pages/Kids/0/Annots/0")?;
    /// let link = link.as_dict().ok_or("no annotation")?;
    /// let key = editor.intern(b"Rect");
    /// let rect = Rect::read(&editor, link, key).ok_or("no rectangle")?;
    /// assert_eq!((rect.x0, rect.y0), (20.0, 20.0));
    ///
    /// let value = link.get(key).ok_or("no rectangle")?;
    /// assert!(value.as_objref().is_some() && Rect::of(&editor, value) == Some(rect));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn read<R: Resolve + ?Sized>(doc: &R, dict: &Dict, key: Name) -> Option<Rect> {
        Rect::of(doc, dict.get(key)?)
    }

    /// The rectangle `value` is (7.9.5), wherever that is: the array may be an object of
    /// its own, and so may each of its numbers (7.3.10). It is the [`first_numbers`] of it
    /// that make it, four, and there is none where one of them is not there.
    #[must_use]
    pub fn of<R: Resolve + ?Sized>(doc: &R, value: &Object) -> Option<Rect> {
        Rect::between(first_numbers(doc, value)?)
    }

    /// The rectangle with these for two opposite corners, where they are finite.
    pub(crate) fn between([a, b, c, d]: [f64; 4]) -> Option<Rect> {
        if ![a, b, c, d].iter().all(|v| v.is_finite()) {
            return None;
        }
        Some(Rect {
            x0: a.min(c),
            y0: b.min(d),
            x1: a.max(c),
            y1: b.max(d),
        })
    }

    /// Width in PDF units.
    #[must_use]
    pub fn width(&self) -> f64 {
        self.x1 - self.x0
    }

    /// Height in PDF units.
    #[must_use]
    pub fn height(&self) -> f64 {
        self.y1 - self.y0
    }

    /// Whether the rectangle encloses any area.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.width() <= 0.0 || self.height() <= 0.0
    }

    /// Whether every edge is a real number.
    ///
    /// A rectangle read from a file can hold an infinity or a NaN, and any of
    /// those written back into a content stream produces bytes no reader can
    /// lex — `NaN` is not a number to a PDF parser, it is a syntax error that
    /// throws away the rest of the stream.
    #[must_use]
    pub fn is_finite(&self) -> bool {
        self.x0.is_finite() && self.y0.is_finite() && self.x1.is_finite() && self.y1.is_finite()
    }

    /// The overlap of two rectangles, or `None` when they do not meet.
    #[must_use]
    pub fn intersect(&self, other: &Rect) -> Option<Rect> {
        let r = Rect {
            x0: self.x0.max(other.x0),
            y0: self.y0.max(other.y0),
            x1: self.x1.min(other.x1),
            y1: self.y1.min(other.y1),
        };
        (!r.is_empty()).then_some(r)
    }
}

/// One of the five page boundaries of 14.11.2, by the key a page dictionary
/// stores it under (7.7.3.3 Table 30).
///
/// The same five names are what a viewer preference's `/ViewArea`,
/// `/ViewClip`, `/PrintArea` and `/PrintClip` hold (12.2 Table 147), which is
/// why one type serves both.
///
/// A page to be cut three units inside its edge, and how large each of its boxes is then:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{pages, CosDocument, DocumentBuilder, DocumentEditor};
/// use tinker_pdf_cos::PageBoundary;
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(206.0, 106.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// let trim = PageBoundary::from_key(b"TrimBox").ok_or("no such box")?;
/// editor.set_page_boundary(0, trim, 3.0, 3.0, 203.0, 103.0);
/// let doc = editor.view()?;
/// let page = pages::at(&doc, 0).ok_or("no page")?;
/// let widths = PageBoundary::ALL.map(|boundary| page.boundary(boundary).width());
/// assert_eq!(widths, [206.0, 206.0, 206.0, 200.0, 206.0]);
/// assert_eq!(trim.key(), b"TrimBox");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PageBoundary {
    /// `/MediaBox`: the physical medium.
    MediaBox,
    /// `/CropBox`: what a viewer shows and prints.
    CropBox,
    /// `/BleedBox`: where content is clipped in a production environment.
    BleedBox,
    /// `/TrimBox`: the finished page after trimming.
    TrimBox,
    /// `/ArtBox`: the page's meaningful content, as its creator intended.
    ArtBox,
}

impl PageBoundary {
    /// Every boundary, outermost first.
    pub const ALL: [PageBoundary; 5] = [
        PageBoundary::MediaBox,
        PageBoundary::CropBox,
        PageBoundary::BleedBox,
        PageBoundary::TrimBox,
        PageBoundary::ArtBox,
    ];

    /// The key the boundary is stored under, and the name a viewer preference
    /// spells it with.
    #[must_use]
    pub fn key(self) -> &'static [u8] {
        match self {
            PageBoundary::MediaBox => b"MediaBox",
            PageBoundary::CropBox => b"CropBox",
            PageBoundary::BleedBox => b"BleedBox",
            PageBoundary::TrimBox => b"TrimBox",
            PageBoundary::ArtBox => b"ArtBox",
        }
    }

    /// The boundary a key names, or `None` for any other name.
    #[must_use]
    pub fn from_key(bytes: &[u8]) -> Option<PageBoundary> {
        PageBoundary::ALL
            .into_iter()
            .find(|boundary| boundary.key() == bytes)
    }
}

/// One page, with its inherited attributes resolved.
#[derive(Clone, Debug)]
pub struct Page {
    /// The page's own indirect reference.
    pub reference: ObjRef,
    /// Zero-based position in the document.
    pub index: u32,
    /// `/MediaBox`, inherited if the page does not carry one.
    pub media_box: Rect,
    /// `/CropBox` clipped to `/MediaBox`; equal to it when absent (7.7.3.3).
    pub crop_box: Rect,
    /// `/BleedBox` (14.11.2): the page's own, clipped to the media box, and
    /// the crop box when it has none.
    ///
    /// **Not inherited.** 7.7.3.3 Table 30 marks four page attributes
    /// inheritable — `/Resources`, `/MediaBox`, `/CropBox`, `/Rotate` — and
    /// the bleed, trim and art boxes are not among them, so a value on a
    /// `/Pages` node describes no page. Table 30 defaults each to the crop
    /// box, and 14.11.2.1 reduces each to its intersection with the media
    /// box; one that misses the media box altogether reads as the crop box,
    /// the way a crop box that misses it reads as the media box.
    pub bleed_box: Rect,
    /// `/TrimBox` (14.11.2), under the same rules as [`Page::bleed_box`].
    pub trim_box: Rect,
    /// `/ArtBox` (14.11.2), under the same rules as [`Page::bleed_box`].
    pub art_box: Rect,
    /// `/Rotate` normalized to 0, 90, 180 or 270.
    pub rotation: u16,
    /// `/UserUnit` (Table 30): how many points, seventy-seconds of an inch,
    /// one unit of the page's default user space is. The page's own, finite
    /// and above zero, and 1 where it states none or anything else.
    ///
    /// **Not inherited**, as the production boxes are not: Table 30 marks it
    /// neither inheritable nor clipped to anything. The boxes above are in
    /// default user space, as the page's content and annotations are, so each
    /// is this many times as large on paper ([`Page::size`]).
    pub user_unit: f64,
    /// `/Resources`, inherited and already resolved.
    ///
    /// The dictionary itself rather than a reference to it, because 7.7.3.3
    /// allows it to be written inline and plenty of producers do — including
    /// this crate's own builder. Holding a reference here silently lost every
    /// direct one, which cost a page all of its fonts.
    ///
    /// Shared: any number of pages may read one dictionary, by inheriting it or
    /// by naming it, and one page may stand in the tree any number of times, so
    /// a walk holds what it reads once.
    pub resources: Option<Arc<Dict>>,
}

impl Page {
    /// One of the five boundaries, as this page resolves it.
    #[must_use]
    pub fn boundary(&self, boundary: PageBoundary) -> Rect {
        match boundary {
            PageBoundary::MediaBox => self.media_box,
            PageBoundary::CropBox => self.crop_box,
            PageBoundary::BleedBox => self.bleed_box,
            PageBoundary::TrimBox => self.trim_box,
            PageBoundary::ArtBox => self.art_box,
        }
    }

    /// How wide and how high the crop box is after rotation, in the units of
    /// the page's default user space, which its content is placed in.
    /// [`Page::size`] is the same in points.
    #[must_use]
    pub fn display_size(&self) -> (f64, f64) {
        let (w, h) = (self.crop_box.width(), self.crop_box.height());
        if self.rotation == 90 || self.rotation == 270 {
            (h, w)
        } else {
            (w, h)
        }
    }

    /// The page's size after rotation in points, which is what a viewer lays
    /// out: [`Page::display_size`] by the page's [`Page::user_unit`].
    #[must_use]
    pub fn size(&self) -> (f64, f64) {
        let (w, h) = self.display_size();
        (w * self.user_unit, h * self.user_unit)
    }
}

/// Attributes that descend the tree (7.7.3.4), and four that do not.
#[derive(Clone, Debug, Default)]
struct Inherited {
    media_box: Option<Rect>,
    crop_box: Option<Rect>,
    rotation: Option<i64>,
    resources: Option<Arc<Dict>>,
    /// `/BleedBox`, `/TrimBox` and `/ArtBox` **of the last node extended
    /// over, alone**: `extend` replaces them rather than falling back to the
    /// parent's, so what reaches a leaf is the leaf's own (Table 30 does not
    /// make them inheritable).
    own_boxes: [Option<Rect>; 3],
    /// `/UserUnit` of the last node extended over, alone, for the same reason.
    own_unit: Option<f64>,
}

/// The resource dictionaries that one walk of the tree has read, each held once
/// by the object it is, or by the node it is written in.
///
/// A file states a dictionary once and may have any number of pages read it, so
/// one copy for each of them would take what the file's size says nothing of.
#[derive(Debug, Default)]
struct Shared {
    /// What each object that a node names as its resources reads as.
    named: HashMap<ObjRef, Option<Arc<Dict>>>,
    /// Those written in a node, by the node.
    written: HashMap<ObjRef, Arc<Dict>>,
}

impl Shared {
    /// The `/Resources` of `dict`, which is the node `node`: read through its
    /// reference when it is one, and as it stands when it is written inline.
    fn of(&mut self, doc: &CosDocument, node: ObjRef, dict: &Dict) -> Option<Arc<Dict>> {
        let value = dict.get(Name::RESOURCES)?;
        if let Object::Dict(own) = value {
            let written = self.written.entry(node);
            return Some(Arc::clone(written.or_insert_with(|| Arc::new(own.clone()))));
        }
        let mut at = value.as_objref()?;
        for _ in 0..doc.limits().objects.max_resolve_depth {
            if let Some(known) = self.named.get(&at) {
                return known.clone();
            }
            let object = doc.get(at).ok()?;
            match object.as_objref() {
                Some(further) => at = further,
                None => {
                    let read = object.as_dict().map(|dict| Arc::new(dict.clone()));
                    self.named.insert(at, read.clone());
                    return read;
                }
            }
        }
        // The document says what it says of any chain without an end.
        doc.resolve(value);
        None
    }
}

/// The `/UserUnit` that `page`, a page's dictionary, states (Table 30): how many
/// seventy-seconds of an inch a unit of its default user space is. `None` where it states
/// none, or none that is a finite number above zero. It is the page's own: Table 30 has no
/// node above it hand one down.
pub fn user_unit(doc: &CosDocument, page: &Dict) -> Option<f64> {
    // Looked up and not interned: a page that states one had its key interned as it was
    // read, and the names of every other document keep the numbers they have without the
    // question.
    let key = doc.names_table().lookup(b"UserUnit")?;
    let unit = doc.resolve_key(page, key).as_number()?;
    (unit.is_finite() && unit > 0.0).then_some(unit)
}

impl Inherited {
    /// Overlays whatever `dict`, the node `node`, defines onto what it inherited, wherever
    /// that is: each of these, and each corner of a box, may be an object of its own
    /// (7.3.10).
    fn extend(
        self,
        node: ObjRef,
        dict: &Dict,
        doc: &CosDocument,
        shared: &mut Shared,
    ) -> Inherited {
        let rect = |key: Name| Rect::read(doc, dict, key);
        let resources = shared.of(doc, node, dict).or(self.resources);

        Inherited {
            media_box: rect(Name::MEDIA_BOX).or(self.media_box),
            crop_box: rect(doc.crop_box_name()).or(self.crop_box),
            rotation: integer_at(doc, dict, doc.rotate_name()).or(self.rotation),
            resources,
            own_boxes: [
                PageBoundary::BleedBox,
                PageBoundary::TrimBox,
                PageBoundary::ArtBox,
            ]
            .map(|boundary| rect(doc.intern(boundary.key()))),
            own_unit: user_unit(doc, dict),
        }
    }
}

/// The four attributes a page inherits (7.7.3.4), each as one node states it
/// and in the order [`inheritable_keys`] gives their keys; `None` where the
/// node states none that reads.
pub(crate) type Stated = [Option<Object>; 4];

/// The keys of [`Stated`]: `/Resources`, `/MediaBox`, `/CropBox`, `/Rotate`.
pub(crate) fn inheritable_keys(doc: &CosDocument) -> [Name; 4] {
    [
        Name::RESOURCES,
        Name::MEDIA_BOX,
        doc.crop_box_name(),
        doc.rotate_name(),
    ]
}

/// What `dict`, a page or a node above one, states of the attributes a page
/// inherits, each as it is written there: those [`Inherited::extend`] would
/// take from it, and `None` for one it would pass over for the parent's.
pub(crate) fn stated<R: Resolve + ?Sized>(view: &R, dict: &Dict) -> Stated {
    let [resources, media_box, crop_box, rotate] = inheritable_keys(view.document());
    let entry = |key: Name, reads: &dyn Fn(&Object) -> bool| {
        let value = dict.get(key)?;
        reads(value).then(|| value.clone())
    };
    let boxed = |value: &Object| Rect::of(view, value).is_some();
    let dictionary = |value: &Object| match value {
        Object::Ref(_) => view.resolve(value).as_dict().is_some(),
        own => own.as_dict().is_some(),
    };
    [
        entry(resources, &dictionary),
        entry(media_box, &boxed),
        entry(crop_box, &boxed),
        entry(rotate, &|value| integer(view, value).is_some()),
    ]
}

/// What each page of `view`'s tree takes from the nodes between it and the
/// tree's root, by the page's number: what a page moved to stand under the
/// root alone has to state itself to read as it did.
///
/// Every page the tree reaches is here, at the first place it stands, one that
/// takes nothing from such a node with nothing stated.
pub(crate) fn from_inner_nodes<R: Resolve + ?Sized>(
    view: &R,
    work: Option<&Work>,
) -> HashMap<u32, Stated> {
    let mut out: HashMap<u32, Stated> = HashMap::new();
    walk_view(
        view,
        Stated::default(),
        work,
        &|_, node, depth, above| match depth {
            // The root goes on standing over its pages.
            0 => Stated::default(),
            // The nearest that states an attribute is the one a page reads.
            _ => {
                let mut nearest = stated(view, node);
                for (own, above) in nearest.iter_mut().zip(above) {
                    if own.is_none() {
                        own.clone_from(above);
                    }
                }
                nearest
            }
        },
        &mut |reference, page, above| {
            out.entry(reference.num).or_insert_with(|| {
                let mut taken = above.clone();
                for (taken, own) in taken.iter_mut().zip(stated(view, page)) {
                    if own.is_some() {
                        *taken = None;
                    }
                }
                taken
            });
        },
    );
    out
}

/// The node of `view`'s tree that each page takes each attribute it inherits
/// from, by the page's number and in the order of [`inheritable_keys`]: the
/// nearest above the page that states the attribute, whether or not the page
/// states its own.
///
/// Every page the tree reaches is here, as it stands at the first place it has.
pub(crate) fn nodes_handing<R: Resolve + ?Sized>(
    view: &R,
    work: Option<&Work>,
) -> HashMap<u32, [Option<ObjRef>; 4]> {
    let mut out = HashMap::new();
    walk_view(
        view,
        [None; 4],
        work,
        &|reference, node, _, above| {
            let mut nearest = stated(view, node).map(|own| own.map(|_| reference));
            for (own, above) in nearest.iter_mut().zip(above) {
                *own = own.or(*above);
            }
            nearest
        },
        &mut |page, _, above| {
            out.entry(page.num).or_insert(*above);
        },
    );
    out
}

/// Every page `view`'s tree reaches, in document order: the references of
/// what [`collect`] finds, for a view that is not a document.
pub(crate) fn references_of<R: Resolve + ?Sized>(view: &R, work: Option<&Work>) -> Vec<ObjRef> {
    let mut out = Vec::new();
    walk_view(
        view,
        (),
        work,
        &|_, _, _, ()| (),
        &mut |reference, _, ()| {
            out.push(reference);
        },
    );
    out
}

/// Walks `view`'s page tree as [`collect`] walks a document's, in its order
/// and as far as it goes ([`Walked`]), counted as one walk
/// ([`Counter::PageWalks`]) of the nodes it reads: `below` says what a node, its
/// object and its depth given, hands its kids of what it was handed, `carried`
/// at the root, and `leaf` is given each page with what the node above it hands
/// down.
///
/// It warns of nothing: the document's own walk has said what there is to say
/// of a tree the view did not change.
fn walk_view<R: Resolve + ?Sized, T>(
    view: &R,
    carried: T,
    work: Option<&Work>,
    below: &dyn Fn(ObjRef, &Dict, u32, &T) -> T,
    leaf: &mut dyn FnMut(ObjRef, &Dict, &T),
) {
    struct Walk<'w, R: Resolve + ?Sized, T> {
        view: &'w R,
        work: Option<&'w Work>,
        below: &'w dyn Fn(ObjRef, &Dict, u32, &T) -> T,
        leaf: &'w mut dyn FnMut(ObjRef, &Dict, &T),
        walked: Walked,
        pages: usize,
    }
    impl<R: Resolve + ?Sized, T> Walk<'_, R, T> {
        fn node(&mut self, node: ObjRef, depth: u32, carried: &T) {
            let limits = self.view.document().limits();
            if depth > limits.objects.max_nest_depth
                || self.pages >= limits.model.max_pages
                || !self.walked.enter(node)
            {
                return;
            }
            tally(self.work, Counter::PageNodesVisited);
            let object = self.view.get(node).ok();
            if let Some(dict) = object.as_deref().and_then(Object::as_dict) {
                let mut held = None;
                match array_at(self.view, dict, Name::KIDS, &mut held) {
                    Some((list, kids)) if !self.walked.follow(list.unwrap_or(node), kids.len()) => {
                    }
                    Some((_, kids)) => {
                        let carried = (self.below)(node, dict, depth, carried);
                        for kid in kids.iter().filter_map(Object::as_objref) {
                            self.node(kid, depth + 1, &carried);
                        }
                    }
                    None => {
                        self.pages += 1;
                        (self.leaf)(node, dict, carried);
                    }
                }
            }
            self.walked.leave(node);
        }
    }

    let Some(tree) = view.catalog().and_then(|root| root.get_ref(Name::PAGES)) else {
        return;
    };
    tally(work, Counter::PageWalks);
    Walk {
        view,
        work,
        below,
        leaf,
        walked: Walked::of(view.document()),
        pages: 0,
    }
    .node(tree, 0, &carried);
}

/// Every page one walk found, kept on the document (P-01's index): the pages
/// in document order as [`collect`] returns them, and each page's position by
/// its reference.
#[derive(Debug)]
pub(crate) struct PageIndex {
    pages: Vec<Page>,
    positions: HashMap<ObjRef, u32>,
    /// Whether the walk that found them left out some of the tree.
    is_cut: bool,
}

impl PageIndex {
    /// The index of `pages`, a walk's list in document order, and whether the walk
    /// left out some of the tree.
    fn new((pages, is_cut): (Vec<Page>, bool)) -> PageIndex {
        let mut positions = HashMap::with_capacity(pages.len());
        for page in &pages {
            positions.entry(page.reference).or_insert(page.index);
        }
        PageIndex {
            pages,
            positions,
            is_cut,
        }
    }

    /// The pages, in document order.
    pub(crate) fn pages(&self) -> &[Page] {
        &self.pages
    }

    /// The position of the page whose object is `reference`: its first, for a
    /// page a shared subtree holds twice, as a search of [`PageIndex::pages`]
    /// from the front finds.
    pub(crate) fn position(&self, reference: ObjRef) -> Option<u32> {
        self.positions.get(&reference).copied()
    }
}

/// The index's place on a document: the index once [`count`] has built it.
#[derive(Debug, Default)]
pub(crate) struct IndexSlot {
    index: Option<Arc<PageIndex>>,
}

/// The document's page index, when it has been built.
fn indexed(doc: &CosDocument) -> Option<Arc<PageIndex>> {
    doc.page_index().lock_safe().index.clone()
}

/// Builds the document's page index with one walk, counted, which raises the
/// walk's warnings this once — and `/Count`'s, where the root's disagrees with
/// what the walk found.
///
/// A walk during which a load missed read part of the tree as null, as a miss
/// reads, and a miss never publishes: its pages are this call's answer, kept
/// nowhere and warned about not at all, so the next call walks again once the
/// host has supplied the bytes.
fn build(doc: &CosDocument, work: Option<&Work>) -> Arc<PageIndex> {
    let read = doc.misses().from_now();
    let pages = collect_walked(doc, Limit::all(doc), work);
    let claimed = doc
        .catalog()
        .and_then(|root| root.get_ref(Name::PAGES))
        .and_then(|tree| doc.get(tree).ok())
        .and_then(|node| integer_at(doc, node.as_dict()?, Name::COUNT));
    let index = Arc::new(PageIndex::new(pages));
    if !read.is_whole() {
        return index;
    }
    if claimed.is_some_and(|claimed| u64::try_from(claimed).ok() != Some(index.pages.len() as u64))
    {
        doc.warn(WarningKind::PageCountMismatch);
    }
    doc.page_index().lock_safe().index = Some(Arc::clone(&index));
    index
}

/// The document's page index, built by this call when nothing has, as
/// [`count`] builds it: what an editor reads its pages out of.
pub(crate) fn index_counted(doc: &CosDocument, work: Option<&Work>) -> Arc<PageIndex> {
    match indexed(doc) {
        Some(index) => index,
        None => build(doc, work),
    }
}

/// The document's page index when a count has built it, and otherwise an
/// index of one walk made for this caller and not kept: what a reader that
/// needs every page's position reads, without building the index itself.
pub(crate) fn index_or_walked(doc: &CosDocument) -> Arc<PageIndex> {
    indexed(doc)
        .unwrap_or_else(|| Arc::new(PageIndex::new(collect_walked(doc, Limit::all(doc), None))))
}

/// The reference of page `at` out of the document's page index, which this
/// builds when nothing has, counted as one entry copied; `None` past the last
/// page.
pub(crate) fn reference_counted(doc: &CosDocument, at: u32, work: Option<&Work>) -> Option<ObjRef> {
    let reference = index_counted(doc, work).pages.get(at as usize)?.reference;
    tally(work, Counter::PageEntriesCopied);
    Some(reference)
}

/// Every page's reference, in order, out of the document's page index, which
/// this builds when nothing has: for a caller that wants no more of the pages.
#[must_use]
pub fn references(doc: &CosDocument) -> Vec<ObjRef> {
    references_counted(doc, None)
}

/// Every page's reference out of the document's page index, which this
/// builds when nothing has, each counted as an entry copied.
pub(crate) fn references_counted(doc: &CosDocument, work: Option<&Work>) -> Vec<ObjRef> {
    let index = index_counted(doc, work);
    tally_entries(work, index.pages.len());
    index.pages.iter().map(|page| page.reference).collect()
}

/// Page `index` out of the document's index, counted as one entry copied;
/// `None` past the last page.
fn copied(index: &PageIndex, at: u32, work: Option<&Work>) -> Option<Page> {
    let page = index.pages.get(at as usize).cloned()?;
    tally(work, Counter::PageEntriesCopied);
    Some(page)
}

/// Every page in document order.
///
/// A cyclic or absurdly deep `/Kids` graph is truncated with a warning rather
/// than followed: a node under itself is not entered, the depth cap ends a very
/// deep legitimate tree too, and nodes that several others list are followed
/// again up to a bound ([`crate::limits::MAX_KIDS_FOLLOWED_AGAIN`]).
#[must_use]
pub fn collect(doc: &CosDocument) -> Vec<Page> {
    collect_upto(doc, usize::MAX)
}

/// [`collect`], counting into `work` when the operation is counting.
#[must_use]
pub fn collect_counted(doc: &CosDocument, work: Option<&Work>) -> Vec<Page> {
    collect_upto_counted(doc, usize::MAX, work)
}

/// Adds one step of `counter` to `work`, when the operation is counting.
fn tally(work: Option<&Work>, counter: Counter) {
    if let Some(work) = work {
        work.add(counter, 1);
    }
}

/// The first `limit` pages in document order.
///
/// The same walk, stopped early: same order, same cycle guard, same inherited
/// attributes, and the same `index` on every page it yields. A caller that
/// wants page one does not need the rest of the tree -- and on a streamed
/// document opened through Annex F's head-only path, the rest of the tree is
/// the rest of the file, so walking it would spend the whole file to answer a
/// question about the first page.
///
/// Stopping early is not truncation and does not warn as if it were: a
/// document whose tree is cyclic or deeper than the cap still says so, and a
/// document that simply has more pages than the caller asked for does not.
#[must_use]
pub fn collect_upto(doc: &CosDocument, limit: usize) -> Vec<Page> {
    collect_upto_counted(doc, limit, None)
}

/// [`collect_upto`], counting into `work` when the operation is counting: one
/// walk of the page tree ([`Counter::PageWalks`]), and each node of it the
/// walk reads ([`Counter::PageNodesVisited`]) — a node it stops before, having
/// gathered `limit` pages, is not read and not counted.
///
/// Read out of the document's page index once it is built, each page counted
/// as an entry copied ([`Counter::PageEntriesCopied`]); a whole-tree read does
/// not build the index itself.
#[must_use]
pub fn collect_upto_counted(doc: &CosDocument, limit: usize, work: Option<&Work>) -> Vec<Page> {
    if let Some(index) = indexed(doc) {
        let pages: Vec<Page> = index.pages.iter().take(limit).cloned().collect();
        tally_entries(work, pages.len());
        return pages;
    }
    collect_walked(doc, Limit::of(doc, limit), work).0
}

/// Every page of a document as [`collect_counted`] has them, and whether that is
/// not all the file states: a tree of more pages than [`crate::limits::MAX_PAGES`], or of
/// more ways to them than a walk follows.
///
/// Plumbing, for a verdict on the whole of a document.
#[doc(hidden)]
#[must_use]
pub fn collect_and_cut(doc: &CosDocument, work: Option<&Work>) -> (Vec<Page>, bool) {
    match indexed(doc) {
        Some(index) => {
            tally_entries(work, index.pages.len());
            (index.pages.clone(), index.is_cut)
        }
        None => collect_walked(doc, Limit::all(doc), work),
    }
}

/// How many pages a walk of the tree goes for.
#[derive(Clone, Copy)]
struct Limit {
    pages: usize,
    /// Whether that is as many as are read of a document, so that what there is
    /// past them is left out, and not only as many as the caller wants.
    is_a_cap: bool,
}

impl Limit {
    /// `pages`, and no more than are read of `doc`, [`crate::limits::MAX_PAGES`] where nobody
    /// set them.
    fn of(doc: &CosDocument, pages: usize) -> Limit {
        let most = doc.limits().model.max_pages;
        Limit {
            pages: pages.min(most),
            is_a_cap: pages >= most,
        }
    }

    /// As many as are read of `doc`.
    fn all(doc: &CosDocument) -> Limit {
        Limit::of(doc, usize::MAX)
    }
}

/// Counts `n` entries copied out of the index.
fn tally_entries(work: Option<&Work>, n: usize) {
    if let Some(work) = work {
        work.add(Counter::PageEntriesCopied, n as u64);
    }
}

/// [`collect_upto_counted`]'s walk, which the index is built by, and whether it
/// left out some of the tree. One that missed some of the tree says nothing of
/// it: the next one meets what this one met.
fn collect_walked(doc: &CosDocument, limit: Limit, work: Option<&Work>) -> (Vec<Page>, bool) {
    let read = doc.misses().from_now();
    let mut pages = Vec::new();
    let mut walked = Walked::of(doc);
    if limit.pages == 0 && !limit.is_a_cap {
        return (pages, false);
    }
    tally(work, Counter::PageWalks);

    let Some(root) = doc.catalog() else {
        return (pages, false);
    };
    let Some(tree) = root.get_ref(Name::PAGES) else {
        return (pages, false);
    };

    walk(
        doc,
        tree,
        Inherited::default(),
        0,
        limit,
        &mut walked,
        &mut Shared::default(),
        &mut pages,
        work,
    );
    if read.is_whole() {
        for node in walked.rounds() {
            doc.warn_object(*node, WarningKind::PageTreeCycle);
        }
        if walked.is_cut() {
            doc.warn(WarningKind::PageTreeTruncated);
        }
    }
    (pages, walked.is_cut())
}

#[allow(clippy::too_many_arguments)]
fn walk(
    doc: &CosDocument,
    node: ObjRef,
    inherited: Inherited,
    depth: u32,
    limit: Limit,
    walked: &mut Walked,
    shared: &mut Shared,
    out: &mut Vec<Page>,
    work: Option<&Work>,
) {
    let is_full = out.len() >= limit.pages;
    if is_full && !limit.is_a_cap {
        // The caller has what it asked for. Not truncation, so not a warning.
        return;
    }
    if is_full || depth > doc.limits().objects.max_nest_depth {
        walked.cut();
        return;
    }
    if !walked.enter(node) {
        // 7.7.3.2: the tree is a tree. A node under itself is a cycle, and
        // following it duplicates pages forever.
        return;
    }

    // Read: one node, whatever it turns out to hold.
    tally(work, Counter::PageNodesVisited);
    let object = doc.get(node).ok();
    if let Some(dict) = object.as_deref().and_then(Object::as_dict) {
        let mut held = None;
        match array_at(doc, dict, Name::KIDS, &mut held) {
            // Followed for each node that lists it, within a bound.
            Some((list, kids)) if !walked.follow(list.unwrap_or(node), kids.len()) => {}
            Some((_, kids)) => {
                let inherited = inherited.extend(node, dict, doc, shared);
                for kid in kids.iter().filter_map(Object::as_objref) {
                    walk(
                        doc,
                        kid,
                        inherited.clone(),
                        depth + 1,
                        limit,
                        walked,
                        shared,
                        out,
                        work,
                    );
                }
            }
            // 7.7.3.3: a node without /Kids is a leaf, whatever its /Type
            // says — and plenty of files say nothing at all.
            None => {
                let inherited = inherited.extend(node, dict, doc, shared);
                out.push(leaf(node, out.len() as u32, inherited, doc));
            }
        }
    }
    walked.leave(node);
}

fn leaf(reference: ObjRef, index: u32, inherited: Inherited, doc: &CosDocument) -> Page {
    let media_box = match inherited.media_box {
        Some(r) if !r.is_empty() => r,
        _ => {
            doc.warn(WarningKind::MediaBoxMissing);
            Rect::US_LETTER
        }
    };

    // 7.7.3.3: /CropBox defaults to /MediaBox and is clipped to it. A crop box
    // that misses the page entirely is meaningless, so fall back.
    let crop_box = inherited
        .crop_box
        .and_then(|c| c.intersect(&media_box))
        .unwrap_or(media_box);

    // 14.11.2.1 and Table 30: each defaults to the crop box and is reduced to
    // its intersection with the media box.
    let [bleed_box, trim_box, art_box] = inherited.own_boxes.map(|own| {
        own.and_then(|r| r.intersect(&media_box))
            .unwrap_or(crop_box)
    });

    Page {
        reference,
        index,
        media_box,
        crop_box,
        bleed_box,
        trim_box,
        art_box,
        rotation: normalize_rotation(inherited.rotation.unwrap_or(0)),
        user_unit: inherited.own_unit.unwrap_or(1.0),
        resources: inherited.resources,
    }
}

/// 7.7.3.3: `/Rotate` is a multiple of 90, which files routinely violate.
///
/// Values are taken modulo 360 in the positive direction, so -90 is 270 and
/// 450 is 90; anything not a multiple of 90 rounds to the nearest one.
#[must_use]
pub fn normalize_rotation(degrees: i64) -> u16 {
    let wrapped = degrees.rem_euclid(360);
    let quarter = ((wrapped as f64) / 90.0).round() as i64 % 4;
    (quarter * 90) as u16
}

/// The number of pages: the length of the document's page index, which this
/// builds when nothing has yet.
///
/// `/Count` is a claim like any other; a document that lies about it gets
/// counted by the walk rather than believed, and says so once, when the
/// walk builds the index ([`WarningKind::PageCountMismatch`]). A count walks
/// the whole tree, so the index it builds costs nothing more, and every page
/// loop that starts by counting reads its pages out of it.
#[must_use]
pub fn count(doc: &CosDocument) -> u32 {
    count_counted(doc, None)
}

/// [`count`], counting into `work` when the operation is counting: the walk
/// that builds the index, or, once it is built, nothing.
#[must_use]
pub fn count_counted(doc: &CosDocument, work: Option<&Work>) -> u32 {
    index_counted(doc, work).pages.len() as u32
}

/// One page built from one object and the ancestors the head already holds,
/// or nothing.
///
/// The page is built by [`leaf`], the same function the tree walk uses, which
/// is only sound when the object is a leaf carrying its own `/MediaBox` and
/// `/Resources`. When it is not, this declines and the walk runs, because a
/// page laid out at US Letter because its ancestor was not fetched is the
/// wrong page rather than a cheaper one. Its `/Rotate` and `/CropBox` are
/// inherited as the walk inherits them (7.7.3.4), from every ancestor along
/// `/Parent` that is placed without the tail ([`ancestors_in_the_head`]).
fn page_alone(
    doc: &CosDocument,
    reference: ObjRef,
    index: u32,
    work: Option<&Work>,
) -> Option<Page> {
    tally(work, Counter::PageNodesVisited);
    let object = doc.get(reference).ok()?;
    // Not a dictionary at all is the common way for this to be the wrong
    // object: a run's leading object read a few bytes late is its content
    // stream, and a stream is not a page.
    let dict = object.as_dict()?;
    let shared = &mut Shared::default();
    let inherited = ancestors_in_the_head(doc, dict, work)
        .iter()
        .rev()
        .filter_map(|(node, ancestor)| Some((*node, ancestor.as_dict()?)))
        .fold(Inherited::default(), |inherited, (node, ancestor)| {
            inherited.extend(node, ancestor, doc, shared)
        })
        .extend(reference, dict, doc, shared);
    // One test rather than two, because two were each other's shadow: a page
    // with no `/MediaBox` key resolves to no media box, so whichever ran first
    // declined and removing either alone changed nothing a test could see.
    //
    // 7.7.3.4 lets both attributes come from an ancestor, and an ancestor is
    // exactly what neither route here fetched. `leaf` would default a missing
    // media box to US Letter with a warning, which would be this function
    // guessing rather than declining.
    if inherited.media_box.is_none_or(|r| r.is_empty()) || inherited.resources.is_none() {
        return None;
    }
    Some(leaf(reference, index, inherited, doc))
}

/// The ancestors of the page `dict`, nearest first, along `/Parent`, as far
/// as each is placed without the tail
/// ([`CosDocument::placed_without_the_tail`]).
///
/// Annex F lays a file out so that page one needs only the head, and a
/// layout is free to leave the page tree in the tail: an ancestor the head
/// does not place stops the climb rather than costing the tail, so a page
/// built here inherits what a reader holding the head can know, and a file
/// whose ancestors are all in the head, as this engine's own linearizer
/// writes them, reads its page as the tree walk does. A cycle or a chain
/// deeper than the walk's own limit stops it too.
fn ancestors_in_the_head(
    doc: &CosDocument,
    dict: &Dict,
    work: Option<&Work>,
) -> Vec<(ObjRef, Arc<Object>)> {
    let mut chain = Vec::new();
    let mut seen = HashSet::new();
    let mut parent = dict.get_ref(Name::PARENT);
    while let Some(reference) = parent {
        if chain.len() > doc.limits().objects.max_nest_depth as usize
            || !seen.insert(reference.num)
            || !doc.placed_without_the_tail(reference.num)
        {
            break;
        }
        tally(work, Counter::PageNodesVisited);
        let Ok(object) = doc.get(reference) else {
            break;
        };
        parent = object.as_dict().and_then(|node| node.get_ref(Name::PARENT));
        chain.push((reference, object));
    }
    chain
}

/// Page one of a linearized document, from `/O` (F.3.3, Table F.1).
///
/// Annex F names the first page's object number so a reader holding only the
/// head can reach it **without the page tree**. That is not a shortcut: a
/// linearized file is free to leave the page tree root in the tail and qpdf's
/// linearizer does, so a page-one render that insisted on walking the tree
/// would fetch the end of every such file to draw the front of it.
fn linearized_first_page(doc: &CosDocument, work: Option<&Work>) -> Option<Page> {
    page_alone(doc, ObjRef::new(doc.first_page_object()?, 0), 0, work)
}

/// Page `index` of a linearized document, from Annex F's page offset hint
/// table.
///
/// `/O` names the first page and nothing else, so every page after it needed
/// the main cross-reference table until the hint tables reached the open path.
/// Table F.4 item 2 is what replaces it: a page's location is the accumulated
/// lengths of the pages before it, and item 1 makes the page's own page object
/// the first object of its run.
///
/// Only the *range* comes from the tables. The page is built here only when
/// what the file's own object header names at the front of that range is a
/// leaf with its own `/MediaBox` and `/Resources`; anything else declines with
/// a typed warning naming what was found, and the tree walk runs. Hints
/// accelerate and never decide (`docs/design/streaming-open.md`).
///
/// A page that is not there for want of its bytes is no fault of the tables'.
fn hinted_page(doc: &CosDocument, index: u32, work: Option<&Work>) -> Option<Page> {
    let reference = doc.hinted_page_object(index)?;
    let read = doc.misses().from_now();
    let page = page_alone(doc, reference, index, work);
    if page.is_none() && read.is_whole() {
        doc.warn_object(reference, WarningKind::LinearizedPageHintRejected);
    }
    page
}

/// The image that the page `page` names as its thumbnail (12.3.4), which is an object of
/// its own as every stream is.
#[must_use]
pub fn thumbnail<R: Resolve + ?Sized>(view: &R, page: ObjRef) -> Option<ObjRef> {
    let page = view.get(page).ok()?;
    view.object_named(page.as_dict()?.get(view.document().intern(b"Thumb"))?)
}

/// Convenience: the page at `index`, if it exists.
#[must_use]
pub fn at(doc: &CosDocument, index: u32) -> Option<Page> {
    at_counted(doc, index, None)
}

/// [`at`], counting into `work` when the operation is counting: the objects a
/// linearized file's first-page entry or its hint tables read; or the `/Count`
/// descent, one walk of the nodes on the page's path and the kids before
/// them; or, where a count does not hold up, the walk that gathers
/// `index + 1` pages — which a page past the last one walks to its end.
#[must_use]
pub fn at_counted(doc: &CosDocument, index: u32, work: Option<&Work>) -> Option<Page> {
    if index == 0 {
        if let Some(page) = linearized_first_page(doc, work) {
            return Some(page);
        }
    } else if let Some(page) = hinted_page(doc, index, work) {
        return Some(page);
    }
    // The index, once a count has built it; a lookup never builds it, so one
    // lookup on its own stays within its root and depth x fan-out.
    if let Some(built) = indexed(doc) {
        return copied(&built, index, work);
    }
    let read = doc.misses().from_now();
    match descend(doc, index, work) {
        Descent::Found(page) => return Some(page),
        Descent::Absent => return None,
        // A kid whose bytes are not here counts none.
        Descent::Lied(node) if read.is_whole() => {
            doc.warn_object(node, WarningKind::PageCountMismatch);
        }
        Descent::Lied(_) | Descent::Past => {}
    }
    let wanted = (index as usize).checked_add(1)?;
    collect_upto_counted(doc, wanted, work)
        .into_iter()
        .nth(index as usize)
}

/// What the `/Count` descent found.
enum Descent {
    /// The page.
    Found(Page),
    /// No page: the index is at or past `limits::MAX_PAGES`, which the walk
    /// never reaches either.
    Absent,
    /// The page lies past the root's own `/Count`, or the tree has no root to
    /// count: the walk decides, and nothing lied.
    Past,
    /// A count on the path did not hold up at this node: the walk decides, and
    /// the node is named.
    Lied(ObjRef),
}

/// One node of the tree, read and counted as the walk reads and counts one:
/// `None` for a node that does not read as a dictionary, which holds no page.
fn read_node(doc: &CosDocument, node: ObjRef, work: Option<&Work>) -> Option<Arc<Object>> {
    tally(work, Counter::PageNodesVisited);
    let object = doc.get(node).ok()?;
    object.as_dict().is_some().then_some(object)
}

/// How many pages `dict`, a node of the tree, says are under it, where that is
/// a number there can be of them.
fn pages_under(doc: &CosDocument, dict: &Dict) -> Option<u64> {
    let count = integer_at(doc, dict, Name::COUNT)?;
    u64::try_from(count).ok()
}

/// Page `index` by 7.7.3.2's `/Count`, without the walk.
///
/// From the root, a node's kids are read in order, each once: a kid without
/// `/Kids` is a leaf and counts one, as the walk takes it whatever its `/Type`
/// says; a kid with `/Kids` counts its own `/Count`, and a reference there is
/// followed only where the kid states none, so the lists of the kids it passes
/// are not read; a kid that does not read counts none, as the walk finds no
/// page in it. Kids are passed while their counts sum to no more than the
/// index, and the descent enters the one that holds the page, carrying the
/// inherited attributes down the path exactly as the walk does. So one lookup
/// reads its root and at most fan-out kids at each level under it — and the
/// kids after the one it enters are never read, which is what keeps a page near
/// the front of a flat tree as cheap as the walk makes it.
///
/// What it checks, at each node on the path: a `/Count` that is a
/// non-negative integer and more than what is left of the index; kids whose
/// counts, up to and including the one it enters, stay within it; a leaf
/// reached with nothing left of the index; no node and no list of kids twice on
/// the path; and a path no deeper than `limits::MAX_NEST_DEPTH`. Any that fails
/// is [`Descent::Lied`], and the walk answers. What it cannot see is a lie in a
/// kid it passes: that kid's `/Count` is believed, as a reader that never
/// enters it must.
///
/// Counted as one walk of the tree, whose nodes are the ones it reads.
fn descend(doc: &CosDocument, index: u32, work: Option<&Work>) -> Descent {
    if index as usize >= doc.limits().model.max_pages {
        return Descent::Absent;
    }
    let Some(tree) = doc.catalog().and_then(|root| root.get_ref(Name::PAGES)) else {
        return Descent::Past;
    };
    tally(work, Counter::PageWalks);
    let Some(mut object) = read_node(doc, tree, work) else {
        return Descent::Past;
    };
    let mut node = tree;
    let mut left = u64::from(index);
    let mut inherited = Inherited::default();
    let mut shared = Shared::default();
    let mut path = HashSet::new();
    let mut depth = 0u32;
    loop {
        if depth > doc.limits().objects.max_nest_depth || !path.insert(node.num) {
            return Descent::Lied(node);
        }
        let Some(dict) = object.as_dict() else {
            return Descent::Lied(node);
        };
        inherited = inherited.extend(node, dict, doc, &mut shared);
        let mut held = None;
        let Some((list, kids)) = array_at(doc, dict, Name::KIDS, &mut held) else {
            // A leaf, which is the page when the index has run down to it.
            return match left {
                0 => Descent::Found(leaf(node, index, inherited, doc)),
                _ => Descent::Lied(node),
            };
        };
        // The kid entered from a list is under itself where the list is its own.
        let is_new = list.is_none_or(|list| path.insert(list.num));
        let Some(count) = pages_under(doc, dict).filter(|_| is_new) else {
            return Descent::Lied(node);
        };
        if left >= count {
            // Past the root's count, the walk decides what is there; past an
            // inner node's, its parent counted it wrong.
            return match depth {
                0 => Descent::Past,
                _ => Descent::Lied(node),
            };
        }
        let mut passed = 0u64;
        let mut entered = None;
        for kid in kids.iter().filter_map(Object::as_objref) {
            let read = read_node(doc, kid, work);
            let mut held = None;
            let holds = match read.as_deref().and_then(Object::as_dict) {
                None => 0,
                Some(dict) => match (dict.get(Name::KIDS), pages_under(doc, dict)) {
                    (Some(Object::Array(_) | Object::Ref(_)), Some(count)) => count,
                    _ if array_at(doc, dict, Name::KIDS, &mut held).is_some() => {
                        return Descent::Lied(kid);
                    }
                    _ => 1,
                },
            };
            let through = passed.saturating_add(holds);
            if through > count {
                return Descent::Lied(node);
            }
            if through > left {
                entered = read.map(|read| (kid, read));
                break;
            }
            passed = through;
        }
        // The kids ran out before the page: their counts fall short of the
        // node's own.
        let Some((kid, read)) = entered else {
            return Descent::Lied(node);
        };
        left -= passed;
        node = kid;
        object = read;
        depth += 1;
    }
}

/// The `/Contents` streams of a page, in order.
///
/// `/Contents` is one stream or an array of them, and the array's parts are
/// concatenated with whitespace between (7.7.3.3) — so a caller wanting the
/// content must join them, not pick one. Either may stand behind a reference
/// (7.3.10), so what the entry names decides which it is: a stream always
/// does, and producers write the array as an object of its own too.
#[must_use]
pub fn contents(doc: &CosDocument, page: &Page) -> Vec<ObjRef> {
    let Ok(object) = doc.get(page.reference) else {
        return Vec::new();
    };
    let entry = object.as_dict().and_then(|dict| dict.get(Name::CONTENTS));
    named_contents(doc, entry, |named| {
        let read = doc.get(named).ok()?;
        Some(ContentsEntry::of(&read))
    })
}

/// What a page's `/Contents`, or an object it names, is.
pub(crate) enum ContentsEntry {
    /// An array, by the references in it.
    Parts(Vec<ObjRef>),
    /// Another reference.
    Named(ObjRef),
    /// Anything else, which a page can draw only if it is a stream.
    Stream,
}

impl ContentsEntry {
    pub(crate) fn of(value: &Object) -> ContentsEntry {
        if let Some(items) = value.as_array() {
            return ContentsEntry::Parts(items.iter().filter_map(Object::as_objref).collect());
        }
        match value.as_objref() {
            Some(named) => ContentsEntry::Named(named),
            None => ContentsEntry::Stream,
        }
    }
}

/// The streams a page's `/Contents` entry names, `read` saying what an object
/// is: the one rule for a document's page and for an editor's.
pub(crate) fn named_contents(
    doc: &CosDocument,
    entry: Option<&Object>,
    mut read: impl FnMut(ObjRef) -> Option<ContentsEntry>,
) -> Vec<ObjRef> {
    let mut named = match entry.map(ContentsEntry::of) {
        Some(ContentsEntry::Parts(parts)) => return parts,
        Some(ContentsEntry::Named(named)) => named,
        Some(ContentsEntry::Stream) | None => return Vec::new(),
    };
    for _ in 0..doc.limits().objects.max_resolve_depth {
        match read(named) {
            Some(ContentsEntry::Parts(parts)) => return parts,
            Some(ContentsEntry::Named(next)) => named = next,
            Some(ContentsEntry::Stream) | None => break,
        }
    }
    vec![named]
}

/// Every page's content streams decoded and joined, ready for the interpreter.
#[must_use]
pub fn content_bytes(doc: &CosDocument, page: &Page) -> Vec<u8> {
    content_bytes_counted(doc, page, None)
}

/// [`content_bytes`], counting each part's decode into `work` when the
/// operation is counting.
#[must_use]
pub fn content_bytes_counted(doc: &CosDocument, page: &Page, work: Option<&Work>) -> Vec<u8> {
    joined_contents(doc, page, work).bytes
}

/// A page's content as its readers read it, with where each of its streams
/// stands in it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Contents {
    /// The streams that decode, joined, a line feed after each: 7.7.3.3 has
    /// the parts divide at lexical boundaries only if separated, and a
    /// producer may end one with a token.
    pub bytes: Vec<u8>,
    /// Every stream `/Contents` names, in order, with the bytes of
    /// [`Contents::bytes`] it decoded to, the line feed after them left out;
    /// `None` for one that does not decode or was not read, which a page draws
    /// without.
    pub parts: Vec<(ObjRef, Option<Range<usize>>)>,
    /// Whether the streams from some place on were not read, there being more
    /// in them than the document's limits have room for
    /// ([`crate::limits::MAX_PAGE_CONTENT`]).
    pub is_cut: bool,
}

impl Contents {
    /// `streams`, those the `/Contents` of `page` names, joined as `read` has
    /// each of them.
    ///
    /// One that is named again is not read again. Where there is more in them
    /// than is read of a page, `doc` warns of it.
    #[doc(hidden)]
    #[must_use]
    pub fn joined(
        doc: &CosDocument,
        page: ObjRef,
        streams: Vec<ObjRef>,
        read: impl FnMut(ObjRef) -> Option<Vec<u8>>,
    ) -> Contents {
        let joined = Contents::within(streams, doc.limits().model.max_page_content, read);
        if joined.is_cut {
            doc.warn_once(Some(page), WarningKind::ContentTruncated);
        }
        joined
    }

    /// `streams` joined, `most` bytes of them at most.
    fn within(
        streams: Vec<ObjRef>,
        most: usize,
        mut read: impl FnMut(ObjRef) -> Option<Vec<u8>>,
    ) -> Contents {
        let mut joined = Contents::default();
        // Where each of several is named first.
        let mut met: HashMap<u32, usize> = HashMap::new();
        let is_one = streams.len() == 1;
        for (place, stream) in streams.into_iter().enumerate() {
            let known = met
                .get(&stream.num)
                .and_then(|first| joined.parts.get(*first));
            let span = match known.map(|(_, span)| span.clone()) {
                _ if joined.is_cut => None,
                Some(span) => span.and_then(|span| {
                    joined.take(span.len(), most, |bytes| bytes.extend_from_within(span))
                }),
                None => read(stream).and_then(|held| {
                    joined.take(held.len(), most, |bytes| bytes.extend_from_slice(&held))
                }),
            };
            if !is_one {
                met.entry(stream.num).or_insert(place);
            }
            joined.parts.push((stream, span));
        }
        joined
    }

    /// Where the `length` bytes that `put` adds stand, a line feed after them;
    /// `None` where that would be more than `most` in all, and nothing is read
    /// from there on.
    fn take(
        &mut self,
        length: usize,
        most: usize,
        put: impl FnOnce(&mut Vec<u8>),
    ) -> Option<Range<usize>> {
        let start = self.bytes.len();
        if start.saturating_add(length) >= most {
            self.is_cut = true;
            return None;
        }
        put(&mut self.bytes);
        let end = self.bytes.len();
        self.bytes.push(b'\n');
        Some(start..end)
    }

    /// Whether every stream was read.
    #[doc(hidden)]
    #[must_use]
    pub fn is_whole(&self) -> bool {
        self.parts.iter().all(|(_, span)| span.is_some())
    }
}

/// [`content_bytes_counted`], keeping where each of the page's streams stands
/// in the bytes.
#[must_use]
pub fn joined_contents(doc: &CosDocument, page: &Page, work: Option<&Work>) -> Contents {
    let streams = contents(doc, page);
    Contents::joined(doc, page.reference, streams, |part| {
        doc.stream_decoded_counted(part, work).ok()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::limits;

    /// A PDF of `objects` (numbered from 1) with a classic table, whose
    /// catalog is object 1.
    fn pdf(objects: &[String]) -> Vec<u8> {
        let mut out = b"%PDF-1.7\n".to_vec();
        let mut offsets = Vec::new();
        for (at, object) in objects.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n{object}\nendobj\n", at + 1).as_bytes());
        }
        let xref = out.len();
        out.extend_from_slice(
            format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
        );
        for offset in offsets {
            out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
                objects.len() + 1
            )
            .as_bytes(),
        );
        out
    }

    /// **A tree that has more pages than are read of a document is one that was
    /// cut**, which the document warns of, and one of which a caller asked for the
    /// first few is not.
    #[test]
    fn a_tree_of_more_pages_than_are_read_of_one_is_cut() {
        let doc = CosDocument::open(pdf(&[
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Count 3 /Kids [3 0 R 4 0 R 5 0 R] >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] >>".to_string(),
        ]))
        .expect("it opens");
        let read = |pages, is_a_cap| {
            let (read, is_cut) = collect_walked(&doc, Limit { pages, is_a_cap }, None);
            let is_said =
                |warning: &crate::warn::Warning| warning.kind == WarningKind::PageTreeTruncated;
            (read.len(), is_cut, doc.warnings().iter().any(is_said))
        };
        assert_eq!(read(3, true), (3, false, false));
        assert_eq!(read(2, false), (2, false, false));
        assert_eq!(read(2, true), (2, true, true));
        assert!(!collect_and_cut(&doc, None).1);
    }

    /// `/UserUnit` (Table 30) is the page's own positive number, written
    /// directly or through a reference: one on a `/Pages` node is no page's,
    /// and anything else is 1. The size in points is the crop box's, turned,
    /// times it, and no box is.
    #[test]
    fn the_user_unit_is_the_page_s_own_and_sizes_it_in_points() {
        let read = |above: &str, entry: &str| {
            let doc = CosDocument::open(pdf(&[
                "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
                format!("<< /Type /Pages /Count 1 /Kids [3 0 R] {above} >>"),
                format!(
                    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 50 70] \
                     /CropBox [10 20 40 60] /Rotate 90 {entry} >>"
                ),
                "2.5".to_string(),
            ]))
            .expect("it opens");
            let page = at(&doc, 0).expect("the page");
            assert_eq!(page.display_size(), (40.0, 30.0));
            assert_eq!(
                (page.crop_box.x0, page.crop_box.y0, page.crop_box.x1),
                (10.0, 20.0, 40.0)
            );
            (page.user_unit, page.size())
        };
        assert_eq!(read("", ""), (1.0, (40.0, 30.0)));
        assert_eq!(read("", "/UserUnit 2"), (2.0, (80.0, 60.0)));
        assert_eq!(read("", "/UserUnit 0.5"), (0.5, (20.0, 15.0)));
        assert_eq!(read("", "/UserUnit 4 0 R"), (2.5, (100.0, 75.0)));
        assert_eq!(read("/UserUnit 2", ""), (1.0, (40.0, 30.0)));
        assert_eq!(read("/UserUnit 2", "/UserUnit 3"), (3.0, (120.0, 90.0)));
        for no_unit in ["0", "-2", "/Two", "(2)", "[2]", "null", "9 0 R"] {
            assert_eq!(
                read("", &format!("/UserUnit {no_unit}")),
                (1.0, (40.0, 30.0)),
                "{no_unit}"
            );
        }
    }

    /// `/Contents` is one stream or an array of them (7.7.3.3, Table 31), and
    /// either is written directly or through a reference, as any value may be
    /// (7.3.10): an array reached through one, or through two, is the array.
    #[test]
    fn contents_reached_through_a_reference_are_what_it_names() {
        let stream =
            |text: &str| format!("<< /Length {} >>\nstream\n{text}\nendstream", text.len());
        let read = |entry: &str| {
            let doc = CosDocument::open(pdf(&[
                "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
                "<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_string(),
                format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] /Contents {entry} >>"),
                stream("1 g"),
                stream("0 0 5 5 re f"),
                "[4 0 R 5 0 R]".to_string(),
                "6 0 R".to_string(),
                "4 0 R".to_string(),
            ]))
            .expect("it opens");
            let page = at(&doc, 0).expect("the page");
            let joined = joined_contents(&doc, &page, None);
            assert_eq!(content_bytes(&doc, &page), joined.bytes);
            let named: Vec<ObjRef> = joined.parts.iter().map(|(part, _)| *part).collect();
            assert_eq!(contents(&doc, &page), named);
            for (part, span) in joined.parts {
                let bytes = doc.stream_decoded(part).expect("it decodes");
                assert_eq!(joined.bytes[span.expect("it stands there")], bytes);
            }
            (named.iter().map(|part| part.num).collect(), joined.bytes)
        };
        let both = (vec![4, 5], b"1 g\n0 0 5 5 re f\n".to_vec());
        assert_eq!(read("[4 0 R 5 0 R]"), both);
        assert_eq!(read("6 0 R"), both, "an array behind a reference");
        assert_eq!(read("7 0 R"), both, "and behind two");
        let one = (vec![4], b"1 g\n".to_vec());
        assert_eq!(read("4 0 R"), one);
        assert_eq!(read("8 0 R"), one, "a stream behind two");
    }

    /// A stream that does not decode is named and stands nowhere: the page
    /// draws the others as though they met.
    #[test]
    fn a_part_that_does_not_decode_stands_nowhere() {
        let doc = CosDocument::open(pdf(&[
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] /Contents [4 0 R 5 0 R 6 0 R] >>"
                .to_string(),
            "<< /Length 3 >>\nstream\n1 g\nendstream".to_string(),
            "<< /Not /AStream >>".to_string(),
            "<< /Length 1 >>\nstream\nf\nendstream".to_string(),
        ]))
        .expect("it opens");
        let page = at(&doc, 0).expect("the page");
        let joined = joined_contents(&doc, &page, None);
        assert_eq!(joined.bytes, b"1 g\nf\n");
        let at = |num: u32| ObjRef::new(num, 0);
        assert_eq!(
            joined.parts,
            [(at(4), Some(0..3)), (at(5), None), (at(6), Some(4..5))]
        );
    }

    /// 7.7.3.3 has `/Contents` name one stream as often as it likes: it is read once,
    /// and what the page draws is joined as far as there is room.
    #[test]
    fn a_stream_named_again_is_read_once_and_content_is_joined_within_bounds() {
        let at = |num: u32| ObjRef::new(num, 0);
        let within = |streams: &[u32], most: usize| {
            let mut read = Vec::new();
            let streams = streams.iter().map(|num| at(*num)).collect();
            let joined = Contents::within(streams, most, |stream| {
                read.push(stream.num);
                // The third is none that decodes.
                (stream.num != 3).then(|| stream.num.to_string().repeat(3).into_bytes())
            });
            (joined, read)
        };
        let named = [1, 2, 1, 3, 1, 3, 2];
        let (joined, read) = within(&named, 100);
        assert_eq!(joined.bytes, b"111\n222\n111\n111\n222\n");
        let spans = [Some(0..3), Some(4..7), Some(8..11), None, Some(12..15)];
        let spans = spans.into_iter().chain([None, Some(16..19)]);
        let expected: Vec<_> = named.iter().map(|num| at(*num)).zip(spans).collect();
        assert_eq!(joined.parts, expected);
        assert_eq!(read, [1, 2, 3]);
        assert!(!joined.is_cut && !joined.is_whole());
        // The line feed after the last counts too.
        assert_eq!(within(&named, 20), (joined, read));

        // Nothing is read from the first on that there is no room for.
        let (joined, read) = within(&[1, 2, 1, 4, 3], 11);
        assert_eq!(joined.bytes, b"111\n222\n");
        let spans: Vec<_> = joined.parts.into_iter().map(|(_, span)| span).collect();
        assert_eq!(spans, [Some(0..3), Some(4..7), None, None, None]);
        assert!(joined.is_cut);
        assert_eq!(read, [1, 2]);
    }

    /// A page of kilobytes that names a stream of a mebibyte a thousand times is read
    /// as far as a page is, and says so once.
    #[test]
    fn a_page_that_names_a_stream_over_and_over_is_read_as_far_as_there_is_room() {
        let named = "4 0 R ".repeat(1000);
        let page =
            format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] /Contents [{named}] >>");
        let content = " ".repeat(1 << 20);
        let doc = CosDocument::open(pdf(&[
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_string(),
            page,
            format!(
                "<< /Length {} >>\nstream\n{content}\nendstream",
                content.len()
            ),
        ]))
        .expect("it opens");
        let page = at(&doc, 0).expect("the page");
        for _ in 0..2 {
            let joined = joined_contents(&doc, &page, None);
            assert_eq!(joined.parts.len(), 1000);
            let read = joined.parts.iter().filter(|(_, span)| span.is_some());
            assert_eq!(
                read.count(),
                511,
                "a line feed after each is one too many for more"
            );
            assert_eq!(joined.bytes.len(), 511 * ((1 << 20) + 1));
            assert!(joined.is_cut);
        }
        let warnings = doc.warnings();
        let said = warnings
            .iter()
            .filter(|w| w.kind == WarningKind::ContentTruncated);
        let said: Vec<_> = said.map(|warning| warning.object).collect();
        assert_eq!(said, [Some(page.reference)]);
    }

    /// 7.3.10: a node's kids, its count and its turn may each be an object of
    /// its own, and are read through the reference, by the walk of the whole
    /// tree and by the descent to one page alike.
    #[test]
    fn a_tree_whose_entries_are_objects_of_their_own_is_read_through_them() {
        let bytes = pdf(&[
            "<< /Type /Catalog /Pages 2 0 R >>".into(),
            "<< /Type /Pages /Kids 6 0 R /Count 7 0 R /Rotate 8 0 R \
             /MediaBox [0 0 100 200] >>"
                .into(),
            "<< /Type /Page /Parent 2 0 R >>".into(),
            "<< /Type /Pages /Parent 2 0 R /Kids 9 0 R /Count 10 0 R >>".into(),
            "<< /Type /Page /Parent 4 0 R /Rotate 11 0 R >>".into(),
            "[3 0 R 4 0 R]".into(),
            "2".into(),
            "90".into(),
            "[5 0 R]".into(),
            "1".into(),
            "180".into(),
        ]);
        let expected = [(3, 90), (5, 180)];
        let doc = CosDocument::open(bytes.clone()).expect("it opens");
        let read: Vec<(u32, u16)> = collect(&doc)
            .iter()
            .map(|page| (page.reference.num, page.rotation))
            .collect();
        assert_eq!(read, expected);
        for (index, expected) in expected.into_iter().enumerate() {
            let doc = CosDocument::open(bytes.clone()).expect("it opens");
            let page = at(&doc, index as u32).expect("the page");
            assert_eq!((page.reference.num, page.rotation), expected);
        }
        let doc = CosDocument::open(bytes).expect("it opens");
        assert_eq!(count(&doc), 2);
        let warned = doc.warnings();
        assert!(
            !warned
                .iter()
                .any(|warning| warning.kind == WarningKind::PageCountMismatch),
            "{warned:?}"
        );
    }

    /// 7.7.3.3: a page draws one stream, or each of an array of them in turn, and
    /// the array may be an object of its own (7.3.10).
    #[test]
    fn a_page_draws_the_streams_its_contents_name() {
        let stream =
            |data: &str| format!("<< /Length {} >>\nstream\n{data}\nendstream", data.len());
        let drawn = |contents: &str| {
            let doc = CosDocument::open(pdf(&[
                "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
                "<< /Type /Pages /Count 1 /Kids [3 0 R] /MediaBox [0 0 9 9] >>".to_string(),
                format!("<< /Type /Page /Parent 2 0 R {contents} >>"),
                stream("q"),
                stream("Q"),
                "[4 0 R 5 0 R]".to_string(),
                "[]".to_string(),
            ]))
            .expect("it opens");
            let page = &collect(&doc)[0];
            String::from_utf8(content_bytes(&doc, page)).expect("text")
        };
        assert_eq!(drawn("/Contents 4 0 R"), "q\n");
        assert_eq!(drawn("/Contents [5 0 R 4 0 R]"), "Q\nq\n");
        assert_eq!(drawn("/Contents 6 0 R"), "q\nQ\n");
        for nothing in ["/Contents 7 0 R", "/Contents []", "/Contents 99 0 R", ""] {
            assert_eq!(drawn(nothing), "", "{nothing}");
        }
    }

    /// What `/Pages` node `level` of a generated tree writes besides its kids:
    /// each attribute 7.7.3.4 lets a node pass down, at some levels and not
    /// others, so a page inherits each from a different ancestor.
    fn attributes(level: usize) -> String {
        let mut out = String::new();
        if level % 2 == 0 {
            out += &format!(" /MediaBox [0 0 {} {}]", 300 + level, 400 + 2 * level);
        }
        if level % 3 == 1 {
            out += &format!(" /CropBox [{level} {level} 250 350]");
        }
        if level % 2 == 1 {
            out += &format!(" /Rotate {}", 90 * level);
        }
        if level % 3 == 2 {
            out += &format!(" /Resources << /ProcSet [/PDF] /Level {level} >>");
        }
        out
    }

    /// A tree `depth` levels of `fan_out` kids under its root, every level
    /// full, its nodes passing attributes down at every level, three leaves in
    /// four carrying a box or a rotation of their own, and — where the tree is
    /// two levels deep and the root has two kids or more — the root's first
    /// kid shared by its last kid, in place of that kid's own first kid, so
    /// two parents hold it. Every `/Count` is honest: it counts what the walk
    /// finds, a shared subtree twice.
    fn tree(depth: usize, fan_out: usize) -> Vec<u8> {
        // Numbered breadth first from 2; the catalog is 1.
        let mut levels: Vec<Vec<usize>> = vec![vec![2]];
        let mut next = 3;
        for _ in 0..depth {
            let width = levels[levels.len() - 1].len() * fan_out;
            levels.push((next..next + width).collect());
            next += width;
        }
        let mut objects = vec!["<< /Type /Catalog /Pages 2 0 R >>".to_string()];
        let mut counts = vec![0usize; next];
        // Counts bottom up, the shared subtree counted under both parents.
        for level in (0..=depth).rev() {
            for (at, node) in levels[level].iter().enumerate() {
                counts[*node] = if level == depth {
                    1
                } else {
                    let mut kids: Vec<usize> =
                        levels[level + 1][at * fan_out..(at + 1) * fan_out].to_vec();
                    if level == 1 && fan_out > 1 && at == fan_out - 1 {
                        kids[0] = levels[1][0];
                    }
                    kids.iter().map(|kid| counts[*kid]).sum()
                };
            }
        }
        for (level, nodes) in levels.iter().enumerate() {
            for (at, node) in nodes.iter().enumerate() {
                if level == depth {
                    let own = match node % 4 {
                        0 => " /Rotate 270",
                        1 => " /MediaBox [0 0 123 456]",
                        2 => " /TrimBox [5 5 100 100]",
                        _ => "",
                    };
                    objects.push(format!("<< /Type /Page{own} >>"));
                    continue;
                }
                let mut kids: Vec<usize> =
                    levels[level + 1][at * fan_out..(at + 1) * fan_out].to_vec();
                if level == 1 && fan_out > 1 && at == fan_out - 1 {
                    kids[0] = levels[1][0];
                }
                let kids: Vec<String> = kids.iter().map(|kid| format!("{kid} 0 R")).collect();
                objects.push(format!(
                    "<< /Type /Pages{} /Kids [{}] /Count {} >>",
                    attributes(level),
                    kids.join(" "),
                    counts[*node]
                ));
            }
        }
        pdf(&objects)
    }

    /// Whether two pages are the same page: reference, index, every box, the
    /// rotation and the resources.
    fn same(a: &Page, b: &Page) -> bool {
        a.reference == b.reference
            && a.index == b.index
            && a.media_box == b.media_box
            && a.crop_box == b.crop_box
            && a.bleed_box == b.bleed_box
            && a.trim_box == b.trim_box
            && a.art_box == b.art_box
            && a.rotation == b.rotation
            && format!("{:?}", a.resources) == format!("{:?}", b.resources)
    }

    /// **The descent hands back the walk's page, for every page of every
    /// honest tree**: fan-out 1 to 16, depth 1 to 6, at most 4 096 pages,
    /// attributes inherited at every level, and a subtree two parents share.
    /// Each lookup is the descent, not the walk or the index: it reads its root
    /// and at most fan-out kids a level, where the walk to a late page reads
    /// every node before it.
    #[test]
    fn descent_and_walk_agree_on_every_page_of_honest_trees() {
        let mut trees = 0;
        for fan_out in 1..=16usize {
            for depth in 1..=6u32 {
                let Some(leaves) = fan_out.checked_pow(depth).filter(|n| *n <= 4_096) else {
                    continue;
                };
                let doc = CosDocument::open(tree(depth as usize, fan_out)).expect("the tree opens");
                let walked = collect(&doc);
                // The shared subtree, `fan_out^(depth - 1)` pages, stands in
                // for one of `fan_out^(depth - 2)`.
                let shared = if fan_out > 1 && depth >= 2 {
                    fan_out.pow(depth - 1) - fan_out.pow(depth - 2)
                } else {
                    0
                };
                assert_eq!(
                    walked.len(),
                    leaves + shared,
                    "the walk of {fan_out}^{depth}"
                );
                for page in &walked {
                    // The descent itself: a lookup through `at` builds the
                    // index at its second miss and reads pages out of it.
                    let work = Work::new();
                    let Descent::Found(found) = descend(&doc, page.index, Some(&work)) else {
                        panic!(
                            "{fan_out}^{depth}: the descent gave up on page {}",
                            page.index
                        );
                    };
                    assert!(
                        same(&found, page),
                        "{fan_out}^{depth}: page {} is {found:?} by the descent and {page:?} by \
                         the walk",
                        page.index
                    );
                    let stats = work.stats();
                    // A page under the shared subtree sits a level deeper.
                    let deepest = u64::from(depth) + u64::from(shared > 0);
                    let bound = 1 + deepest * fan_out as u64;
                    assert_eq!(stats.page_walks, 1, "one walk of the tree");
                    assert!(
                        stats.page_nodes_visited <= bound,
                        "{fan_out}^{depth}: page {} read {} nodes, over {bound}",
                        page.index,
                        stats.page_nodes_visited
                    );
                }
                assert!(
                    at(&doc, walked.len() as u32).is_none(),
                    "past the last page"
                );
                assert!(
                    !doc.warnings()
                        .iter()
                        .any(|w| w.kind == WarningKind::PageCountMismatch),
                    "{fan_out}^{depth}: an honest tree is said to lie"
                );
                trees += 1;
            }
        }
        assert!(trees >= 40, "{trees} trees");
    }

    /// **A count that lies falls back to the walk and says so**: a node whose
    /// `/Count` claims a page its kids do not hold sends the lookup to the
    /// walk, which answers as it always did, and the lie is a
    /// `PageCountMismatch` naming the node. A count that is not a non-negative
    /// integer, and a node met twice on the path, do the same.
    #[test]
    fn a_lying_count_falls_back_to_the_walk_and_says_so() {
        // 2 is the root, holding 3 (claiming 3 pages and holding 2) and the
        // leaf 6; 4 and 5 are 3's leaves.
        let lying = |count: &str| {
            pdf(&[
                "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
                "<< /Type /Pages /Kids [3 0 R 6 0 R] /Count 4 /MediaBox [0 0 100 100] >>"
                    .to_string(),
                format!("<< /Type /Pages /Kids [4 0 R 5 0 R] /Count {count} >>"),
                "<< /Type /Page /Rotate 90 >>".to_string(),
                "<< /Type /Page /Rotate 180 >>".to_string(),
                "<< /Type /Page /Rotate 270 >>".to_string(),
            ])
        };
        for count in ["3", "-1", "two"] {
            let doc = CosDocument::open(lying(count)).expect("it opens");
            let walked = collect(&doc);
            assert_eq!(walked.len(), 3, "the walk finds three pages");
            // Page 2 is the leaf 6, which the lie in 3 would place wrong.
            let found = at(&doc, 2).expect("the walk finds page 2");
            assert!(same(&found, &walked[2]), "/Count {count}: {found:?}");
            assert_eq!(found.reference, ObjRef::new(6, 0));
            let named = doc.warnings().into_iter().any(|w| {
                w.kind == WarningKind::PageCountMismatch && w.object == Some(ObjRef::new(3, 0))
            });
            assert!(named, "/Count {count}: no PageCountMismatch names node 3");
        }

        // A node met twice on the path: 3's kids hold 3 itself.
        let cyclic = pdf(&[
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 2 /MediaBox [0 0 100 100] >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".to_string(),
            "<< /Type /Page >>".to_string(),
        ]);
        let doc = CosDocument::open(cyclic).expect("it opens");
        let walked = collect(&doc);
        let found = at(&doc, 0);
        assert_eq!(
            found.map(|p| p.reference),
            walked.first().map(|p| p.reference)
        );
        assert!(doc
            .warnings()
            .iter()
            .any(|w| w.kind == WarningKind::PageCountMismatch));
    }

    /// What a node states is what it states in its dictionary, behind a
    /// reference and behind two (7.3.10): the walk, a lookup by the counts and
    /// a view's walk find the same pages, each as it reads.
    #[test]
    fn a_tree_is_read_wherever_what_its_nodes_state_stands() {
        let tree = |hops: usize| {
            let nodes = [
                "<< /Type /Catalog /Pages 2 0 R >>",
                "<< /Type /Pages /MediaBox [0 0 100 200] /Rotate {90} /Count {3} \
                 /Kids {[3 0 R 6 0 R]} >>",
                "<< /Type /Pages /Rotate {180} /Count {2} /Kids {[4 0 R 5 0 R]} >>",
                "<< /Type /Page >>",
                "<< /Type /Page /Rotate {270} >>",
                // A `/Kids` that leads to no list is none.
                "<< /Type /Page /Kids 99 0 R >>",
            ];
            let mut objects = nodes.map(String::from).to_vec();
            for node in 0..nodes.len() {
                while let Some((before, rest)) = objects[node].clone().split_once('{') {
                    let (value, after) = rest.split_once('}').expect("it ends");
                    let mut stated = value.to_string();
                    for _ in 0..hops {
                        objects.push(stated);
                        stated = format!("{} 0 R", objects.len());
                    }
                    objects[node] = format!("{before}{stated}{after}");
                }
            }
            CosDocument::open(pdf(&objects)).expect("it opens")
        };
        let direct = tree(0);
        let pages = collect(&direct);
        let read: Vec<(u32, u16)> = pages
            .iter()
            .map(|page| (page.reference.num, page.rotation))
            .collect();
        assert_eq!(read, [(4, 180), (5, 270), (6, 90)]);
        for hops in 0..3 {
            let doc = tree(hops);
            for page in &pages {
                let Descent::Found(found) = descend(&doc, page.index, None) else {
                    panic!("{hops}: the descent gave up on page {}", page.index);
                };
                assert!(same(&found, page), "{hops}: {found:?}");
            }
            assert!(matches!(descend(&doc, 3, None), Descent::Past));
            assert_eq!(count(&doc), 3, "{hops}");
            assert!(collect(&doc).iter().zip(&pages).all(|(a, b)| same(a, b)));
            assert_eq!(references_of(&doc, None), references(&direct), "{hops}");
            let [_, _, _, turn] = &from_inner_nodes(&doc, None)[&4];
            let turn = turn.as_ref().expect("its parent's");
            assert_eq!(doc.resolve(turn).as_int(), Some(180), "{hops}");
            assert!(doc.warnings().is_empty(), "{hops}: {:?}", doc.warnings());
        }
    }

    /// Nodes over one list of kids that holds them all: a lookup by the counts
    /// leaves them to the walk at the first it enters, and the walk follows the
    /// list as often as it may and no more, and finds the page each time.
    #[test]
    fn nodes_over_one_list_that_holds_them_are_followed_up_to_a_bound() {
        // The root, nine nodes and a page, which one list holds but for the
        // root, and which each node but the page names.
        let node = "<< /Type /Pages /Count 9 /Kids 13 0 R >>";
        let mut objects = vec!["<< /Type /Catalog /Pages 2 0 R >>".to_string()];
        objects.extend(vec![node.to_string(); 10]);
        objects.push("<< /Type /Page /MediaBox [0 0 9 9] >>".to_string());
        let kids: Vec<String> = (3..13).map(|kid| format!("{kid} 0 R")).collect();
        objects.push(format!("[{}]", kids.join(" ")));
        let doc = CosDocument::open(pdf(&objects)).expect("it opens");
        let first = ObjRef::new(3, 0);
        assert!(matches!(descend(&doc, 5, None), Descent::Lied(node) if node == first));
        let found = collect(&doc);
        assert!(found.iter().all(|page| page.reference.num == 12));
        let most = 1 + limits::MAX_KIDS_FOLLOWED_AGAIN / 10;
        assert!(!found.is_empty() && found.len() <= most, "{}", found.len());
        let truncated =
            |warning: &crate::warn::Warning| warning.kind == WarningKind::PageTreeTruncated;
        assert!(doc.warnings().iter().any(truncated));
    }

    /// Ten nodes that each list all ten, and a page of their own where there
    /// are `pages`: from one of them there are close to a million ways down.
    fn knot(pages: bool) -> Vec<u8> {
        let all: Vec<String> = (2..12).map(|node| format!("{node} 0 R")).collect();
        let mut objects = vec!["<< /Type /Catalog /Pages 2 0 R >>".to_string()];
        for node in 2..12 {
            let mut kids = all.clone();
            kids.extend(pages.then(|| format!("{} 0 R", node + 10)));
            let kids = kids.join(" ");
            objects.push(format!("<< /Type /Pages /Count 1 /Kids [{kids}] >>"));
        }
        objects.extend((0..10).map(|_| "<< /Type /Page /MediaBox [0 0 9 9] >>".to_string()));
        pdf(&objects)
    }

    /// **Nodes that list each other cost what the file states and a bound**
    /// ([`limits::MAX_KIDS_FOLLOWED_AGAIN`]), with a page among them or none,
    /// and a view's walk goes as far as the document's. The document says once
    /// that it left some of the tree out, and of each node once that it stands
    /// under itself.
    #[test]
    fn nodes_that_list_each_other_are_followed_up_to_a_bound() {
        for pages in [true, false] {
            let doc = CosDocument::open(knot(pages)).expect("it opens");
            let work = Work::new();
            let found = collect_counted(&doc, Some(&work));
            // The root, what the ten list, and what is followed again.
            let most = 1 + 10 * 11 + limits::MAX_KIDS_FOLLOWED_AGAIN;
            let read = work.stats().page_nodes_visited;
            assert!(read <= most as u64, "{read} nodes read, over {most}");
            let references: Vec<ObjRef> = found.iter().map(|page| page.reference).collect();
            let distinct: HashSet<ObjRef> = references.iter().copied().collect();
            assert_eq!(distinct.len(), if pages { 10 } else { 0 });
            assert_eq!(references_of(&doc, None), references);

            let warnings = doc.warnings();
            let told = |kind| warnings.iter().filter(move |warning| warning.kind == kind);
            assert_eq!(told(WarningKind::PageTreeTruncated).count(), 1);
            let round: HashSet<_> = told(WarningKind::PageTreeCycle)
                .map(|warning| warning.object)
                .collect();
            assert_eq!(
                round,
                (2..12).map(|node| Some(ObjRef::new(node, 0))).collect()
            );
            assert_eq!(told(WarningKind::PageTreeCycle).count(), 10);
        }
    }

    /// **A resource dictionary is held once, however many pages read it**: those
    /// that inherit it, those that name the object it is, through one reference or
    /// two, and a page the tree lists again. One a page is written with is not what
    /// a page that names the first as its resources reads.
    #[test]
    fn pages_share_the_resources_they_read() {
        let doc = CosDocument::open(pdf(&[
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Count 7 /MediaBox [0 0 9 9] /Resources << /Of (root) >> \
             /Kids [3 0 R 4 0 R 5 0 R 6 0 R 7 0 R 7 0 R 8 0 R] >>",
            "<< /Type /Page >>",
            "<< /Type /Page >>",
            "<< /Type /Page /Resources 9 0 R >>",
            "<< /Type /Page /Resources 10 0 R >>",
            "<< /Type /Page /Resources << /Of (page) >> >>",
            "<< /Type /Page /Resources 7 0 R >>",
            "<< /Of (object) >>",
            "9 0 R",
        ]
        .map(String::from)))
        .expect("it opens");
        let pages = collect(&doc);
        let read: Vec<&Arc<Dict>> = pages
            .iter()
            .map(|page| page.resources.as_ref().expect("it reads some"))
            .collect();
        for (at, of) in [(0, "root"), (2, "object"), (4, "page")] {
            assert!(Arc::ptr_eq(read[at], read[at + 1]), "{of}: held once");
            let named = read[at].get_string(doc.intern(b"Of")).expect(of);
            assert_eq!(named.bytes, of.as_bytes());
        }
        assert_eq!(read[6].get_name(Name::TYPE), Some(doc.intern(b"Page")));
        for page in &pages {
            let found = at(&doc, page.index).expect("it is there");
            assert_eq!(found.resources, page.resources, "page {}", page.index);
        }
    }

    /// A kid that is no node, and one that is a page, listed twice: neither
    /// stands under itself, and the page is in the document twice.
    #[test]
    fn a_kid_listed_twice_is_no_cycle() {
        let doc = CosDocument::open(pdf(&[
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Count 2 /Kids [9 0 R 3 0 R 9 0 R 3 0 R] >>".to_string(),
            "<< /Type /Page /MediaBox [0 0 9 9] >>".to_string(),
        ]))
        .expect("it opens");
        let page = ObjRef::new(3, 0);
        assert_eq!(references(&doc), [page, page]);
        let kinds: Vec<WarningKind> = doc.warnings().iter().map(|w| w.kind).collect();
        assert!(!kinds.contains(&WarningKind::PageTreeCycle), "{kinds:?}");
    }

    #[test]
    fn rotation_normalizes_every_way_a_file_can_write_it() {
        assert_eq!(normalize_rotation(0), 0);
        assert_eq!(normalize_rotation(90), 90);
        assert_eq!(normalize_rotation(450), 90, "more than one turn");
        assert_eq!(normalize_rotation(-90), 270, "negative angles wrap");
        assert_eq!(normalize_rotation(-450), 270);
        assert_eq!(normalize_rotation(360), 0);
        assert_eq!(normalize_rotation(100), 90, "off-quarter angles round");
        assert_eq!(normalize_rotation(i64::MIN), 0, "no overflow");
        assert_eq!(normalize_rotation(i64::MAX), 0);
    }

    #[test]
    fn rectangles_order_their_corners() {
        let values = [
            Object::Int(100),
            Object::Int(200),
            Object::Int(0),
            Object::Int(0),
        ];
        let r = Rect::from_array(&values).expect("a rectangle");
        assert_eq!((r.x0, r.y0, r.x1, r.y1), (0.0, 0.0, 100.0, 200.0));
        assert_eq!((r.width(), r.height()), (100.0, 200.0));
    }

    #[test]
    fn a_rectangle_needs_four_finite_numbers() {
        assert!(Rect::from_array(&[Object::Int(1), Object::Int(2)]).is_none());
        assert!(Rect::from_array(&[
            Object::Real(f64::NAN),
            Object::Int(0),
            Object::Int(1),
            Object::Int(1)
        ])
        .is_none());
    }

    /// A rectangle is read wherever it is and wherever its numbers are (7.3.10), and it
    /// is the first four that make it.
    #[test]
    fn a_rectangle_and_its_corners_may_be_objects_of_their_own() {
        let doc = pdf(&[
            "<< /A [40 5 10 25] /B 2 0 R /C [40 3 0 R 4 0 R 25] /D [40 5 10 25 6 0 R /No] \
             /E [40 5 10] /F [40 5 10 9 0 R] /G [40 5 10 5 0 R] /H 3 0 R /I 9 0 R \
             /J [40 5 10 25.0 0] /K 6 0 R >>"
                .into(),
            "[40 5 10 25]".into(),
            "5".into(),
            "10".into(),
            "(25)".into(),
            "[3 0 R 3 0 R 4 0 R 4 0 R]".into(),
        ]);
        let doc = CosDocument::open(doc).expect("it opens");
        let dict = doc.get(ObjRef::new(1, 0)).expect("it reads");
        let dict = dict.as_dict().expect("a dictionary");
        let read = |key: &str| {
            let rect = Rect::read(&doc, dict, doc.intern(key.as_bytes()))?;
            Some([rect.x0, rect.y0, rect.x1, rect.y1])
        };
        let whole = Some([10.0, 5.0, 40.0, 25.0]);
        for key in ["A", "B", "C", "D", "J"] {
            assert_eq!(read(key), whole, "/{key}");
        }
        // Three numbers, one that is nowhere, one that is a string, a number for the
        // array, nothing for it, and an entry that is not there.
        for key in ["E", "F", "G", "H", "I", "L"] {
            assert_eq!(read(key), None, "/{key}");
        }
        assert_eq!(read("K"), Some([5.0, 5.0, 10.0, 10.0]));
    }

    #[test]
    fn intersection_of_disjoint_rectangles_is_nothing() {
        let a = Rect {
            x0: 0.0,
            y0: 0.0,
            x1: 10.0,
            y1: 10.0,
        };
        let b = Rect {
            x0: 20.0,
            y0: 20.0,
            x1: 30.0,
            y1: 30.0,
        };
        assert!(a.intersect(&b).is_none());
        assert_eq!(a.intersect(&a), Some(a));
    }

    #[test]
    fn display_size_swaps_on_quarter_turns() {
        let page = Page {
            reference: ObjRef::new(1, 0),
            index: 0,
            media_box: Rect::US_LETTER,
            crop_box: Rect::US_LETTER,
            bleed_box: Rect::US_LETTER,
            trim_box: Rect::US_LETTER,
            art_box: Rect::US_LETTER,
            rotation: 0,
            user_unit: 1.0,
            resources: None,
        };
        assert_eq!(page.display_size(), (612.0, 792.0));
        let rotated = Page {
            rotation: 90,
            ..page.clone()
        };
        assert_eq!(rotated.display_size(), (792.0, 612.0));
        let upside_down = Page {
            rotation: 180,
            ..page
        };
        assert_eq!(upside_down.display_size(), (612.0, 792.0));
    }

    /// 7.7.3.3 allows `/Resources` to be an inline dictionary, and producers
    /// use it — this crate's own builder among them.
    ///
    /// This was once typed as a reference, so a direct dictionary resolved to
    /// nothing and the page lost every font it had. Nothing failed loudly:
    /// text extraction simply returned an empty string.
    #[test]
    fn a_direct_resource_dictionary_is_read() {
        let bytes = b"%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100]\n\
   /Resources << /Font << /F0 4 0 R >> >> >>\nendobj\n\
4 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n\
trailer\n<< /Size 5 /Root 1 0 R >>\n%%EOF\n";

        let doc = CosDocument::open(&bytes[..]).expect("it opens");
        let pages = collect(&doc);
        assert_eq!(pages.len(), 1);

        let resources = pages[0]
            .resources
            .as_ref()
            .expect("the inline dictionary is read");
        assert!(
            resources.get(doc.intern(b"Font")).is_some(),
            "and its /Font survives"
        );
    }

    /// The indirect form still works, and still inherits down the tree.
    #[test]
    fn an_inherited_indirect_resource_dictionary_is_read() {
        let bytes = b"%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] /Resources 4 0 R >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] >>\nendobj\n\
4 0 obj\n<< /Font << /F0 5 0 R >> >>\nendobj\n\
5 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n\
trailer\n<< /Size 6 /Root 1 0 R >>\n%%EOF\n";

        let doc = CosDocument::open(&bytes[..]).expect("it opens");
        let pages = collect(&doc);
        let resources = pages[0]
            .resources
            .as_ref()
            .expect("inherited from the parent node");
        assert!(resources.get(doc.intern(b"Font")).is_some());
    }

    /// 7.3.10: what a page states, and what it inherits, may be an object of its own, and
    /// so may each corner of a box. One that is not what it should be is not there.
    #[test]
    fn a_pages_boxes_and_its_rotation_may_be_objects_of_their_own() {
        let doc = pdf(&[
            "<< /Type /Catalog /Pages 2 0 R >>".into(),
            "<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] /MediaBox [0 0 6 0 R 100] \
             /Rotate 5 0 R >>"
                .into(),
            "<< /Type /Page /Parent 2 0 R >>".into(),
            "<< /Type /Page /Parent 2 0 R /MediaBox 7 0 R /CropBox [10 10 6 0 R 8 0 R] \
             /TrimBox [20 20 100 8 0 R] /ArtBox [20 20 9 0 R 80] /Rotate 9 0 R >>"
                .into(),
            "90".into(),
            "200".into(),
            "[0 0 300 6 0 R]".into(),
            "180".into(),
            "(180)".into(),
        ]);
        let doc = CosDocument::open(doc).expect("it opens");
        let walked = collect(&doc);
        assert_eq!(walked.len(), 2);
        for page in &walked {
            let found = at(&doc, page.index).expect("the page by its number");
            assert!(same(&found, page), "{found:?} and {page:?}");
        }
        let [first, second] = &walked[..] else {
            panic!("two pages");
        };
        assert_eq!(corners(first.media_box), (0.0, 0.0, 200.0, 100.0));
        assert_eq!(first.rotation, 90);
        assert_eq!(corners(second.media_box), (0.0, 0.0, 300.0, 200.0));
        assert_eq!(corners(second.crop_box), (10.0, 10.0, 200.0, 180.0));
        assert_eq!(corners(second.trim_box), (20.0, 20.0, 100.0, 180.0));
        assert_eq!(second.art_box, second.crop_box, "a string is no corner");
        assert_eq!(second.rotation, 90, "nor is it a turn");
    }

    fn corners(r: Rect) -> (f64, f64, f64, f64) {
        (r.x0, r.y0, r.x1, r.y1)
    }

    /// Table 30: the bleed, trim and art boxes are the page's own. A value on
    /// the `/Pages` node above it describes no page, and a page without one
    /// reads its crop box.
    #[test]
    fn the_production_boxes_are_not_inherited() {
        let bytes = b"%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] /MediaBox [0 0 200 100]\n\
   /CropBox [10 10 190 90] /TrimBox [20 20 180 80] /ArtBox [30 30 170 70] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R >>\nendobj\n\
4 0 obj\n<< /Type /Page /Parent 2 0 R /TrimBox [25 25 175 75] >>\nendobj\n\
trailer\n<< /Size 5 /Root 1 0 R >>\n%%EOF\n";

        let doc = CosDocument::open(&bytes[..]).expect("it opens");
        let pages = collect(&doc);
        assert_eq!(pages.len(), 2);
        let crop = (10.0, 10.0, 190.0, 90.0);
        assert_eq!(
            corners(pages[0].crop_box),
            crop,
            "the crop box does inherit"
        );
        for boundary in [
            PageBoundary::BleedBox,
            PageBoundary::TrimBox,
            PageBoundary::ArtBox,
        ] {
            assert_eq!(
                corners(pages[0].boundary(boundary)),
                crop,
                "{boundary:?} comes from the page or defaults to the crop box"
            );
        }
        assert_eq!(corners(pages[1].trim_box), (25.0, 25.0, 175.0, 75.0));
        assert_eq!(corners(pages[1].art_box), crop, "the parent's is not taken");
    }

    /// 14.11.2.1: a box reaching past the media box is its intersection with
    /// it; one that misses the media box entirely is the crop box, and the
    /// corners are ordered however the file wrote them.
    #[test]
    fn a_production_box_is_clipped_to_the_media_box() {
        let bytes = b"%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100]\n\
   /BleedBox [-5 -5 205 105] /TrimBox [180 90 20 10] /ArtBox [300 300 400 400] >>\nendobj\n\
trailer\n<< /Size 4 /Root 1 0 R >>\n%%EOF\n";

        let doc = CosDocument::open(&bytes[..]).expect("it opens");
        let page = &collect(&doc)[0];
        assert_eq!(corners(page.bleed_box), (0.0, 0.0, 200.0, 100.0));
        assert_eq!(corners(page.trim_box), (20.0, 10.0, 180.0, 90.0));
        assert_eq!(corners(page.art_box), corners(page.crop_box));
    }

    #[test]
    fn a_boundary_names_itself_both_ways() {
        for boundary in PageBoundary::ALL {
            assert_eq!(PageBoundary::from_key(boundary.key()), Some(boundary));
        }
        assert_eq!(PageBoundary::from_key(b"Trimbox"), None, "names are bytes");
    }
}
