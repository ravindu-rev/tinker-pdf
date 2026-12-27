//! A book, a fixed document or a comic that is read by ranges, its pages made as they are
//! asked for.
//!
//! Design: `docs/design/streaming-open.md`, *A container by ranges*.
//!
//! What such a file becomes is one PDF that holds all of its pages, and to make that is to
//! read all that they show. So where its bytes come from a [`ByteSource`] it is made when it
//! is asked for, and a page before that is one of its **part**'s: a PDF of what that page is
//! made of and nothing else, a fixed page, an entry of a comic, the first chapter of a book.
//! A page of a part is drawn and read as the page of the whole document is, by the same
//! functions over the same bytes, and there is nothing of any other page in it.
//!
//! # What has not come
//!
//! A range that the source does not supply is no answer that stays. Nothing is kept that was
//! made without it: a part, or the document, is there once all that it is made of is, and
//! until then a call that needs it finds nothing, and asks the source again the next time.

use core::ops::{Deref, Range};
use std::collections::BTreeMap;
#[cfg(feature = "epub")]
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use tinker_pdf_cos::{pages as cos_pages, ByteSource, CosDocument, SourceMiss, CHUNK_SIZE};
use tinker_pdf_zip::Ranges;

#[cfg(feature = "comics")]
use crate::cbz::ComicEntries;
use crate::cbz::{
    self, ArchiveRefusal, ArchiveReport, ArchiveWarning, Refused, ZipArchive, ZipLimits,
};
#[cfg(feature = "epub")]
use crate::epub::{self, ocf::Ocf, package::Package};
#[cfg(feature = "xps")]
use crate::xps::FixedPages;
use crate::{cache, gates, DocumentLimits, OpenOptions, ResourceName, ResourceProvider};

/// What a container became: a PDF, and what is said of how.
type Made = (Vec<u8>, ArchiveReport);

/// How many parts are kept: that of the page that is looked at, and of those beside it.
const PARTS_KEPT: usize = 4;

/// What a document's calls are answered from.
#[derive(Clone)]
pub(crate) enum Inner {
    /// A PDF that is there, opened from its bytes or from a source of them.
    Here(Arc<CosDocument>),
    /// A container whose pages are made as they are asked for.
    Arriving(Arc<Container>),
}

/// All of the document: where that is a container's it is made now, if it was not, and is
/// one that has nothing in it for as long as that cannot be ([`Container::whole`]).
impl Deref for Inner {
    type Target = Arc<CosDocument>;

    fn deref(&self) -> &Arc<CosDocument> {
        match self {
            Inner::Here(document) => document,
            Inner::Arriving(container) => container.whole(),
        }
    }
}

impl From<Arc<CosDocument>> for Inner {
    fn from(document: Arc<CosDocument>) -> Inner {
        Inner::Here(document)
    }
}

impl Inner {
    /// The container that the document is of, where not all of its pages are made.
    pub(crate) fn arriving(&self) -> Option<&Arc<Container>> {
        match self {
            Inner::Arriving(container) if !container.is_made() => Some(container),
            _ => None,
        }
    }

    /// What says of the document what has nothing to do with its pages: that it is no
    /// encrypted one and what it is called.
    pub(crate) fn cover(&self) -> &Arc<CosDocument> {
        match self.arriving() {
            Some(container) => &container.cover,
            None => self,
        }
    }
}

/// What has been read of a container through its source, each byte once.
struct Fetched {
    source: Arc<dyn ByteSource>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    /// What came, by where it begins.
    kept: BTreeMap<u64, Arc<[u8]>>,
    /// What was asked for and did not since the first of the attempts that are being made
    /// began, with what the source said of it.
    missed: Vec<(Range<u64>, SourceMiss)>,
    /// How many of those there are.
    attempts: usize,
}

/// What an attempt was short of.
struct Short {
    /// What the source said of the first range that did not come.
    miss: SourceMiss,
    /// All of them.
    ranges: Vec<Range<u64>>,
}

impl Fetched {
    /// With `head`, the first bytes of it, which have come already.
    fn new(source: Arc<dyn ByteSource>, head: &[u8]) -> Arc<Fetched> {
        let state = State {
            kept: BTreeMap::from([(0, Arc::from(head))]),
            ..State::default()
        };
        Arc::new(Fetched {
            source,
            state: Mutex::new(state),
        })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }

    /// What has come that has some of `range`, in its order.
    fn kept(&self, range: &Range<u64>) -> Vec<Piece> {
        let state = self.state();
        let before = state.kept.range(..range.start).next_back();
        let before = before.filter(|(start, bytes)| *start + bytes.len() as u64 > range.start);
        let within = state.kept.range(range.start..range.end.max(range.start));
        let pieces = before.into_iter().chain(within);
        pieces
            .map(|(start, bytes)| (*start, Arc::clone(bytes)))
            .collect()
    }

    /// All of a range, from the source: a loop, for a source may answer it in pieces.
    fn ask(&self, range: Range<u64>) -> Result<Arc<[u8]>, SourceMiss> {
        let first = self.source.read(range.clone())?;
        let length = range.end - range.start;
        if first.len() as u64 >= length {
            return Ok(first);
        }
        let mut bytes = first.to_vec();
        while (bytes.len() as u64) < length {
            let at = range.start + bytes.len() as u64;
            let more = self.source.read(at..range.end)?;
            if more.is_empty() {
                // It ends before it said it would, and nothing says when it will not.
                return Err(SourceMiss::at(at..range.end));
            }
            bytes.extend_from_slice(&more);
        }
        Ok(Arc::from(bytes))
    }

    /// Makes something of what has come and what comes as it is asked for, or says what did
    /// not come meanwhile, and then there is nothing. `make` is handed what says whether
    /// that is so already, where it would go on for nothing.
    ///
    /// What another thread's attempt was short of meanwhile counts for this one too: that
    /// costs that it is made again, and nothing is kept that was made without a range.
    fn attempt<T>(&self, make: impl FnOnce(&dyn Fn() -> bool) -> T) -> Result<T, Short> {
        let before = {
            let mut state = self.state();
            if state.attempts == 0 {
                state.missed.clear();
            }
            state.attempts += 1;
            state.missed.len()
        };
        let made = make(&|| self.state().missed.len() > before);
        let mut state = self.state();
        state.attempts = state.attempts.saturating_sub(1);
        let missed = state.missed.get(before..).unwrap_or_default();
        match missed.first() {
            None => Ok(made),
            Some((_, miss)) => Err(Short {
                miss: miss.clone(),
                ranges: missed.iter().map(|(range, _)| range.clone()).collect(),
            }),
        }
    }

    /// [`Fetched::attempt`], of what is long to make. What it was short of the last time is
    /// asked for first, all of it, so that a host has all of that to fetch at once, and
    /// nothing is made before it is there.
    fn attempt_once_here<T>(
        &self,
        awaited: &Mutex<Vec<Range<u64>>>,
        make: impl FnOnce() -> T,
    ) -> Result<T, SourceMiss> {
        let wanted = lock(awaited).clone();
        let ask = |_: &dyn Fn() -> bool| {
            for range in &wanted {
                self.read(range.clone());
            }
        };
        let made = self.attempt(ask).and_then(|()| self.attempt(|_| make()));
        let (made, short) = match made {
            Ok(made) => (Ok(made), Vec::new()),
            Err(short) => (Err(short.miss), short.ranges),
        };
        *lock(awaited) = short;
        made
    }

    /// Lets go of what has come, for there is nothing left to make of it.
    fn forget(&self) {
        self.state().kept.clear();
    }
}

impl Ranges for Fetched {
    fn len(&self) -> u64 {
        self.source.len()
    }

    fn read(&self, range: Range<u64>) -> Option<Arc<[u8]>> {
        // Held from here on, for all of it may be let go meanwhile.
        let mut pieces = self.kept(&range);
        let mut is_whole = true;
        for gap in gaps(&pieces, &range) {
            match self.ask(gap.clone()) {
                Ok(bytes) => {
                    self.state().kept.insert(gap.start, Arc::clone(&bytes));
                    pieces.push((gap.start, bytes));
                }
                Err(miss) => {
                    self.state().missed.push((gap, miss));
                    is_whole = false;
                }
            }
        }
        crate::sort::by_key(&mut pieces, |(start, _)| *start);
        is_whole.then(|| joined(&pieces, &range))
    }
}

