//! Reading a page into the objects it draws: one view of the editor for any
//! number of pages, the interpreter's own grouping of the content, and each
//! object taken to the facade's types with its names resolved in the scope
//! that drew it.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use tinker_pdf_content::objects::{
    self as drawn, ClipSource, ColourSetBy, ObjectDevice, Objects, SetOperator, StreamObjects,
};
use tinker_pdf_content::{interpret, interpret_counted, GraphicsState, Matrix, Token};
use tinker_pdf_cos::{pages as cos_pages, CosDocument, ObjRef};
use tinker_pdf_shape::bidi::BaseDirection;

use super::claims::{Claims, Sequence};
use super::paragraph::Found;
use super::write::Uses;
use super::{
    paragraph, ClipShape, FillRule, ObjectClip, ObjectColor, ObjectId, ObjectKind, ObjectPaint,
    ObjectScope, PageObject, Paragraph, ReadError, RunFont, ShownGlyph, TextRun,
};
use crate::resources::{Operation, PageResources};
use crate::stats::Work;
use crate::vector::{self, PathSegment};
use crate::{reading_order, structure, DocumentEditor, Quad};

/// A box in the page's default user space, `(x0, y0, x1, y1)`.
pub(super) type Area = (f64, f64, f64, f64);

/// A box that every page is in, and all that is drawn on it.
const EVERYWHERE: Area = (
    f64::NEG_INFINITY,
    f64::NEG_INFINITY,
    f64::INFINITY,
    f64::INFINITY,
);

/// One view of an editor, which any number of its pages are read from.
///
/// The view is the document with every edit made so far
/// ([`DocumentEditor::view`]), and costs what those edits are: taken once
/// here, and never for a page, so reading every page of a document is linear
/// in its pages. An edit made after it is not in it, and a page read from it
/// says what the page was.
///
/// Of an editor asked to count ([`DocumentEditor::count_work`]) the view, what
/// is read from it, every edit made to that ([`apply`](super::apply)) and the
/// save after them count into one tally, which the save hands back
/// ([`crate::write::SaveOptions::stats`]).
///
/// How many things all the pages of a document draw, read from one view of it:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder};
/// use tinker_pdf::page_objects::Reader;
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| page.raw(b"0 0 9 9 re f 9 0 9 9 re f"));
/// # builder.add_page(200.0, 100.0, |page| page.raw(b"0 0 9 9 re f"));
/// # let editor = Document::open(builder.finish())?.editor();
/// let reader = Reader::new(&editor)?;
/// let mut things = 0;
/// for index in 0..reader.page_count() {
///     things += reader.page(index)?.drawn();
/// }
/// assert_eq!(things, 3);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone)]
pub struct Reader {
    shared: Arc<Shared>,
}

/// What the pages of one [`Reader`] share.
pub(super) struct Shared {
    /// The document the editor edits, which is whose objects these are.
    pub(super) document: Arc<CosDocument>,
    /// The same with the editor's edits.
    view: Arc<CosDocument>,
    /// Which edits those are ([`DocumentEditor::revision`]).
    revision: u64,
    /// The editor's tally, when it is counting.
    work: Option<Arc<Work>>,
    /// Which streams the pages draw between them, counted when an edit first
    /// asks.
    pub(super) uses: Uses,
    /// What the structure tree claims of the pages, read when one is first asked
    /// for its paragraphs, once a reading had all of its bytes.
    claims: Mutex<Option<Arc<Claims>>>,
}

impl Shared {
    /// What reading the pages counts into.
    pub(super) fn work(&self) -> Option<&Arc<Work>> {
        self.work.as_ref()
    }

    /// What the document's structure tree claims of its pages.
    fn claims(&self) -> Arc<Claims> {
        let mut kept = self.claims.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(claims) = &*kept {
            return Arc::clone(claims);
        }
        let read = self.view.misses().from_now();
        let claims = Claims::of(structure::bind_counted(&self.view, self.work()));
        let claims = Arc::new(claims);
        if read.is_whole() {
            *kept = Some(Arc::clone(&claims));
        }
        claims
    }

    /// Whether the elements that claim `sequences`, which `page` shows, may say something
    /// of the text in them.
    pub(super) fn may_say(&self, page: ObjRef, sequences: &BTreeSet<Sequence>) -> bool {
        structure::may_say(&self.view, page, sequences)
    }

