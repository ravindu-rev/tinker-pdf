//! A document that goes to its sink page by page as it is built
//! (`docs/design/streaming-open.md`, *Streaming write*).
//!
//! A page is written by what a document written whole writes its pages by, and leaves
//! [`Pages`] behind: its number, the links that lead to what is not there yet, what it drew
//! with each font, and its part of the structure. What is this module's alone is when.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Write};
use std::ops::{Deref, DerefMut, RangeInclusive};
use std::sync::{Arc, Mutex};

use super::scope::Scoped;
use super::structure::Structure;
use super::{DocumentBuilder, EmbeddedWhole, FontNumber, LinkAnnotation, PageBuilder, Target};
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};
use crate::pieces::Pieces;
use crate::store::MutexExt;
use crate::write::{ObjectSet, SinkRefusal, SinkWriter, WriteOptions, Written};

/// What pages drew with each font: what its program is cut down to, and what its codes
/// stand for.
#[derive(Default)]
pub(super) struct PageFonts {
    /// The characters drawn with each simple font.
    pub(super) used: BTreeMap<FontNumber, BTreeSet<char>>,
    /// The glyphs drawn with each composite font, each with the first text it is drawn for
    /// that there is any of.
    pub(super) drawn: BTreeMap<FontNumber, BTreeMap<u16, String>>,
}

impl PageFonts {
    /// Takes what `page` drew.
    pub(super) fn take(&mut self, page: &PageBuilder) {
        for (resource, characters) in &page.used {
            // A page draws nothing in a font it does not name.
            if let Some(font) = page.resources.font(resource) {
                let used = self.used.entry(font).or_default();
                used.extend(characters.iter().copied());
            }
        }
        // The first non-empty text a glyph is drawn with stands, across the document as well
        // as within a page — `/ToUnicode` is one function from code to text and a glyph drawn
        // twice with two meanings has to resolve to one of them.
        for (font, glyphs) in &page.drawn {
            let into = self.drawn.entry(*font).or_default();
            for (id, text) in glyphs {
                let slot = into.entry(*id).or_default();
                if slot.is_empty() && !text.is_empty() {
                    slot.clone_from(text);
                }
            }
        }
    }
}

/// What pages leave behind as they are written, for what is written after them.
#[derive(Default)]
pub(super) struct Pages {
    /// The object of each page there is, by its index: before any is written in a document
    /// that is written whole.
    pub(super) numbers: Pieces<u32>,
    /// How many of them are written.
    pub(super) written: usize,
    /// Whether they are all there will be, so that what is not there now never is.
    pub(super) is_whole: bool,
    pub(super) tree: PageTree,
    pub(super) fonts: PageFonts,
    /// The profile of each output condition pages name, by its digest and how many
    /// components it has, so that pages naming one share one stream; and an ink's
    /// spectral data, which has none.
    pub(super) profiles: BTreeMap<([u8; 32], u32), ObjRef>,
    /// The structure tree's root, where it had to have a number before the pages had theirs.
    pub(super) struct_root: Option<ObjRef>,
    /// The element around every page's outermost ones, once an element is written.
    pub(super) document: Option<ObjRef>,
    pub(super) structure: Structure,
    pub(super) keys: ParentKeys,
    /// The first page that has no part in the structure.
    pub(super) untagged: Option<usize>,
    /// The links that are not written yet, by what they wait for.
    waiting: BTreeMap<Awaited, Vec<Waiting>>,
    /// What some of them wait for and is there.
    arrived: Vec<Awaited>,
    /// The `/Annots` that wait with a link, each by its page.
    lists: BTreeMap<usize, List>,
}

/// What a link waits for that is not there yet.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Awaited {
    /// A page, by its index.
    Page(u32),
    /// A destination of this name.
    Name(Vec<u8>),
    /// A place of this number.
    Place(Scoped),
    /// An element of this key.
    Element(Scoped),
}

/// A link of a page, to be written.
struct Waiting {
    page: usize,
    /// Its place among the page's links.
    index: usize,
    link: LinkAnnotation,
    /// Its number, for one that is written whatever comes.
    at: Option<ObjRef>,
}

/// The `/Annots` of a page that has a link which may come to nothing: an object of its own,
/// since the page is written before that is known.
struct List {
    at: ObjRef,
    links: Vec<Option<ObjRef>>,
    /// How many of the links are waited for.
    waits: usize,
}

impl Pages {
    /// Those of a document that is written whole.
    pub(super) fn whole() -> Pages {
        Pages {
            is_whole: true,
            tree: PageTree::flat(),
            ..Pages::default()
        }
    }

    /// The object of page `index`, where the page is there.
    pub(super) fn page(&self, index: usize) -> Option<ObjRef> {
        let num = self.numbers.get(index)?;
        Some(ObjRef::new(num, 0))
    }

    /// What names page `index` in another object.
    pub(super) fn object(&self, index: usize) -> Object {
        self.page(index).map_or(Object::Null, Object::Ref)
    }

    /// Notes that `what` is there now, where a link waits for it.
    fn arrives(&mut self, what: Awaited) {
        if self.waiting.contains_key(&what) {
            self.arrived.push(what);
        }
    }

    fn wait(&mut self, what: Awaited, link: Waiting) {
        self.waiting.entry(what).or_default().push(link);
    }

    /// The names that links which are not written yet lead to.
    fn awaited_names(&self) -> impl Iterator<Item = &[u8]> {
        let waiting = self.waiting.values().flatten();
        waiting.filter_map(|waiting| waiting.link.target.name())
    }
}