/// Bytes of a file, and where in it they begin.
type Piece = (u64, Arc<[u8]>);

/// What of `range` is in none of the pieces, which are in their order.
fn gaps(pieces: &[Piece], range: &Range<u64>) -> Vec<Range<u64>> {
    let mut gaps = Vec::new();
    let mut at = range.start;
    for (start, bytes) in pieces {
        if *start > at {
            gaps.push(at..*start);
        }
        at = at.max(*start + bytes.len() as u64);
    }
    if at < range.end {
        gaps.push(at..range.end);
    }
    gaps
}

/// All of `range`, out of pieces that have it among them and are in their order.
fn joined(pieces: &[Piece], range: &Range<u64>) -> Arc<[u8]> {
    if let [(start, bytes)] = pieces {
        if *start == range.start && bytes.len() as u64 == range.end - range.start {
            return Arc::clone(bytes);
        }
    }
    let mut out: Vec<u8> = Vec::new();
    for (start, bytes) in pieces {
        let at = range.start + out.len() as u64;
        let place = |at: u64| usize::try_from(at.saturating_sub(*start)).unwrap_or(usize::MAX);
        let to = place(range.end).min(bytes.len());
        out.extend_from_slice(bytes.get(place(at)..to).unwrap_or_default());
    }
    Arc::from(out)
}

/// A host that is asked for what a book names outside itself once a name, however often
/// something is made of the book, and in the end all of it.
struct Asked {
    host: Arc<dyn ResourceProvider>,
    /// What its answers are held to, as the entries of an archive are.
    limits: ZipLimits,
    answers: Mutex<Answers>,
}

/// What the host said of each name.
#[derive(Default)]
struct Answers {
    held: BTreeMap<ResourceName, Option<Vec<u8>>>,
    /// How many bytes there are in them.
    length: usize,
}

impl Asked {
    fn of(host: &Arc<dyn ResourceProvider>, limits: ZipLimits) -> Arc<Asked> {
        Arc::new(Asked {
            host: Arc::clone(host),
            limits,
            answers: Mutex::default(),
        })
    }

    /// Lets go of the answers, for there is nothing left to make of them.
    fn forget(&self) {
        *lock(&self.answers) = Answers::default();
    }
}

impl ResourceProvider for Asked {
    fn resource(&self, name: &ResourceName) -> Option<Vec<u8>> {
        if let Some(answer) = lock(&self.answers).held.get(name) {
            return answer.clone();
        }
        // Not under the lock: it is the host that answers.
        let answer = self.host.resource(name);
        let mut answers = lock(&self.answers);
        // What no document takes is not kept for one either
        // (`docs/features/opening.md`, "What it costs").
        let length = answer.as_ref().map_or(0, Vec::len);
        let limits = self.limits;
        if length <= limits.max_entry_bytes
            && length <= limits.max_inflated_total - answers.length.min(limits.max_inflated_total)
            && answers.held.len() < limits.max_entries
        {
            answers.length += length;
            answers.held.insert(name.clone(), answer.clone());
        }
        answer
    }
}

/// What a container is, and so what its parts are.
enum Kind {
    /// An EPUB: its one part is the first thing that its spine names. The pages of any
    /// other are numbered after all that come before it.
    #[cfg(feature = "epub")]
    Book {
        package: Box<Package>,
        /// Whether that part is known not to be made by itself, for all of the book has a
        /// say in it.
        waits: AtomicBool,
        /// What that part was short of when it was made last.
        awaited: Mutex<Vec<Range<u64>>>,
    },
    /// An XPS document, a part for each fixed page.
    #[cfg(feature = "xps")]
    Fixed(FixedPages),
    /// A comic, a part for each entry that is a page or several.
    #[cfg(feature = "comics")]
    Comic {
        entries: ComicEntries,
        /// How many pages each is, of those that have been looked at.
        pages: Mutex<Vec<Option<usize>>>,
    },
}

/// What an archive says of itself before a page of it is made.
struct Known {
    kind: Kind,
    /// What it says of the document, in one without a page.
    cover: Vec<u8>,
    report: ArchiveReport,
}