    /// Which way the elements that claim `sequences`, which `page` shows, say the text in
    /// them goes, of those that say it goes across the page.
    pub(super) fn directions(
        &self,
        page: ObjRef,
        sequences: &BTreeSet<Sequence>,
    ) -> BTreeMap<Sequence, BaseDirection> {
        let nothing = BTreeSet::new();
        structure::declarations(&self.view, page, sequences, &nothing, &nothing).directions
    }

    /// The text of `page` in the blocks the region segmentation has it in, each the
    /// em boxes of its glyphs in the order they read.
    pub(super) fn blocks(&self, page: &cos_pages::Page) -> Vec<Vec<Quad>> {
        reading_order::glyph_blocks(&self.view, page, self.work())
    }

    /// Whether nothing at all has changed in `editor` since the pages were read.
    pub(super) fn is_current(&self, editor: &DocumentEditor) -> bool {
        editor.revision() == self.revision
    }

    /// Whether `stream` was the file's own as the pages were read, and still is.
    /// Of pages read with edits the editor had made by then it is not said: it
    /// may have taken them back since.
    pub(super) fn is_untouched(&self, editor: &DocumentEditor, stream: ObjRef) -> bool {
        Arc::ptr_eq(&self.document, &self.view) && !editor.has_changed(stream)
    }

    /// Whether `editor` has `stream` with the bytes the pages were read with.
    pub(super) fn as_read(&self, editor: &DocumentEditor, stream: ObjRef) -> bool {
        if self.is_current(editor) || self.is_untouched(editor, stream) {
            return true;
        }
        let work = editor.work().map(|work| &**work);
        let was = self.view.stream_decoded_counted(stream, work).ok();
        editor.stream_bytes(stream) == was
    }
}

/// The stream an operation of the interpreter's is of, as it packs one.
pub(super) fn reference(stream: u64) -> ObjRef {
    ObjRef::new((stream >> 16) as u32, stream as u16)
}

/// What a page was read from, which its edits are made in.
pub(super) struct Source {
    pub(super) shared: Arc<Shared>,
    pub(super) page: cos_pages::Page,
    /// Its content as read, and where each of its streams stands in it.
    pub(super) content: cos_pages::Contents,
    /// The interpreter's own objects, whose spans are of that content.
    pub(super) read: Objects,
    /// What the structure tree claims of the pages, as this one was told it.
    claims: OnceLock<Arc<Claims>>,
    /// Its paragraphs, found when they are first asked for, and what each was read
    /// from.
    paragraphs: OnceLock<(Vec<Paragraph>, Vec<Found>)>,
}

impl Source {
    /// What the document's structure tree claims of its pages.
    pub(super) fn claims(&self) -> &Claims {
        self.claims.get_or_init(|| self.shared.claims())
    }

    /// What the form at `path` draws, or for no place at all the page's own
    /// content; `None` where there is no form, or one that was passed over.
    pub(super) fn drawn_by(&self, path: &[usize]) -> Option<&StreamObjects> {
        let mut stream = &self.read.page;
        for place in path {
            let drawn::ObjectKind::Form(form) = &stream.objects.get(*place)?.kind else {
                return None;
            };
            stream = form.content.as_deref()?;
        }
        Some(stream)
    }
}

/// Reads page `index` of `editor` into the objects it draws.
///
/// One view of the editor for one page. For several pages take a [`Reader`],
/// whose view serves them all.
///
/// ```
/// use tinker_pdf::page_objects::{self, ObjectColor, ObjectKind};
/// use tinker_pdf::{Document, DocumentBuilder};
///
/// let mut builder = DocumentBuilder::new();
/// builder.add_page(200.0, 100.0, |page| {
///     page.raw(b"1 0 0 rg 10 20 50 30 re f");
/// });
/// let editor = Document::open(builder.finish())?.editor();
/// let page = page_objects::read(&editor, 0)?;
/// let [rectangle] = page.objects() else {
///     panic!("the page draws one thing");
/// };
/// assert!(matches!(rectangle.kind, ObjectKind::Path { .. }));
/// assert_eq!(rectangle.fill.color, ObjectColor::Rgb([1.0, 0.0, 0.0]));
/// assert_eq!(rectangle.bbox, Some((10.0, 20.0, 60.0, 50.0)));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Errors
///
/// [`ReadError::NoSuchPage`] past the last page, and
/// [`ReadError::Unreadable`] where the editor's document does not read back
/// with its edits.
pub fn read(editor: &DocumentEditor, index: u32) -> Result<PageObjects, ReadError> {
    let reader = Reader::new(editor)?;
    // One page by its index, found without walking the others.
    let page = cos_pages::at_counted(&reader.shared.view, index, reader.shared.work.as_deref());
    match page {
        Some(page) => Ok(reader.objects(page)),
        None => Err(reader.no_such_page(index)),
    }
}