/// What the keys of the `/ParentTree` (14.7.4.4) are of.
#[derive(Default)]
pub(super) struct ParentKeys {
    /// Each by its key.
    pub(super) list: Pieces<Keyed>,
    keys: BTreeMap<Keyed, i64>,
}

/// What a structure tree has a key for.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Keyed {
    /// The marked content of a page.
    Page(usize),
    /// The link at a place among those of a page.
    Link(usize, usize),
    /// Either, by the object that is the entry of its key: the array of the elements that
    /// have the marked content, or the element that has the link.
    Is(ObjRef),
}

impl ParentKeys {
    /// The key of `what`, which is the next there is where it has none yet.
    pub(super) fn of(&mut self, what: Keyed) -> i64 {
        match self.keys.get(&what) {
            Some(key) => *key,
            None => {
                let key = self.next(what);
                self.keys.insert(what, key);
                key
            }
        }
    }

    /// The next key there is, which is of `what`.
    pub(super) fn next(&mut self, what: Keyed) -> i64 {
        self.list.push(what);
        i64::try_from(self.list.len() - 1).unwrap_or(i64::MAX)
    }
}

/// How many objects are many ([`DocumentBuilder::flush_many`]).
const MANY: usize = 1 << 10;

/// How many kids a node of the page tree has where it is not known how many pages come.
const FAN: usize = 32;

/// The page tree (7.7.3) as pages come. Its root is object 2, which is there from the
/// start, and takes the first of them itself; those after go into subtrees of it, first of
/// one level, then of two, and so on, as many of each as the root took pages, so that what
/// is open at any time is a node a level.
pub(super) struct PageTree {
    pub(super) root: PageNode,
    /// The nodes that are open under it, each a kid of the one before.
    open: Vec<PageNode>,
    /// How many kids each has.
    fan: usize,
}

/// A node of the page tree.
pub(super) struct PageNode {
    pub(super) at: ObjRef,
    kids: Vec<u32>,
    /// How many pages there are under it.
    count: i64,
}

impl Default for PageTree {
    fn default() -> PageTree {
        PageTree {
            root: PageNode::new(ObjRef::new(2, 0)),
            open: Vec::new(),
            fan: FAN,
        }
    }
}

impl PageTree {
    /// One whose root takes every page there is.
    fn flat() -> PageTree {
        PageTree {
            fan: usize::MAX,
            ..PageTree::default()
        }
    }

    /// The node the next page is a kid of, which takes its number from `number` where it is
    /// a new one.
    pub(super) fn parent(&mut self, mut number: impl FnMut() -> ObjRef) -> ObjRef {
        let levels = self.root.kids.len() / self.fan;
        while self.open.len() < levels {
            self.open.push(PageNode::new(number()));
        }
        self.open.last().unwrap_or(&self.root).at
    }

    /// Adds `page` to that node.
    pub(super) fn add(&mut self, page: ObjRef) {
        self.open.last_mut().unwrap_or(&mut self.root).take(page, 1);
    }

    /// Takes the last of the open nodes out where it is full, with the one it is a kid of.
    pub(super) fn full(&mut self) -> Option<(PageNode, ObjRef)> {
        let is_full = self.open.last()?.kids.len() >= self.fan;
        is_full.then(|| self.last()).flatten()
    }

    /// Takes the last of the open nodes out as it is, with the one it is a kid of.
    pub(super) fn last(&mut self) -> Option<(PageNode, ObjRef)> {
        let node = self.open.pop()?;
        let parent = self.open.last_mut().unwrap_or(&mut self.root);
        parent.take(node.at, node.count);
        Some((node, parent.at))
    }
}

impl PageNode {
    fn new(at: ObjRef) -> PageNode {
        PageNode {
            at,
            kids: Vec::new(),
            count: 0,
        }
    }

    fn take(&mut self, kid: ObjRef, count: i64) {
        self.kids.push(kid.num);
        self.count = self.count.saturating_add(count);
    }
}

/// Where a streamed document goes, and what its pages left behind.
pub(super) struct Stream {
    /// Behind a lock that only its owner takes: a builder is shared between threads as any
    /// value is, and a sink need not be.
    out: Mutex<Out>,
    pub(super) pages: Pages,
    /// What was written and not taken, where the caller takes it.
    parts: Option<Arc<Mutex<Option<Vec<u8>>>>>,
    /// How many objects the builder held as each page ended.
    #[cfg(test)]
    held: Vec<usize>,
}

struct Out {
    /// `None` once the sink failed.
    writer: Option<SinkWriter<Box<dyn Write + Send>>>,
    /// What it failed with.
    error: Option<io::Error>,
}

impl Stream {
    fn write(&mut self, objects: &ObjectSet) {
        let mut out = self.out.lock_safe();
        let Some(writer) = &mut out.writer else {
            return;
        };
        let objects = objects.iter().map(|(num, object)| (*num, object));
        let objects: Vec<(u32, &Written)> = objects.collect();
        if let Err(error) = writer.write_all(&objects) {
            *out = Out {
                writer: None,
                error: Some(error),
            };
        }
    }

    /// Ends the file with `trailer`.
    fn finish(self, trailer: &Dict) -> io::Result<()> {
        let mut out = self.out.lock_safe();
        match (out.writer.take(), out.error.take()) {
            (Some(writer), _) => writer.finish(trailer).map(drop),
            (None, Some(error)) => Err(error),
            (None, None) => Err(is_elsewhere()),
        }
    }
}

/// What is in `parts`, which is empty then.
fn written(parts: &Arc<Mutex<Option<Vec<u8>>>>) -> Vec<u8> {
    parts
        .lock_safe()
        .as_mut()
        .map(std::mem::take)
        .unwrap_or_default()
}