impl Known {
    /// What an archive is, read out of its directory and of no more entries than it takes to
    /// say so and to see that it has a page; or `None` for one file that is packed by itself,
    /// which is all there is to read.
    fn of(archive: &ZipArchive<'_>, limits: &DocumentLimits) -> Result<Option<Known>, Refused> {
        if let Some(feature) = gates::left_out_of(archive) {
            return Err(Refused::LeftOut(feature));
        }
        // The order is `open_zip`'s, whose comment says why.
        #[cfg(feature = "xps")]
        if let Some(pages) = FixedPages::of(archive.clone(), &limits.fixed_documents())? {
            let report = ArchiveReport::synthesised(Vec::new(), Vec::new(), 0);
            return Ok(Some(Known {
                report: report.of_package(pages.dialect(), 0),
                kind: Kind::Fixed(pages),
                cover: tinker_pdf_cos::DocumentBuilder::new().finish(),
            }));
        }
        #[cfg(feature = "epub")]
        if epub::ocf::is_container(archive) {
            let limits = limits.books();
            let mut book = Ocf::open(archive.clone(), &limits);
            let package = epub::package_of(&mut book, &limits)?;
            epub::plan_spine(&book, &package, &limits)?;
            let ocf = book.warnings().iter().copied().map(ArchiveWarning::Ocf);
            let defects = package
                .defects()
                .iter()
                .copied()
                .map(ArchiveWarning::Package);
            let warnings = ocf.chain(defects).collect();
            return Ok(Some(Known {
                cover: epub::cover_of_book(&package),
                report: ArchiveReport::synthesised(warnings, Vec::new(), 0),
                kind: Kind::Book {
                    // The first of one thing is all there is.
                    waits: AtomicBool::new(package.spine().len() < 2),
                    package: Box::new(package),
                    awaited: Mutex::default(),
                },
            }));
        }
        let mut files = archive
            .entries()
            .iter()
            .filter(|entry| !entry.is_directory());
        if files.next().is_some() && files.next().is_none() {
            return Ok(None);
        }
        #[cfg(feature = "comics")]
        {
            let entries = ComicEntries::of(archive);
            let limits = limits.comics();
            entries.check(archive, &limits)?;
            Ok(Some(Known {
                cover: cbz::cover_of_comic(archive.clone(), &limits),
                report: ArchiveReport::synthesised(Vec::new(), Vec::new(), 0),
                kind: Kind::Comic {
                    pages: Mutex::new(vec![None; entries.len()]),
                    entries,
                },
            }))
        }
        // Not left out, so that there is no picture in it.
        #[cfg(not(feature = "comics"))]
        Err(ArchiveRefusal::NoImages.into())
    }
}

/// Some pages of a container by themselves.
struct Part {
    /// The place in the document of the first.
    first: u32,
    count: u32,
    document: Arc<CosDocument>,
}

/// All of a container's pages in one document, or why there is none.
struct Whole {
    document: Arc<CosDocument>,
    report: ArchiveReport,
    /// Whether they pass a bound together: then there is no such document.
    refused: bool,
}

/// What a page that was made by itself is one of.
#[derive(Clone)]
pub(crate) struct Among {
    pub(crate) container: Arc<Container>,
    /// How many pages come before the first of those that it was made with.
    pub(crate) first: u32,
}

/// A page of a part.
pub(crate) struct Located {
    pub(crate) document: Arc<CosDocument>,
    pub(crate) page: cos_pages::Page,
    /// How many pages come before the part's first.
    pub(crate) first: u32,
}

/// Where a page of a container is.
pub(crate) enum Found {
    /// In a part of it.
    Here(Box<Located>),
    /// Among all of its pages.
    InWhole,
    /// Nowhere: there is none, or what it is made of has not come.
    Nowhere,
}

/// A container that is read by ranges.
pub(crate) struct Container {
    fetched: Arc<Fetched>,
    /// Its directory, read. What is made of it is made of a copy, so that each has the
    /// archive's bounds to itself.
    archive: ZipArchive<'static>,
    kind: Kind,
    /// With what the host answered in the place of the host, where there is one.
    options: OpenOptions,
    asked: Option<Arc<Asked>>,
    /// The parts that were asked for last, the last of all at the end.
    parts: Mutex<Vec<Arc<Part>>>,
    whole: OnceLock<Whole>,
    /// Held while that is made, so that it is made once.
    making: Mutex<()>,
    /// What it was short of when it was made last.
    awaited: Mutex<Vec<Range<u64>>>,
    /// What says of the document what none of its pages does.
    cover: Arc<CosDocument>,
    /// What there is to report before its pages are made.
    so_far: ArchiveReport,
    /// The report of a book that a provider of faces was attached to since it was opened.
    late: OnceLock<ArchiveReport>,
    absent: Absent,
    /// The document's cache, which the objects of the whole of it are charged to.
    cache: Option<Arc<cache::DocumentCache>>,
}