impl Reader {
    /// One view of `editor` as it stands.
    ///
    /// # Errors
    ///
    /// [`ReadError::Unreadable`] where its document does not read back with
    /// its edits.
    pub fn new(editor: &DocumentEditor) -> Result<Reader, ReadError> {
        let view = match editor.work() {
            Some(work) => editor.view_counted(work),
            None => editor.view(),
        }
        .map_err(ReadError::Unreadable)?;
        Ok(Reader {
            shared: Arc::new(Shared {
                document: editor.shared_document(),
                view,
                revision: editor.revision(),
                work: editor.work().cloned(),
                uses: Uses::default(),
                claims: Mutex::default(),
            }),
        })
    }

    /// The pages of `document` as it was opened, which is edited nowhere.
    pub(crate) fn of_document(document: &Arc<CosDocument>) -> Reader {
        Reader {
            shared: Arc::new(Shared {
                document: Arc::clone(document),
                view: Arc::clone(document),
                revision: 0,
                work: None,
                uses: Uses::default(),
                claims: Mutex::default(),
            }),
        }
    }

    /// The objects `page` draws, `resources` saying what the names in its content stand for:
    /// what shows of each is as much as its clips let through, past the sides of the page too.
    pub(crate) fn uncropped(
        &self,
        page: &cos_pages::Page,
        resources: &Arc<PageResources>,
    ) -> PageObjects {
        self.objects_within(page.clone(), resources, EVERYWHERE)
    }

    /// How many pages there are.
    #[must_use]
    pub fn page_count(&self) -> u32 {
        cos_pages::count_counted(&self.shared.view, self.shared.work.as_deref())
    }

    /// Reads page `index` into the objects it draws.
    ///
    /// # Errors
    ///
    /// [`ReadError::NoSuchPage`] past the last page.
    pub fn page(&self, index: u32) -> Result<PageObjects, ReadError> {
        // The count keeps the document's page index, which every lookup after
        // it is one copy out of.
        if index >= self.page_count() {
            return Err(self.no_such_page(index));
        }
        let page = cos_pages::at_counted(&self.shared.view, index, self.shared.work.as_deref());
        match page {
            Some(page) => Ok(self.objects(page)),
            None => Err(self.no_such_page(index)),
        }
    }

    fn no_such_page(&self, page: u32) -> ReadError {
        ReadError::NoSuchPage {
            page,
            pages: self.page_count(),
        }
    }

    /// The objects `page` draws: its content interpreted over the resources a
    /// render of it resolves names in.
    fn objects(&self, page: cos_pages::Page) -> PageObjects {
        let resources = scope_of(&self.shared, &page, self.shared.work.as_ref());
        let crop = page.crop_box;
        self.objects_within(page, &resources, (crop.x0, crop.y0, crop.x1, crop.y1))
    }

    /// The same over `resources`, of a page that shows what is in `crop`.
    fn objects_within(
        &self,
        page: cos_pages::Page,
        resources: &Arc<PageResources>,
        crop: Area,
    ) -> PageObjects {
        let Shared { view, work, .. } = &*self.shared;
        let content = cos_pages::joined_contents(view, &page, work.as_deref());
        let most = crate::limits::of(view).content.max_object_bytes;
        let mut device = ObjectDevice::within(most);
        match work {
            Some(work) => interpret_counted(
                &content.bytes,
                Matrix::IDENTITY,
                &mut device,
                &**resources,
                work,
            ),
            None => interpret(&content.bytes, Matrix::IDENTITY, &mut device, &**resources),
        }
        let read = device.finish();

        let mut tables = Tables {
            crop,
            clips: Vec::new(),
            scopes: Vec::new(),
            hiding: Vec::new(),
        };
        let initial = ObjectColor::Gray(0.0);
        let around = Around {
            clip: None,
            scope: None,
            hidden_by: None,
            fill: &initial,
            stroke: &initial,
        };
        let objects = tables.stream(&read.page, resources, &around);
        PageObjects {
            index: page.index,
            objects,
            clips: tables.clips,
            scopes: tables.scopes,
            source: Arc::new(Source {
                shared: Arc::clone(&self.shared),
                page,
                content,
                read,
                claims: OnceLock::new(),
                paragraphs: OnceLock::new(),
            }),
        }
    }
}