/// What a call finds that has the sink of a builder without the builder.
fn is_elsewhere() -> io::Error {
    io::Error::other("the document was taken out of the builder that has its sink")
}

/// The sink as the writer has it, until its owner has it back.
struct Lent<W>(Arc<Mutex<Option<W>>>);

impl<W: Write> Write for Lent<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        match &mut *self.0.lock_safe() {
            Some(sink) => sink.write(bytes),
            None => Err(is_elsewhere()),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match &mut *self.0.lock_safe() {
            Some(sink) => sink.flush(),
            None => Err(is_elsewhere()),
        }
    }
}

/// A document that goes to its sink as it is built ([`DocumentBuilder::stream_to`]): used
/// as the [`DocumentBuilder`] it was made of is, which it stands for, and ended by
/// [`StreamedBuilder::finish`].
///
/// A page is written as it is added, and nothing of it is kept but what a later one may
/// need. A sink that fails is given nothing more: pages are taken and let go, and
/// [`StreamedBuilder::finish`] says what went wrong, or [`StreamedBuilder::error`] before
/// that. One that is let go of unfinished leaves its sink with what was written, which has
/// no end and is no document.
///
/// A long list that goes to a disk that may fill up, and is not made to its end for nothing:
///
/// ```
/// use std::io::{self, Write};
/// use tinker_pdf_cos::{DocumentBuilder, StreamedBuilder, WriteOptions};
///
/// struct Disk {
///     room: usize,
/// }
///
/// impl Write for Disk {
///     fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
///         self.room = self.room.checked_sub(bytes.len()).ok_or(io::ErrorKind::StorageFull)?;
///         Ok(bytes.len())
///     }
///
///     fn flush(&mut self) -> io::Result<()> {
///         Ok(())
///     }
/// }
///
/// let options = WriteOptions::default();
/// let mut list: StreamedBuilder<Disk> =
///     DocumentBuilder::new().stream_to(Disk { room: 4_000 }, &options)?;
/// let mut pages = 0;
/// while list.error().is_none() && pages < 10_000 {
///     list.add_page(200.0, 100.0, |page| page.raw(b"0 0 100 50 re f"));
///     pages += 1;
/// }
/// assert!(pages < 100);
/// assert_eq!(list.error(), Some(io::ErrorKind::StorageFull));
/// assert!(list.finish().is_err());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[must_use = "the document has no end until `finish` writes it"]
pub struct StreamedBuilder<W> {
    builder: DocumentBuilder,
    sink: Arc<Mutex<Option<W>>>,
}

impl<W> Deref for StreamedBuilder<W> {
    type Target = DocumentBuilder;

    fn deref(&self) -> &DocumentBuilder {
        &self.builder
    }
}

impl<W> DerefMut for StreamedBuilder<W> {
    fn deref_mut(&mut self) -> &mut DocumentBuilder {
        &mut self.builder
    }
}

impl<W> StreamedBuilder<W> {
    /// How the sink failed, where it did: a document that takes long to build need not be
    /// built to its end for that.
    #[must_use]
    pub fn error(&self) -> Option<io::ErrorKind> {
        self.builder.sink_error()
    }

    /// Writes what is left of the document — the fonts, the structure, the root of the page
    /// tree, the catalog and the table of where every object is — and gives back the sink,
    /// flushed.
    ///
    /// # Errors
    /// The first the sink gave, at whichever page; and [`io::ErrorKind::Other`] where the
    /// builder this stands for was replaced by another.
    pub fn finish(self) -> io::Result<W> {
        self.finish_reporting().map(|(sink, _)| sink)
    }

    /// The same, with every font whose whole program was embedded because a subset could
    /// not be built, as [`DocumentBuilder::finish_reporting`] has them.
    ///
    /// A mark that the font has no glyph for:
    ///
    /// ```
    /// # use tinker_pdf_cos::{DocumentBuilder, SubsetRefusal, WriteOptions};
    /// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
    /// # let program = std::fs::read(path)?;
    /// let mut builder = DocumentBuilder::new();
    /// builder.add_embedded_font(b"F", b"TwoColours", &program);
    /// let mut list = builder.stream_to(Vec::new(), &WriteOptions::default())?;
    /// list.add_page(200.0, 100.0, |page| page.text(b"F", 12.0, 20.0, 40.0, "?"));
    /// let (file, whole) = list.finish_reporting()?;
    /// assert!(file.ends_with(b"%%EOF\n"));
    /// assert_eq!(whole[0].reason, SubsetRefusal::NoGlyphResolved); // It has an A and a space.
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    /// Those of [`StreamedBuilder::finish`].
    pub fn finish_reporting(mut self) -> io::Result<(W, Vec<EmbeddedWhole>)> {
        self.builder.end_stream()?;
        let sink = self.sink.lock_safe().take().ok_or_else(is_elsewhere)?;
        Ok((sink, std::mem::take(&mut self.builder.embedded_whole)))
    }
}