/// What a container turned out to be when its directory had been read.
pub(crate) enum Opened {
    /// One whose pages are made as they are asked for.
    Arriving(Box<Container>),
    /// One that is a single file, which is a document already.
    Made(Box<Made>),
    /// One whose directory cannot be read by itself: only all of it says what it holds.
    Whole,
}

/// Why a container was not opened by ranges.
pub(crate) enum Unopened {
    Missed(SourceMiss),
    Refused(Refused),
}

/// Locks what a panic leaves no half of.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Container {
    /// Opens a ZIP by its ranges, `head` being the first bytes of it: its directory, and of
    /// its entries those that say what it is and that it has a page.
    pub(crate) fn open(
        source: Arc<dyn ByteSource>,
        head: &[u8],
        options: &OpenOptions,
        cache: Option<Arc<cache::DocumentCache>>,
    ) -> Result<Opened, Unopened> {
        let fetched = Fetched::new(source, head);
        let read = || -> Result<_, Refused> {
            let archive = cbz::open_ranges(fetched.clone(), &options.limits.zip)?;
            let Some(archive) = archive else {
                return Ok(Err(Opened::Whole));
            };
            Ok(match Known::of(&archive, &options.limits)? {
                Some(known) => Ok((archive, known)),
                None => Err(Opened::Made(Box::new(crate::open_zip(archive, options)?))),
            })
        };
        let read = fetched.attempt(|_| read());
        let read = read.map_err(|short| Unopened::Missed(short.miss))?;
        let (archive, known) = match read.map_err(Unopened::Refused)? {
            Ok(read) => read,
            Err(opened) => return Ok(opened),
        };
        // Both are this repository's own writing: a failure to read them back says no more of
        // the container than that it did not open.
        let damaged = || Unopened::Refused(ArchiveRefusal::Damaged.into());
        let held = options.limits.held();
        let cover = CosDocument::open_held(known.cover, held).map_err(|_| damaged())?;
        let asked = options.resources.as_ref();
        let asked = asked.map(|host| Asked::of(host, options.limits.zip));
        let mut options = options.clone();
        if let Some(asked) = &asked {
            options.resources = Some(Arc::clone(asked) as Arc<dyn ResourceProvider>);
        }
        Ok(Opened::Arriving(Box::new(Container {
            absent: Absent::new().ok_or_else(damaged)?,
            cover: Arc::new(cover),
            fetched,
            archive,
            kind: known.kind,
            options,
            asked,
            parts: Mutex::default(),
            whole: OnceLock::new(),
            making: Mutex::default(),
            awaited: Mutex::default(),
            so_far: known.report,
            late: OnceLock::new(),
            cache,
        })))
    }

    /// Whether all of its pages are in one document.
    fn is_made(&self) -> bool {
        self.whole.get().is_some_and(|whole| !whole.refused)
    }

    /// Whether it is a book, whose pages are numbered by all of it.
    fn is_book(&self) -> bool {
        #[cfg(feature = "epub")]
        if matches!(self.kind, Kind::Book { .. }) {
            return true;
        }
        false
    }

    /// Whether all of its pages pass a bound that one document has, which is known once they
    /// have all been read.
    pub(crate) fn is_refused(&self) -> bool {
        self.make().is_ok_and(|whole| whole.refused)
    }

    /// All of its pages in one document, made now where it was not.
    ///
    /// While something of it has not come this is a document that has not come either: each
    /// thing that is read of it is a range that its source does not supply, the first of
    /// those that the container's did not. So it is, with no range that it wants for, where
    /// the pages pass a bound together, for a document without a page of them would be
    /// taken for one that has none.
    pub(crate) fn whole(&self) -> &Arc<CosDocument> {
        match self.make() {
            Ok(whole) => &whole.document,
            Err(miss) => self.absent.for_want_of(miss),
        }
    }

    fn make(&self) -> Result<&Whole, SourceMiss> {
        if let Some(whole) = self.whole.get() {
            return Ok(whole);
        }
        let _one_at_a_time = lock(&self.making);
        if let Some(whole) = self.whole.get() {
            return Ok(whole);
        }
        let make = || crate::open_zip(self.archive.clone(), &self.options);
        let made = self.fetched.attempt_once_here(&self.awaited, make)?;
        let made = made.and_then(|(pdf, report)| Ok((opened(pdf, &self.options)?, report)));
        let whole = match made {
            // Whatever else a container is refused for was so when it was opened.
            Err(Refused::For(_) | Refused::LeftOut(_)) => return Err(SourceMiss::at(0..0)),
            Ok((document, report)) => {
                if let Some(cache) = &self.cache {
                    document.charge_objects_to(cache.accountant());
                }
                self.fetched.forget();
                if let Some(asked) = &self.asked {
                    asked.forget();
                }
                lock(&self.parts).clear();
                Whole {
                    document,
                    report,
                    refused: false,
                }
            }
            Err(Refused::Past(total)) => {
                let mut report = self.so_far.clone();
                report.warn(ArchiveWarning::PagesApart(total));
                Whole {
                    document: Arc::clone(self.absent.for_want_of(SourceMiss::at(0..0))),
                    report,
                    refused: true,
                }
            }
        };
        Ok(self.whole.get_or_init(|| whole))
    }

    /// What there is to say of how the document came of the container: of all of it, or, while
    /// not all has come, of what opening it read.
    pub(crate) fn report(&self) -> &ArchiveReport {
        self.make().map_or(&self.so_far, |whole| &whole.report)
    }

    /// The same of one that a provider of faces has been attached to since it was opened,
    /// which a book's lines do not follow.
    pub(crate) fn report_with_late_fonts(&self) -> &ArchiveReport {
        match self.make() {
            Ok(whole) if self.is_book() => self.late.get_or_init(|| {
                let mut report = whole.report.clone();
                report.warn(ArchiveWarning::FontsAttachedAfterPagination);
                report
            }),
            _ => self.report(),
        }
    }

    /// How many pages it has: by what a fixed document names and by what a comic's entries
    /// begin with, but of a book by all of it.
    pub(crate) fn page_count(&self) -> u32 {
        #[cfg(any(feature = "comics", feature = "epub"))]
        let missed = |miss| cos_pages::count(self.absent.for_want_of(miss));
        match &self.kind {
            #[cfg(feature = "xps")]
            Kind::Fixed(pages) => place(pages.len()),
            #[cfg(feature = "comics")]
            Kind::Comic { entries, pages } => {
                let looked = || self.look(entries, pages, usize::MAX);
                match self.fetched.attempt(|_| looked()) {
                    Ok(looked) => {
                        let (_, count) = looked.kept_in(pages);
                        place(count)
                    }
                    Err(short) => missed(short.miss),
                }
            }
            #[cfg(feature = "epub")]
            Kind::Book { .. } => match self.make() {
                Ok(whole) if whole.refused => {
                    let part = self.part_with(0).ok().flatten();
                    part.map_or(0, |part| part.count)
                }
                Ok(whole) => cos_pages::count(&whole.document),
                Err(miss) => missed(miss),
            },
        }
    }

    /// The page at `index`, in the part that has it.
    pub(crate) fn page(&self, index: u32) -> Found {
        let part = match self.part_with(index) {
            Ok(Some(part)) => part,
            Ok(None) if self.is_book() && !self.is_refused() => return Found::InWhole,
            _ => return Found::Nowhere,
        };
        match cos_pages::at(&part.document, index - part.first) {
            Some(page) => Found::Here(Box::new(Located {
                document: Arc::clone(&part.document),
                page,
                first: part.first,
            })),
            None => Found::Nowhere,
        }
    }

    /// The part that the page at `index` is in, made now where it is not one of those that
    /// are kept, or `None` where it is in none.
    fn part_with(&self, index: u32) -> Result<Option<Arc<Part>>, SourceMiss> {
        let holds = |part: &Part| {
            index
                .checked_sub(part.first)
                .is_some_and(|at| at < part.count)
        };
        {
            let mut parts = lock(&self.parts);
            if let Some(at) = parts.iter().position(|part| holds(part)) {
                let part = parts.remove(at);
                parts.push(Arc::clone(&part));
                return Ok(Some(part));
            }
            // A book has the one, and what is not in that is asked of all of it.
            if self.is_book() && !parts.is_empty() {
                return Ok(None);
            }
        }
        // Not under the lock: it is the host that is asked for what the part is made of.
        let Some((first, made)) = self.make_part(index)? else {
            return Ok(None);
        };
        // A part that passes a bound by itself has no page, as one that is not there has none.
        let made = made.and_then(|(pdf, report)| Some((opened(pdf, &self.options).ok()?, report)));
        let Some((document, report)) = made else {
            return Ok(None);
        };
        let part = Arc::new(Part {
            first,
            count: place(report.pages().len()),
            document,
        });
        let mut parts = lock(&self.parts);
        if parts.len() >= PARTS_KEPT {
            parts.remove(0);
        }
        parts.push(Arc::clone(&part));
        Ok(holds(&part).then_some(part))
    }

    /// Makes the part that the page at `index` is in, and says where in the document it
    /// begins; the part is `None` where it passes a bound by itself.
    #[cfg_attr(
        not(any(feature = "comics", feature = "xps")),
        allow(unused_variables, reason = "a book has the one part")
    )]
    fn make_part(&self, index: u32) -> Result<Option<(u32, Option<Made>)>, SourceMiss> {
        let at = usize::try_from(index).unwrap_or(usize::MAX);
        match &self.kind {
            #[cfg(feature = "xps")]
            Kind::Fixed(pages) if at < pages.len() => {
                let limits = self.options.limits.fixed_documents();
                let make =
                    |is_short: &dyn Fn() -> bool| pages.part(&self.archive, at, &limits, is_short);
                let made = self.fetched.attempt(make).map_err(|short| short.miss)?;
                Ok(Some((index, made.ok())))
            }
            #[cfg(feature = "xps")]
            Kind::Fixed(_) => Ok(None),
            #[cfg(feature = "comics")]
            Kind::Comic { entries, pages } => {
                // In one attempt, so that a source which has none of it is asked for all.
                let made = self.fetched.attempt(|is_short| {
                    let looked = self.look(entries, pages, at);
                    let limits = self.options.limits.comics();
                    let part = |nth| entries.part(&self.archive, nth, &limits, is_short).ok();
                    let made = looked.found.map(part);
                    (looked, made)
                });
                let (looked, made) = made.map_err(|short| short.miss)?;
                let (_, first) = looked.kept_in(pages);
                Ok(made.map(|made| (place(first), made)))
            }
            #[cfg(feature = "epub")]
            Kind::Book {
                package,
                waits,
                awaited,
            } => {
                if waits.load(Ordering::Acquire) {
                    return Ok(None);
                }
                let make = || self.first_of_book(package);
                let made = self.fetched.attempt_once_here(awaited, make)?;
                if let Ok(Some(made)) = made {
                    return Ok(Some((0, Some(made))));
                }
                waits.store(true, Ordering::Release);
                Ok(None)
            }
        }
    }

    #[cfg(feature = "epub")]
    fn first_of_book(&self, package: &Package) -> Result<Option<Made>, Refused> {
        let limits = self.options.limits.books();
        let mut book = Ocf::open(self.archive.clone(), &limits);
        if let (Some(host), _) = self.options.host() {
            book = book.with_host(host);
        }
        book.encryption()?;
        let (layout, _) = self.options.book_layout();
        let typography = self.options.typography;
        epub::synthesise_first(&mut book, package, &limits, &layout, typography)
    }

    /// Looks at a comic's entries, one after another, for the one that has the page at `at`.
    #[cfg(feature = "comics")]
    fn look(&self, entries: &ComicEntries, pages: &Mutex<Vec<Option<usize>>>, at: usize) -> Looked {
        let mut counts = lock(pages).clone();
        let mut archive = entries.begun(&self.archive);
        let mut first = 0;
        let mut found = None;
        for (nth, known) in counts.iter_mut().enumerate() {
            let count = match *known {
                Some(count) => {
                    entries.pass(&mut archive, nth);
                    count
                }
                None => entries.pages_of(&mut archive, nth),
            };
            *known = Some(count);
            if count > at - first {
                found = Some(nth);
                break;
            }
            first += count;
        }
        Looked {
            counts,
            found,
            first,
        }
    }
}