impl fmt::Debug for Reader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Reader").finish_non_exhaustive()
    }
}

/// The resources `page`'s content resolves its names in, as a render of it
/// does, what it reads of them counted into `work` where there is one.
pub(super) fn scope_of(
    shared: &Shared,
    page: &cos_pages::Page,
    work: Option<&Arc<Work>>,
) -> Arc<PageResources> {
    let operation = Operation::new(work.cloned()).reporting_no_glyphs();
    Arc::new(PageResources::new_in(&shared.view, page, None, operation))
}

/// A page read into the objects its content draws.
///
/// The largest picture of a page, wherever it is drawn, and what is drawn under it:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, ImageData};
/// use tinker_pdf::page_objects::{self, ObjectKind};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_image(b"Im", &ImageData::Gray8 { width: 1, height: 1, data: &[90] });
/// # builder.add_page(200.0, 100.0, |page| {
/// #     page.raw(b"0.9 g 10 10 90 80 re f");
/// #     page.image(b"Im", 20.0, 20.0, 60.0, 60.0);
/// #     page.image(b"Im", 120.0, 20.0, 20.0, 20.0);
/// # });
/// # let editor = Document::open(builder.finish())?.editor();
/// let page = page_objects::read(&editor, 0)?;
/// assert_eq!((page.index(), page.kept()), (0, page.drawn()), "all of it is here");
/// let mut pictures = page.walk();
/// pictures.retain(|(_, object)| matches!(object.kind, ObjectKind::Image { .. }));
/// let width = |bbox: Option<(f64, f64, f64, f64)>| bbox.map_or(0.0, |(x0, _, x1, _)| x1 - x0);
/// pictures.sort_by(|one, other| width(other.1.bbox).total_cmp(&width(one.1.bbox)));
/// let (largest, _) = pictures.first().ok_or("it has none")?;
/// assert_eq!(largest.path(), [1]);
/// assert!(page.object(&0.into()).is_some_and(|under| under.fill.light == [230, 230, 230]));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone)]
pub struct PageObjects {
    index: u32,
    objects: Vec<PageObject>,
    clips: Vec<ObjectClip>,
    scopes: Vec<ObjectScope>,
    pub(super) source: Arc<Source>,
}

impl PageObjects {
    /// Which page this is, by its index in the editor it was read from.
    #[must_use]
    pub fn index(&self) -> u32 {
        self.index
    }