impl DocumentBuilder {
    /// Writes the document to `sink` as it is built, page by page, instead of at once at its
    /// end: with the pages it has already, and each that comes as it is added. What is held
    /// in memory is then what the pages share, however many there are.
    ///
    /// The file draws, reads and validates as the one [`DocumentBuilder::finish`] returns
    /// does, with its objects in another order and under other numbers. A few things are held
    /// to the end, since they are not finished before it: the fonts, which are cut down to
    /// what was drawn with them; the structure of a tagged document, but for the elements
    /// that are ended before ([`DocumentBuilder::end_elements`]); and a link to a page that
    /// is not there yet, until that is.
    ///
    /// `options` say how objects are written, but for the version, which is the one the
    /// document is built for.
    ///
    /// ```
    /// use tinker_pdf_cos::write::WriteOptions;
    /// use tinker_pdf_cos::{pages, CosDocument, DocumentBuilder};
    ///
    /// let mut builder = DocumentBuilder::new();
    /// builder.add_base_font(b"F", b"Helvetica");
    /// let options = WriteOptions {
    ///     compress: true,
    ///     ..WriteOptions::default()
    /// };
    /// // Any `std::io::Write` will do; a vector holds the file, as a file would not.
    /// let mut builder = builder.stream_to(Vec::new(), &options)?;
    /// for number in 1..=40 {
    ///     builder.add_page(200.0, 100.0, |page| {
    ///         page.text(b"F", 12.0, 20.0, 40.0, &format!("Page {number}"));
    ///     });
    /// }
    /// let file = builder.finish()?;
    /// assert_eq!(pages::count(&CosDocument::open(file)?), 40);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    /// What in `options` takes the whole of a document ([`SinkRefusal::of`] says so
    /// beforehand), and [`SinkRefusal::Streamed`] for a document that goes to a sink already.
    /// The document is let go of, and the sink is given nothing.
    pub fn stream_to<W: Write + Send + 'static>(
        mut self,
        sink: W,
        options: &WriteOptions,
    ) -> Result<StreamedBuilder<W>, SinkRefusal> {
        let sink = self.begin_stream(sink, options)?;
        Ok(StreamedBuilder {
            builder: self,
            sink,
        })
    }

    /// Writes the document as it is built, as [`DocumentBuilder::stream_to`] does, for a caller
    /// that takes what is written as it comes ([`DocumentBuilder::take_written`]) and has no
    /// sink to give: the builder goes on being the one there is, and
    /// [`DocumentBuilder::finish`] has the rest of the file.
    ///
    /// ```
    /// use tinker_pdf_cos::write::WriteOptions;
    /// use tinker_pdf_cos::{pages, CosDocument, DocumentBuilder};
    ///
    /// let mut builder = DocumentBuilder::new();
    /// builder.stream_by_parts(&WriteOptions::default())?;
    /// let mut file = Vec::new();
    /// for _ in 1..=40 {
    ///     builder.add_page(200.0, 100.0, |page| page.raw(b"0 0 100 50 re f"));
    ///     // To where the file goes, for one.
    ///     file.extend(builder.take_written());
    /// }
    /// file.extend(builder.finish());
    /// assert_eq!(pages::count(&CosDocument::open(file)?), 40);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    /// [`DocumentBuilder::stream_to`]'s, and the document goes on as it was.
    pub fn stream_by_parts(&mut self, options: &WriteOptions) -> Result<(), SinkRefusal> {
        let parts = self.begin_stream(Vec::new(), options)?;
        if let Some(stream) = &mut self.stream {
            stream.parts = Some(parts);
        }
        Ok(())
    }

    /// What of a document that is written by parts ([`DocumentBuilder::stream_by_parts`]) was
    /// written since this was last asked: the next bytes of the file, which are here no more.
    /// Nothing of any other.
    #[must_use = "the bytes are part of the file, and here no more"]
    pub fn take_written(&mut self) -> Vec<u8> {
        let parts = self
            .stream
            .as_ref()
            .and_then(|stream| stream.parts.as_ref());
        parts.map_or_else(Vec::new, written)
    }

    /// Has the document go to `sink` from here on, with the pages there are.
    fn begin_stream<W: Write + Send + 'static>(
        &mut self,
        sink: W,
        options: &WriteOptions,
    ) -> Result<Arc<Mutex<Option<W>>>, SinkRefusal> {
        if self.stream.is_some() {
            return Err(SinkRefusal::Streamed);
        }
        let options = WriteOptions {
            version: self.declared_version(),
            ..options.clone()
        };
        let sink = Arc::new(Mutex::new(Some(sink)));
        let lent: Box<dyn Write + Send> = Box::new(Lent(Arc::clone(&sink)));
        let writer = SinkWriter::new(lent, &options, Arc::clone(&self.names))?;
        self.stream = Some(Box::new(Stream {
            out: Mutex::new(Out {
                writer: Some(writer),
                error: None,
            }),
            pages: Pages::default(),
            parts: None,
            #[cfg(test)]
            held: Vec::new(),
        }));
        // The writer finds nothing by looking for it, and what comes from here on is copied
        // so ([`crate::copy::CopyInto::looks_up`]).
        self.objects.state_filters(&self.names);
        let pages = std::mem::take(&mut self.pages);
        self.stream_pages(pages);
        self.flush();
        Ok(sink)
    }

    /// Ends a document that is streamed, and has the rest of the bytes of one whose caller
    /// takes them.
    pub(super) fn rest_of_stream(&mut self) -> Vec<u8> {
        let parts = self.stream.as_mut().and_then(|stream| stream.parts.take());
        // What a sink answers is for whoever has it to ask, and memory answers nothing.
        let _ = self.end_stream();
        parts.as_ref().map_or_else(Vec::new, written)
    }

    /// How the sink of a document that goes to one failed, where it did
    /// ([`StreamedBuilder::error`]). `None` for one that goes to none.
    ///
    /// What a function that is handed a builder to draw on goes by, wherever its pages go:
    ///
    /// ```
    /// # use tinker_pdf_cos::DocumentBuilder;
    /// fn fill(builder: &mut DocumentBuilder, pages: usize) -> std::io::Result<()> {
    ///     for _ in 0..pages {
    ///         builder.add_page(200.0, 100.0, |page| page.raw(b"0 0 100 50 re f"));
    ///         if let Some(error) = builder.sink_error() {
    ///             return Err(error.into());
    ///         }
    ///     }
    ///     Ok(())
    /// }
    ///
    /// let mut builder = DocumentBuilder::new();
    /// assert!(fill(&mut builder, 3).is_ok() && builder.sink_error().is_none());
    /// ```
    #[must_use]
    pub fn sink_error(&self) -> Option<io::ErrorKind> {
        let out = self.stream.as_ref()?.out.lock_safe();
        out.error.as_ref().map(io::Error::kind)
    }

    /// Writes each of `pages` to the sink, and lets go of it.
    pub(super) fn stream_pages(&mut self, pages: Vec<PageBuilder>) {
        let Some(stream) = &mut self.stream else {
            self.pages.extend(pages);
            return;
        };
        let mut to = std::mem::take(&mut stream.pages);
        for page in pages {
            to.fonts.take(&page);
            self.write_pages(vec![page], &mut to);
            self.write_arrived(&mut to);
            #[cfg(test)]
            self.note_held(&to);
            self.flush();
        }
        if let Some(stream) = &mut self.stream {
            stream.pages = to;
        }
    }

    /// Hands every object there is to the sink, where the document has one.
    pub(super) fn flush(&mut self) {
        let Some(stream) = &mut self.stream else {
            return;
        };
        if !self.objects.is_empty() {
            let mut objects = std::mem::take(&mut self.objects);
            objects.round_reals();
            stream.write(&objects);
        }
    }

    /// Writes what is left of a streamed document, and ends the file.
    pub(super) fn end_stream(&mut self) -> io::Result<()> {
        let Some(stream) = &mut self.stream else {
            return Err(is_elsewhere());
        };
        let mut to = std::mem::take(&mut stream.pages);
        to.is_whole = true;
        for link in std::mem::take(&mut to.waiting).into_values().flatten() {
            self.write_waiting(link, &mut to);
        }
        self.flush();
        self.write_fonts(std::mem::take(&mut to.fonts));
        let trailer = self.write_document(to);
        self.flush();
        match self.stream.take() {
            Some(stream) => stream.finish(&trailer),
            None => Err(is_elsewhere()),
        }
    }

    /// Hands the objects to the sink where there are many of them, as there are of a
    /// structure.
    pub(super) fn flush_many(&mut self) {
        if self.objects.len() >= MANY {
            self.flush();
        }
    }

    /// Notes that a destination of this name is there now.
    pub(super) fn note_destination(&mut self, name: &[u8]) {
        if let Some(stream) = &mut self.stream {
            stream.pages.arrives(Awaited::Name(name.to_vec()));
        }
    }

    /// Notes that a place is said ([`DocumentBuilder::put_place`]).
    pub(super) fn note_place(&mut self, place: Scoped) {
        if let Some(stream) = &mut self.stream {
            stream.pages.arrives(Awaited::Place(place));
        }
    }

    /// How many pages there are.
    #[doc(hidden)]
    #[must_use]
    pub fn pages_there(&self) -> usize {
        let streamed = self.stream.as_ref();
        self.pages.len() + streamed.map_or(0, |stream| stream.pages.numbers.len())
    }

    /// Whether `name` leads to one of the first `pages` pages.
    pub(super) fn resolves(&self, name: &[u8], pages: usize) -> bool {
        let destination = self.destinations.get(name);
        destination.is_some_and(|(index, _)| (*index as usize) < pages)
    }

    /// The names that links of the pages lead to: of a document that is streamed, those that
    /// are not written, which every one that leads nowhere is among.
    pub(super) fn linked_names(&self) -> impl Iterator<Item = &[u8]> {
        let links = self.pages.iter().flat_map(|page| page.links.iter());
        let named = links.filter_map(|link| link.target.name());
        let streamed = self.stream.iter();
        named.chain(streamed.flat_map(|stream| stream.pages.awaited_names()))
    }

    /// Takes the part `page`, which is the one at `at`, has in the structure, and gives the
    /// key of its marked content.
    pub(super) fn take_structure(
        &mut self,
        at: usize,
        page: &mut PageBuilder,
        to: &mut Pages,
    ) -> Option<i64> {
        if page.tag_roots.is_empty() {
            to.untagged.get_or_insert(at);
        }
        let (key, came) = self.fold_structure(at, page, to);
        for key in came {
            to.arrives(Awaited::Element(key));
        }
        key
    }

    /// The first page that has no part in the structure.
    pub(super) fn untagged(&self) -> Option<usize> {
        let streamed = self.stream.as_ref();
        let held = || self.pages.iter().position(|page| page.tag_roots.is_empty());
        streamed.map_or_else(held, |stream| stream.pages.untagged)
    }

    /// Gives a number to each of the `count` pages after those that are written.
    pub(super) fn number_pages(&mut self, count: usize, to: &mut Pages) {
        let there = to.numbers.len() - to.written;
        for _ in there..count {
            let index = u32::try_from(to.numbers.len()).unwrap_or(u32::MAX);
            to.numbers.push(self.allocate().num);
            to.arrives(Awaited::Page(index));
        }
    }

    /// Whether `link` is written: one that leads to a name or a place with no page behind it
    /// is not ([`Target`]).
    pub(super) fn leads(&self, link: &LinkAnnotation, to: &Pages) -> bool {
        let pages = to.numbers.len();
        match &link.target {
            Target::Named(name) => self.resolves(name, pages),
            Target::Place(place) => {
                let place = self.places.get(place);
                place.is_some_and(|(index, _)| (*index as usize) < pages)
            }
            Target::Page { .. } | Target::Uri(_) => true,
        }
    }

    /// What `link` waits for before it can be written, where anything can still come.
    fn awaited(&self, waiting: &Waiting, to: &Pages) -> Option<Awaited> {
        if to.is_whole {
            return None;
        }
        let link = &waiting.link;
        let index = match &link.target {
            Target::Uri(_) => None,
            Target::Page { index, .. } => Some(*index),
            Target::Named(name) => match self.destinations.get(name) {
                Some((index, _)) => Some(*index),
                None => return Some(Awaited::Name(name.clone())),
            },
            Target::Place(place) => match self.places.get(place) {
                Some((index, _)) => Some(*index),
                None => return Some(Awaited::Place(*place)),
            },
        };
        if let Some(index) = index.filter(|index| to.page(*index as usize).is_none()) {
            return Some(Awaited::Page(index));
        }
        let is_held = to.structure.holds((waiting.page, waiting.index));
        let key = link.owner.filter(|_| !is_held)?;
        Some(Awaited::Element(key))
    }

    /// Writes the links of page `at`, but for those that wait, and gives what the page has
    /// for `/Annots` (12.5.2): nothing where it has none, since an empty array is a statement
    /// where its absence is not, the same rule `/CropBox` follows.
    pub(super) fn write_links(
        &mut self,
        at: usize,
        links: Vec<LinkAnnotation>,
        to: &mut Pages,
    ) -> Option<Object> {
        let mut listed = Vec::with_capacity(links.len());
        let mut waits = 0;
        for (index, link) in links.into_iter().enumerate() {
            let may_dangle = matches!(link.target, Target::Named(_) | Target::Place(_));
            let mut link = Waiting {
                page: at,
                index,
                link,
                at: None,
            };
            let Some(awaited) = self.awaited(&link, to) else {
                listed.push(self.write_link(link, to));
                continue;
            };
            if may_dangle && !matches!(awaited, Awaited::Element(_)) {
                waits += 1;
                to.structure.unsettle((at, index));
            } else {
                let number = self.allocate();
                link.at = Some(number);
                to.structure.annotations.insert((at, index), number);
            }
            listed.push(link.at);
            to.wait(awaited, link);
        }
        if waits == 0 {
            return annots(&listed);
        }
        let list = List {
            at: self.allocate(),
            links: listed,
            waits,
        };
        let reference = Object::Ref(list.at);
        to.lists.insert(at, list);
        Some(reference)
    }

    /// Writes `link` as an annotation, and gives the number it has; and with it the element
    /// it belongs to, where that waited for it and is all there.
    fn write_link(&mut self, link: Waiting, to: &mut Pages) -> Option<ObjRef> {
        let at = (link.page, link.index);
        let written = self.write_annotation(link, to);
        self.write_settled(at, to);
        written
    }

    /// Writes `link` as an annotation (12.5.6.5), and gives the number it has.
    fn write_annotation(&mut self, waiting: Waiting, to: &mut Pages) -> Option<ObjRef> {
        let Waiting {
            page,
            index,
            link,
            at,
        } = waiting;
        // A dangling name is refused whole: see `Target`.
        if !self.leads(&link, to) {
            return None;
        }
        let mut annot = Dict::new();
        annot.insert(Name::TYPE, Object::Name(self.names.intern(b"Annot")));
        annot.insert(
            self.names.intern(b"Subtype"),
            Object::Name(self.names.intern(b"Link")),
        );
        annot.insert(
            self.names.intern(b"Rect"),
            Object::Array(link.rect.iter().map(|v| Object::Real(*v)).collect()),
        );
        annot.insert(self.names.intern(b"Border"), crate::dest::no_border());
        // 12.5.3 bit position 3: an annotation without it exists on
        // screen and not on paper, which is `edit::annot`'s rule for
        // every annotation it builds and is this one's too.
        annot.insert(self.names.intern(b"F"), Object::Int(4));
        let page_at = |index: u32| to.page(index as usize);
        let place = match &link.target {
            Target::Place(place) => self.places.get(place),
            _ => None,
        };
        let place = place.map(|(index, view)| Target::Page {
            index: *index,
            view: *view,
        });
        let target = place.as_ref().unwrap_or(&link.target);
        target.write(&self.names, &page_at, &|_| true, &mut annot);
        // 14.7.4.4: an annotation that is a content item in its own
        // right finds its element through its own key.
        let is_held = to.structure.holds((page, index));
        if is_held {
            let key = match to.structure.holder((page, index)) {
                Some(element) => to.keys.next(Keyed::Is(element)),
                None => to.keys.of(Keyed::Link(page, index)),
            };
            annot.insert(self.names.intern(b"StructParent"), Object::Int(key));
        }
        // ISO 32000-2 14.13: the files associated with the annotation.
        if !link.files.is_empty() {
            let af = self.write_associated_files(&link.files);
            annot.insert(self.names.intern(b"AF"), af);
        }

        let annot_ref = at.unwrap_or_else(|| self.allocate());
        self.objects.insert(annot_ref.num, Object::Dict(annot));
        // One that waited has had its number noted, and what it belongs to may be written
        // with it already.
        if is_held && at.is_none() {
            to.structure.annotations.insert((page, index), annot_ref);
        } else if !is_held {
            to.structure.annotations.remove(&(page, index));
        }
        Some(annot_ref)
    }

    /// Writes every link that waits for an element of one of `keys`, which is not to come.
    pub(super) fn write_disowned(&mut self, keys: &RangeInclusive<Scoped>, to: &mut Pages) {
        let keys = Awaited::Element(*keys.start())..=Awaited::Element(*keys.end());
        while let Some((what, _)) = to.waiting.range(keys.clone()).next() {
            let what = what.clone();
            for link in to.waiting.remove(&what).unwrap_or_default() {
                self.write_waiting(link, to);
            }
        }
    }

    /// Writes every link that waited for what is there now, unless there is more it waits
    /// for.
    fn write_arrived(&mut self, to: &mut Pages) {
        for what in std::mem::take(&mut to.arrived) {
            for link in to.waiting.remove(&what).unwrap_or_default() {
                match self.awaited(&link, to) {
                    Some(next) => to.wait(next, link),
                    None => self.write_waiting(link, to),
                }
            }
        }
    }

    /// Writes a link that waited, and its page's `/Annots` where that did with it and it is
    /// the last.
    fn write_waiting(&mut self, link: Waiting, to: &mut Pages) {
        let (page, index, is_listed) = (link.page, link.index, link.at.is_some());
        let written = self.write_link(link, to);
        if is_listed {
            return;
        }
        let Some(list) = to.lists.get_mut(&page) else {
            return;
        };
        if let Some(slot) = list.links.get_mut(index) {
            *slot = written;
        }
        list.waits = list.waits.saturating_sub(1);
        if list.waits == 0 {
            let links = annots(&list.links).unwrap_or_else(|| Object::Array(Vec::new()));
            self.objects.insert(list.at.num, links);
            to.lists.remove(&page);
        }
    }

    /// Writes a node of the page tree, which `parent` has among its kids unless it is the
    /// root.
    pub(super) fn write_page_node(&mut self, node: &PageNode, parent: Option<ObjRef>) {
        let mut tree = Dict::new();
        tree.insert(Name::TYPE, Object::Name(self.names.intern(b"Pages")));
        if let Some(parent) = parent {
            tree.insert(Name::PARENT, Object::Ref(parent));
        }
        let kids = node
            .kids
            .iter()
            .map(|num| Object::Ref(ObjRef::new(*num, 0)));
        tree.insert(Name::KIDS, Object::Array(kids.collect()));
        tree.insert(Name::COUNT, Object::Int(node.count));
        self.objects.insert(node.at.num, Object::Dict(tree));
    }

    /// Notes how many objects there are as a page ends: those of its own and those the pages
    /// share that are not written yet, links that wait and elements of the structure among
    /// them.
    #[cfg(test)]
    fn note_held(&mut self, to: &Pages) {
        let waiting: usize = to.waiting.values().map(Vec::len).sum();
        let held = self.objects.len() + waiting + to.lists.len() + to.structure.open();
        if let Some(stream) = &mut self.stream {
            stream.held.push(held);
        }
    }
}