/// What a look at a comic's entries found.
#[cfg(feature = "comics")]
struct Looked {
    /// How many pages each entry is, as far as it went.
    counts: Vec<Option<usize>>,
    /// The entry that has the page, and how many pages come before it: all there are, where
    /// none has it.
    found: Option<usize>,
    first: usize,
}

#[cfg(feature = "comics")]
impl Looked {
    /// Puts down what was learned of the entries, all of which had come.
    fn kept_in(self, pages: &Mutex<Vec<Option<usize>>>) -> (Option<usize>, usize) {
        for (known, count) in lock(pages).iter_mut().zip(self.counts) {
            *known = known.or(count);
        }
        (self.found, self.first)
    }
}

/// A number of pages as a page's index is written.
fn place(pages: usize) -> u32 {
    u32::try_from(pages).unwrap_or(u32::MAX)
}

/// A document over a PDF that this crate has just written, for `options`.
fn opened(pdf: Vec<u8>, options: &OpenOptions) -> Result<Arc<CosDocument>, ArchiveRefusal> {
    let document = CosDocument::open_held(pdf, options.limits.held());
    let document = document.map_err(|_| ArchiveRefusal::Damaged)?;
    Ok(Arc::new(document))
}

/// A document that has not come, which stands for one that cannot be made yet.
///
/// It is a PDF whose cross-reference table is there and whose objects are not: whatever is
/// read of it is missed, and by that a reader knows that it has read nothing, as it does of a
/// PDF that is still arriving.
struct Absent {
    document: Arc<CosDocument>,
    /// What its source says that it is short of.
    miss: Arc<Mutex<SourceMiss>>,
}