    /// What the page's own content draws, in order. What a form draws is
    /// inside the form ([`ObjectKind::Form`]).
    ///
    /// Whether a page is a scan: one picture, and no text but such as nobody sees:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder, ImageData};
    /// use tinker_pdf::page_objects::{self, ObjectKind, TextRenderMode};
    ///
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_base_font(b"F", b"Helvetica");
    /// # builder.add_image(b"Im", &ImageData::Gray8 { width: 1, height: 1, data: &[90] });
    /// # builder.add_page(200.0, 100.0, |page| {
    /// #     page.image(b"Im", 0.0, 0.0, 200.0, 100.0);
    /// #     page.raw(b"BT 3 Tr /F 12 Tf 20 60 Td (Tides) Tj ET");
    /// # });
    /// # let editor = Document::open(builder.finish())?.editor();
    /// let page = page_objects::read(&editor, 0)?;
    /// let mut pictures = 0;
    /// let is_a_scan = page.objects().iter().all(|object| match &object.kind {
    ///     ObjectKind::Image { .. } => std::mem::replace(&mut pictures, 1) == 0,
    ///     ObjectKind::Text(run) => run.render_mode == TextRenderMode::Invisible,
    ///     _ => false,
    /// });
    /// assert!(is_a_scan);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn objects(&self) -> &[PageObject] {
        &self.objects
    }

    /// The object `id` names, or `None` where the page draws none there.
    #[must_use]
    pub fn object(&self, id: &ObjectId) -> Option<&PageObject> {
        let (first, inside) = id.path().split_first()?;
        inside
            .iter()
            .try_fold(self.objects.get(*first)?, |object, place| {
                match &object.kind {
                    ObjectKind::Form { children, .. } => children.get(*place),
                    _ => None,
                }
            })
    }

    /// Every object with its name, in the order drawn, a form before what it
    /// draws.
    #[must_use]
    pub fn walk(&self) -> Vec<(ObjectId, &PageObject)> {
        fn each<'o>(
            objects: &'o [PageObject],
            id: &dyn Fn(usize) -> ObjectId,
            out: &mut Vec<(ObjectId, &'o PageObject)>,
        ) {
            for (place, object) in objects.iter().enumerate() {
                let own = id(place);
                out.push((own.clone(), object));
                if let ObjectKind::Form { children, .. } = &object.kind {
                    each(children, &|place| own.child(place), out);
                }
            }
        }
        let mut out = Vec::new();
        each(&self.objects, &ObjectId::from, &mut out);
        out
    }

    /// The clips anything on the page is drawn under, an object naming the
    /// innermost of its own ([`PageObject::clip`]) and each the one it was
    /// made inside.
    ///
    /// How many shapes a thing is cut by, one inside the other:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder};
    /// use tinker_pdf::page_objects;
    ///
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |page| {
    /// #     page.raw(b"q 10 10 90 80 re W n 20 20 30 30 re W n 0 0 200 100 re f Q");
    /// # });
    /// # let editor = Document::open(builder.finish())?.editor();
    /// let page = page_objects::read(&editor, 0)?;
    /// let around = |clip: &usize| page.clips()[*clip].inside;
    /// let cut_by = std::iter::successors(page.objects()[0].clip, around);
    /// assert_eq!(cut_by.count(), 2);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn clips(&self) -> &[ObjectClip] {
        &self.clips
    }

    /// The marked-content sequences the page's content opens, an object naming
    /// the innermost it stands in ([`PageObject::scope`]) and each the one
    /// around it.
    ///
    /// What a drawing is of, for whoever cannot see it, as its document says it:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder};
    /// use tinker_pdf::page_objects;
    ///
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |page| {
    /// #     page.raw(b"/Span << /Alt (The harbour at low water) >> BDC 0 0 90 90 re f EMC");
    /// # });
    /// # let editor = Document::open(builder.finish())?.editor();
    /// let page = page_objects::read(&editor, 0)?;
    /// let scope = page.objects()[0].scope.ok_or("nothing is said of it")?;
    /// let said = page.scopes()[scope].props.as_ref().and_then(|props| props.alt.as_deref());
    /// assert_eq!(said, Some("The harbour at low water"));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn scopes(&self) -> &[ObjectScope] {
        &self.scopes
    }

    /// The page's text as paragraphs, of what one stream draws each.
    ///
    /// First those of the structure tree, in its order: what each element that holds
    /// text claims. An element inside the lines of another (a span, a link) is part
    /// of it, and text that goes on in another column is another paragraph.
    ///
    /// Then the text no such element claims, which on a page of a document with no
    /// structure tree is all of it, as its lines show it, in the order the region
    /// segmentation has them read in ([`Page::regions`](crate::Page::regions)):
    /// another paragraph begins in another column or block, after a wider step or a
    /// line that ends before it has to, and where a line is indented.
    ///
    /// ```
    /// use tinker_pdf::page_objects;
    /// use tinker_pdf::{Document, DocumentBuilder};
    ///
    /// let mut builder = DocumentBuilder::new();
    /// builder.add_base_font(b"F1", b"Helvetica");
    /// builder.add_page(200.0, 100.0, |page| {
    ///     page.tagged(b"P", |page| {
    ///         page.raw(b"BT /F1 12 Tf 14 TL 20 60 Td (Two lines of) Tj T* (one text.) Tj ET");
    ///     });
    /// });
    /// let editor = Document::open(builder.finish())?.editor();
    /// let page = page_objects::read(&editor, 0)?;
    /// let [paragraph] = page.paragraphs() else {
    ///     panic!("the page has one paragraph");
    /// };
    /// assert_eq!(paragraph.text, "Two lines of one text.");
    /// assert_eq!(paragraph.lines[1].text, "one text.");
    /// assert_eq!(paragraph.lines[1].runs[0].mcid, Some(0));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn paragraphs(&self) -> &[Paragraph] {
        &self.found().0
    }

    /// Its paragraphs, and what each was read from.
    pub(super) fn found(&self) -> &(Vec<Paragraph>, Vec<Found>) {
        let read = || paragraph::paragraphs(self);
        self.source.paragraphs.get_or_init(read)
    }

    /// How many objects the page draws, those of its forms among them.
    #[must_use]
    pub fn drawn(&self) -> usize {
        self.source.read.drawn
    }

    /// How many of them are here: fewer than [`PageObjects::drawn`] only where
    /// they come to more than one page's objects may hold, 64 MiB, and then
    /// the first of them.
    #[must_use]
    pub fn kept(&self) -> usize {
        self.source.read.kept
    }
}