/// The array of those of `links` that are written, where any is.
fn annots(links: &[Option<ObjRef>]) -> Option<Object> {
    let links: Vec<Object> = links.iter().flatten().map(|r| Object::Ref(*r)).collect();
    (!links.is_empty()).then_some(Object::Array(links))
}

#[cfg(test)]
impl DocumentBuilder {
    /// Lets go of every object there is, as a sink that has them does.
    pub(crate) fn forget(&mut self) {
        self.objects = ObjectSet::new();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::{ImageData, Tag};
    use crate::dest::DestKind;
    use crate::validate::DefectKind;
    use crate::written_support::{authored, expecting, Expected};

    fn streamed(builder: DocumentBuilder) -> StreamedBuilder<Vec<u8>> {
        let options = WriteOptions::default();
        builder
            .stream_to(Vec::new(), &options)
            .expect("nothing is refused")
    }

    /// How many objects the builder held as each page ended.
    fn held(builder: &DocumentBuilder) -> Vec<usize> {
        let stream = builder.stream.as_ref();
        stream.map(|stream| stream.held.clone()).unwrap_or_default()
    }

    /// **A page leaves the builder as it is added**: of a document whose pages each have an
    /// image and links of their own, the builder holds as many objects at the end of the
    /// last as at the end of the first, which are those of the page it ends; none once the
    /// page is added; and of a link that leads forward the one, until its page is there.
    #[test]
    fn a_page_leaves_the_builder_as_it_is_added() {
        const PAGES: u32 = 3 * FAN as u32 * FAN as u32;
        let mut builder = DocumentBuilder::new();
        builder.add_base_font(b"F", b"Helvetica");
        let mut builder = streamed(builder);
        for page in 0..PAGES {
            let grey = u8::try_from(page % 251).unwrap_or(0);
            builder.clear_image_resources();
            let image = ImageData::Gray8 {
                width: 2,
                height: 2,
                data: &[grey; 4],
            };
            assert!(builder.add_image(b"Im", &image));
            builder.add_page(200.0, 100.0, |on| {
                on.text(b"F", 12.0, 20.0, 40.0, &format!("Page {page}"));
                on.image(b"Im", 20.0, 60.0, 20.0, 20.0);
                let view = DestKind::Fit;
                // From the last of them, to the first.
                let (back, forth) = (page.saturating_sub(1), (page + 1) % PAGES);
                for (index, y) in [(back, 0.0), (forth, 20.0)] {
                    assert!(on.link(0.0, y, 20.0, y + 10.0, &Target::Page { index, view }));
                }
            });
            assert!(builder.objects.is_empty(), "page {page} is written");
            let to = &builder.stream.as_ref().expect("it is streamed").pages;
            let waiting: usize = to.waiting.values().map(Vec::len).sum();
            assert_eq!(waiting, usize::from(page + 1 < PAGES));
        }
        // Its image, its content, the link back, the link forth that the page before it had
        // and the one it has, and its dictionary: and in the place of the one before, none
        // on the first page. A page that is the last of a node has the node written with it.
        let held = held(&builder);
        assert_eq!(held.len(), PAGES as usize);
        assert_eq!(held.first(), Some(&5));
        for (page, held) in held.iter().enumerate().skip(1) {
            assert!(
                (6..=8).contains(held),
                "page {page} ended with {held} objects"
            );
        }

        let file = builder.finish().expect("a vector takes it");
        let doc = authored("a document of many pages, streamed", &file);
        assert_eq!(crate::pages::count(&doc), PAGES);
        let mut nodes = 0;
        let kids = |num: u32| -> Vec<ObjRef> {
            let node = doc.get(ObjRef::new(num, 0)).expect("a node");
            let kids = node
                .as_dict()
                .and_then(|node| node.get(Name::KIDS).cloned());
            let kids = kids
                .as_ref()
                .and_then(Object::as_array)
                .unwrap_or_default()
                .to_vec();
            kids.iter().filter_map(Object::as_objref).collect()
        };
        let mut stack = vec![(2, 1)];
        let mut deepest = 0;
        while let Some((num, depth)) = stack.pop() {
            let kids = kids(num);
            assert!(kids.len() <= 3 * FAN, "node {num} has {} kids", kids.len());
            nodes += usize::from(!kids.is_empty());
            deepest = deepest.max(depth);
            stack.extend(kids.iter().map(|kid| (kid.num, depth + 1)));
        }
        // The root, 32 of one level, and what is left of the pages in 32s under nodes of 32.
        assert_eq!((nodes, deepest), (1 + 32 + 2 + 63, 4));
    }

    /// **A link waits for what it leads to, and for what holds it**, and is written once that
    /// is there: by its page's index, by a name that is registered later, by the element of a
    /// later page. One whose name leads nowhere at the end is written nowhere, and its page
    /// has no annotation for it.
    #[test]
    fn a_link_waits_for_what_it_leads_to() {
        let mut builder = streamed(DocumentBuilder::new());
        let view = DestKind::Fit;
        let named = |name: &[u8]| Target::Named(name.to_vec());
        builder.add_page(200.0, 100.0, |page| {
            page.tagged(b"P", |page| page.raw(b"0 0 1 1 re f"));
            let past = Target::Page { index: 9, view };
            assert!(page.link(0.0, 0.0, 10.0, 10.0, &past));
            assert!(page.link(0.0, 10.0, 10.0, 20.0, &named(b"later")));
            assert!(page.link(0.0, 20.0, 10.0, 30.0, &named(b"never")));
            assert!(page.link_for(7, 0.0, 30.0, 10.0, 40.0, &named(b"later")));
        });
        assert_eq!(builder.dangling_destinations(), [&b"later"[..], b"never"]);
        assert!(builder.add_named_destination(b"later", 1, view));
        assert_eq!(builder.dangling_destinations(), [&b"later"[..], b"never"]);
        builder.add_page(200.0, 100.0, |page| page.raw(b"0 0 1 1 re f"));
        assert_eq!(builder.dangling_destinations(), [&b"never"[..]]);
        let waiting = |builder: &DocumentBuilder| {
            let to = &builder.stream.as_ref().expect("it is streamed").pages;
            to.waiting.values().map(Vec::len).sum::<usize>()
        };
        assert_eq!(
            waiting(&builder),
            3,
            "past the end, for an element, and for no name"
        );
        builder.add_page(200.0, 100.0, |page| {
            page.tagged_with(&Tag::new(b"Link").keyed(7, 0), |page| {
                page.raw(b"0 0 1 1 re f")
            });
        });
        assert_eq!(waiting(&builder), 2);

        let file = builder.finish().expect("a vector takes it");
        // The one that leads past the end leads nowhere, as in a document written whole.
        let nowhere = [Expected::Defect(DefectKind::LinkWithoutTarget)];
        let doc = expecting("links to what comes later, streamed", &file, &nowhere);
        let page = crate::pages::at(&doc, 0).expect("a page");
        let links = crate::dest::links(&doc, page.reference);
        assert_eq!(links.len(), 3);
        assert_eq!(links.iter().filter(|link| link.target.is_none()).count(), 1);
    }

    /// **A sink that fails is given nothing more**, and the end says how it failed, whatever
    /// is done to the document in between; and a builder that is put in the place of the one
    /// that has the sink has no document to end.
    #[test]
    fn a_sink_that_fails_says_so_at_the_end() {
        struct Full(usize);
        impl Write for Full {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                let taken = self.0.min(bytes.len());
                self.0 -= taken;
                match taken {
                    0 => Err(io::ErrorKind::StorageFull.into()),
                    taken => Ok(taken),
                }
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let draw = |page: &mut PageBuilder| page.raw(&b"0 0 1 1 re f\n".repeat(40));
        let options = WriteOptions::default();
        let builder = DocumentBuilder::new().stream_to(Full(900), &options);
        let mut builder = builder.expect("nothing is refused");
        builder.add_page(200.0, 100.0, draw);
        assert_eq!(builder.error(), None);
        builder.add_page(200.0, 100.0, draw);
        assert_eq!(builder.error(), Some(io::ErrorKind::StorageFull));
        builder.add_page(200.0, 100.0, draw);
        let ended = builder.finish().map(drop);
        let failed = ended.expect_err("it is not whole");
        assert_eq!(failed.kind(), io::ErrorKind::StorageFull);

        let mut builder = streamed(DocumentBuilder::new());
        builder.add_page(200.0, 100.0, draw);
        let taken = std::mem::take(&mut *builder);
        assert!(matches!(
            taken.stream_to(Vec::new(), &options),
            Err(SinkRefusal::Streamed)
        ));
        assert_eq!(builder.error(), None);
        let ended = builder.finish().map(drop);
        assert_eq!(
            ended.map_err(|error| error.kind()),
            Err(io::ErrorKind::Other)
        );
    }
}