/// Where in it the objects are that are not there: a chunk apart from what is there on
/// either side, so that no read of one is a read of the other.
const ABSENT: Range<u64> = CHUNK_SIZE * 2..CHUNK_SIZE * 4;

impl Absent {
    fn new() -> Option<Absent> {
        let miss = Arc::new(Mutex::new(SourceMiss::at(0..0)));
        let source = Hollow {
            ends: hollow_ends(),
            miss: Arc::clone(&miss),
        };
        let document = CosDocument::open_source(Arc::new(source)).ok()?;
        Some(Absent {
            document: Arc::new(document),
            miss,
        })
    }

    /// The document, for as long as this has not come.
    fn for_want_of(&self, miss: SourceMiss) -> &Arc<CosDocument> {
        *lock(&self.miss) = miss;
        &self.document
    }
}

/// The source of [`Absent`]'s bytes: a header, a table and a trailer.
struct Hollow {
    ends: Vec<u8>,
    miss: Arc<Mutex<SourceMiss>>,
}

/// All that there is of it, with spaces where its objects would be.
fn hollow_ends() -> Vec<u8> {
    let table = ABSENT.end + CHUNK_SIZE;
    let mut out = b"%PDF-1.7\n".to_vec();
    out.resize(usize::try_from(table).unwrap_or(0), b' ');
    let entry = ABSENT.start;
    let end = format!(
        "xref\n0 2\n0000000000 65535 f \n{entry:010} 00000 n \n\
         trailer\n<< /Size 2 /Root 1 0 R >>\nstartxref\n{table}\n%%EOF\n"
    );
    out.extend_from_slice(end.as_bytes());
    out
}

impl ByteSource for Hollow {
    fn len(&self) -> u64 {
        self.ends.len() as u64
    }

    fn read(&self, range: Range<u64>) -> Result<Arc<[u8]>, SourceMiss> {
        let end = range.end.min(self.len());
        let range = range.start.min(end)..end;
        if range.start < ABSENT.end && ABSENT.start < range.end {
            return Err(lock(&self.miss).clone());
        }
        let place = |at: u64| usize::try_from(at).unwrap_or(usize::MAX);
        let part = self.ends.get(place(range.start)..place(range.end));
        Ok(Arc::from(part.unwrap_or_default()))
    }
}

#[cfg(test)]
mod tests;