impl fmt::Debug for PageObjects {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PageObjects")
            .field("index", &self.index)
            .field("objects", &self.objects)
            .field("clips", &self.clips)
            .field("scopes", &self.scopes)
            .finish_non_exhaustive()
    }
}

/// The page-wide lists the objects of every stream point into.
struct Tables {
    /// What is on the page at all.
    crop: Area,
    clips: Vec<ObjectClip>,
    scopes: Vec<ObjectScope>,
    /// For each scope the layer that hides what stands in it: its own, or one
    /// around it.
    hiding: Vec<Option<String>>,
}

/// What a stream's objects stand in that the stream did not make.
struct Around<'a> {
    clip: Option<usize>,
    scope: Option<usize>,
    hidden_by: Option<&'a str>,
    fill: &'a ObjectColor,
    stroke: &'a ObjectColor,
}

impl Tables {
    /// The objects of `stream`, whose names `scope` resolves.
    fn stream(
        &mut self,
        stream: &StreamObjects,
        scope: &Arc<PageResources>,
        around: &Around<'_>,
    ) -> Vec<PageObject> {
        // 8.10.2: a form's box is a clip no operator wrote.
        let outermost = match &stream.bbox {
            Some(segments) => {
                let shape = ClipShape::Path {
                    segments: segments.clone(),
                    rule: FillRule::NonZero,
                    form_box: true,
                };
                Some(self.clip(around.clip, shape))
            }
            None => around.clip,
        };
        let first_clip = self.clips.len();
        for clip in &stream.clips {
            let inside = clip.around.map(|at| first_clip + at).or(outermost);
            let shape = match &clip.made_by {
                ClipSource::Path {
                    segments, even_odd, ..
                } => ClipShape::Path {
                    segments: segments.clone(),
                    rule: rule(*even_odd),
                    form_box: false,
                },
                ClipSource::Text(_) => ClipShape::Text,
                ClipSource::Unkept => ClipShape::NotKept,
            };
            self.clip(inside, shape);
        }
        let first_scope = self.scopes.len();
        for opened in &stream.scopes {
            let inside = opened.around.map(|at| first_scope + at).or(around.scope);
            let hides = opened
                .hidden_by
                .clone()
                .or_else(|| self.hiding.get(inside?)?.clone())
                .or_else(|| around.hidden_by.map(str::to_string));
            self.hiding.push(hides);
            self.scopes.push(ObjectScope {
                inside,
                tag: opened.tag.clone(),
                props: opened.props.clone(),
                hidden_by: opened.hidden_by.clone(),
            });
        }
        stream
            .objects
            .iter()
            .map(|object| {
                let place = Around {
                    clip: object.state.clip.map(|at| first_clip + at).or(outermost),
                    scope: object.scope.map(|at| first_scope + at).or(around.scope),
                    ..*around
                };
                self.object(stream, object, scope, &place)
            })
            .collect()
    }

    /// One of `stream`'s objects, `around` it what it stands in.
    fn object(
        &mut self,
        stream: &StreamObjects,
        object: &drawn::Object,
        scope: &Arc<PageResources>,
        around: &Around<'_>,
    ) -> PageObject {
        let state = &object.state.graphics;
        let set_by = &object.state.set_by;
        let fill = fill_paint(
            state,
            written(stream, set_by.fill, state, false, around.fill),
        );
        let stroke = stroke_paint(
            state,
            written(stream, set_by.stroke, state, true, around.stroke),
        );
        let line = vector::line_state(state);
        let placement = array(&state.ctm);
        let own_layer = match &object.kind {
            drawn::ObjectKind::Image(invoked) => invoked.hidden_by.clone(),
            drawn::ObjectKind::Form(form) => form.invoked.hidden_by.clone(),
            _ => None,
        };
        let hidden_by = own_layer
            .or_else(|| self.hiding.get(around.scope?)?.clone())
            .or_else(|| around.hidden_by.map(str::to_string));

        let (kind, bbox) = match &object.kind {
            drawn::ObjectKind::Path(path) => {
                let grow = if path.stroke {
                    vector::page_width(&line, &placement).unwrap_or(0.0) / 2.0
                } else {
                    0.0
                };
                let bbox = vector::points_box(&path.segments)
                    .map(|(x0, y0, x1, y1)| (x0 - grow, y0 - grow, x1 + grow, y1 + grow));
                let kind = ObjectKind::Path {
                    segments: path.segments.clone(),
                    fill: path.fill.map(rule),
                    stroke: path.stroke,
                    clip: path.clip.map(rule),
                };
                (kind, bbox)
            }
            drawn::ObjectKind::Text(run) => {
                let run = text_run(run, state, scope);
                let bbox = run
                    .glyphs
                    .iter()
                    .filter(|glyph| glyph.quad.is_finite())
                    .map(|glyph| glyph.quad.bounds())
                    .reduce(|a, b| (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)));
                (ObjectKind::Text(Box::new(run)), bbox)
            }
            drawn::ObjectKind::Image(invoked) => {
                let kind = ObjectKind::Image {
                    name: invoked.name.clone(),
                    reference: scope.xobject(&invoked.name).map(|(_, reference)| reference),
                };
                (kind, unit_square(&state.ctm))
            }
            drawn::ObjectKind::InlineImage { .. } => {
                (ObjectKind::InlineImage, unit_square(&state.ctm))
            }
            drawn::ObjectKind::Shading { name, .. } => {
                (ObjectKind::Shading { name: name.clone() }, None)
            }
            drawn::ObjectKind::Form(form) => {
                let name = &form.invoked.name;
                let inside = scope.form_resources(name);
                let inside = inside.as_ref().unwrap_or(scope);
                let entered = Around {
                    hidden_by: hidden_by.as_deref(),
                    fill: &fill.color,
                    stroke: &stroke.color,
                    ..*around
                };
                let children = match &form.content {
                    Some(content) => self.stream(content, inside, &entered),
                    None => Vec::new(),
                };
                let kind = ObjectKind::Form {
                    name: name.clone(),
                    reference: scope.xobject(name).map(|(_, reference)| reference),
                    children,
                    passed_over: form.content.is_none(),
                };
                (kind, None)
            }
        };
        // What nothing bounds of its own is bounded by what it is drawn under.
        let bounded = matches!(kind, ObjectKind::Shading { .. } | ObjectKind::Form { .. });
        let let_through = self.let_through(around.clip);
        let visible = if bounded {
            let_through
        } else {
            cut(bbox, let_through)
        };
        PageObject {
            kind,
            matrix: array(&object.state.matrix),
            placement,
            bbox,
            visible,
            fill,
            stroke,
            line,
            blend: vector::blend(state.blend),
            soft_masked: state.soft_masked,
            clip: around.clip,
            scope: around.scope,
            hidden_by,
        }
    }

    /// Adds a clip of `shape` made inside `inside`, and says which it is.
    fn clip(&mut self, inside: Option<usize>, shape: ClipShape) -> usize {
        let around = self.let_through(inside);
        let visible = match &shape {
            ClipShape::Path { segments, .. } => cut(vector::points_box(segments), around),
            ClipShape::Text | ClipShape::NotKept => around,
        };
        self.clips.push(ObjectClip {
            inside,
            shape,
            visible,
        });
        self.clips.len() - 1
    }

    /// The box of what the clip `clip` lets through, or of the page where
    /// there is none.
    fn let_through(&self, clip: Option<usize>) -> Option<Area> {
        match clip {
            Some(clip) => self.clips.get(clip)?.visible,
            None => Some(self.crop),
        }
    }
}

/// What two boxes have in common, an edge or a corner among it.
fn cut(a: Option<Area>, b: Option<Area>) -> Option<Area> {
    let ((a0, b0, a1, b1), (c0, d0, c1, d1)) = (a?, b?);
    let both = (a0.max(c0), b0.max(d0), a1.min(c1), b1.min(d1));
    (both.0 <= both.2 && both.1 <= both.3).then_some(both)
}

/// The box of the unit square under `ctm`, which an image is drawn into
/// (8.9.5); `None` where a corner of it is not finite.
pub(super) fn unit_square(ctm: &Matrix) -> Option<Area> {
    let corner = |(x, y): (f64, f64)| {
        let (x, y) = ctm.apply(x, y);
        PathSegment::LineTo { x, y }
    };
    let corners = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)].map(corner);
    ctm.is_finite()
        .then(|| vector::points_box(&corners))
        .flatten()
}

fn rule(even_odd: bool) -> FillRule {
    if even_odd {
        FillRule::EvenOdd
    } else {
        FillRule::NonZero
    }
}

fn array(m: &Matrix) -> [f64; 6] {
    [m.a, m.b, m.c, m.d, m.e, m.f]
}

/// The run `run`, whose font `scope` resolves.
fn text_run(run: &drawn::TextRun, state: &GraphicsState, scope: &PageResources) -> TextRun {
    let text = &state.text;
    TextRun {
        text: run.text.clone(),
        glyphs: run
            .glyphs
            .iter()
            .map(|glyph| ShownGlyph {
                code: glyph.code,
                text: glyph.text.clone(),
                quad: glyph.em_box(text.size, run.vertical),
            })
            .collect(),
        font: run_font(text.font.as_deref(), scope),
        size: text.size,
        char_spacing: text.char_spacing,
        word_spacing: text.word_spacing,
        horizontal_scale: text.horizontal_scale,
        rise: text.rise,
        render_mode: text.render_mode,
        vertical: run.vertical,
        text_matrix: array(&run.placed),
    }
}

/// The font a run's state names in `scope`.
fn run_font(name: Option<&[u8]>, scope: &PageResources) -> RunFont {
    let found = name.and_then(|name| scope.named_font(name));
    // A graphics state selects a font by reference, under a name of this
    // engine's own where the resources have none for it.
    let named = name.filter(|name| crate::fonts::reserved_reference(name).is_none());
    RunFont {
        name: named.map(<[u8]>::to_vec),
        reference: found.as_ref().and_then(|(_, reference)| *reference),
        base_font: found
            .as_ref()
            .map(|(font, _)| font.base_font().to_string())
            .filter(|base| !base.is_empty()),
        kind: found.map(|(font, _)| font.kind()),
    }
}

/// The colour `state` fills with, or strokes with, as `stream` wrote it by the
/// operators `by`; `inherited` where it set none.
fn written(
    stream: &StreamObjects,
    by: ColourSetBy,
    state: &GraphicsState,
    stroke: bool,
    inherited: &ObjectColor,
) -> ObjectColor {
    let operator = |index: Option<usize>| index.and_then(|index| stream.operators.get(index));
    let Some(set) = operator(by.colour).or_else(|| operator(by.space)) else {
        return inherited.clone();
    };
    let (space, pattern, source, light) = if stroke {
        (
            &state.stroke_space,
            &state.stroke_pattern,
            &state.stroke_source,
            state.stroke_wide,
        )
    } else {
        (
            &state.fill_space,
            &state.fill_pattern,
            &state.fill_source,
            state.fill_wide,
        )
    };
    // The components the colour was resolved from, where it was resolved
    // through the resources; those the operator gave otherwise.
    let components = match source {
        Some(source) => source.components.clone(),
        None => numbers(set),
    };
    match (space, components.as_slice()) {
        (Some(space), _) => ObjectColor::In {
            space: space.clone(),
            components,
            pattern: pattern.clone(),
        },
        (None, [gray]) => ObjectColor::Gray(*gray),
        (None, [r, g, b]) => ObjectColor::Rgb([*r, *g, *b]),
        (None, [c, m, y, k]) => ObjectColor::Cmyk([*c, *m, *y, *k]),
        // An `sc` with any other count and no space to read it in: the light
        // it was taken for.
        (None, _) => ObjectColor::Rgb([light.r, light.g, light.b].map(|v| f64::from(v) / 65535.0)),
    }
}

/// The numbers among an operator's operands.
fn numbers(set: &SetOperator) -> Vec<f64> {
    set.operands
        .iter()
        .filter_map(|token| match token {
            Token::Number(value) => Some(*value),
            _ => None,
        })
        .collect()
}

fn fill_paint(state: &GraphicsState, color: ObjectColor) -> ObjectPaint {
    let paint = vector::fill_paint(state);
    paint_of(paint, color)
}

fn stroke_paint(state: &GraphicsState, color: ObjectColor) -> ObjectPaint {
    let paint = vector::stroke_paint(state);
    paint_of(paint, color)
}

fn paint_of(paint: vector::Paint, color: ObjectColor) -> ObjectPaint {
    ObjectPaint {
        color,
        light: paint.light,
        wide: paint.wide,
        ink: paint.ink,
        family: paint.family,
        alpha: paint.alpha,
    }
}
