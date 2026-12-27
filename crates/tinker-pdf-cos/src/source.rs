//! Where a document's bytes come from, when they are not all in hand.
//!
//! Feature documentation: `docs/design/streaming-open.md`.
//!
//! A caller holding a byte *source* rather than a byte *buffer* — a memory
//! map, a file handle, an HTTP server answering range requests — opens a
//! document through [`ByteSource`]. The engine defines the trait; hosts
//! implement transport, which is the `FontProvider` pattern one layer down.
//! Nothing here performs any transport itself: there is no HTTP client, no
//! file I/O and no mmap call anywhere in the engine crates, because
//! `wasm32-unknown-unknown` has none of them and is a first-class target. A
//! host's own source, such as the CLI's over a file, is the host's code.
//!
//! # Synchronous, forever
//!
//! An async trait was considered and rejected. It would need a runtime the
//! workspace does not have, it would colour every function from `load` to
//! `Device`, and it would make output depend on when bytes arrived — which is
//! exactly what ruling 4 exists to prevent. The shape here is sync plus a
//! typed miss: a read the host has not fed yet returns [`SourceMiss`] naming
//! the range it wanted, and that propagates upward without ever becoming a
//! value. A native host backs the source with a mapping, which never misses,
//! or with reads at offsets, which miss only when a read fails; a wasm host
//! feeds ranges and calls again, and because parsing is pure and the store
//! caches, the retry repeats no completed work.
//!
//! # Arrival is not an input
//!
//! Ruling 4's contract extends rather than bends. The same bytes and the same
//! query sequence produce the same values, the same warnings and the same
//! pixels regardless of chunking, of how a source split its reads, or of how
//! many misses happened on the way. [`ShreddedSource`] exists to prove it:
//! it is the most hostile conforming source that can be written, and the
//! determinism suite runs over it.

use core::cell::OnceCell;
use core::fmt;
use core::ops::Range;
use core::time::Duration;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};

use crate::doc::count;
use crate::headers::{ByteAt, Further};
use crate::store::{LockExt, MutexExt};

/// A range a source could not supply.
///
/// A typed refusal in the sense of rulings 2 and 10, not an error string: it
/// names the exact bytes the engine wanted, so a host can fetch them and ask
/// again. It is never converted into a value — a slot that could not be read
/// must not become a published null, because a later read would then get the
/// miss's answer forever.
///
/// Remedy: fetch the range, feed it to the source and make the call again.
///
/// ```
/// # use tinker_pdf_cos::SourceMiss;
/// // What a source answers that was asked for bytes it does not have yet, and what a host does
/// // with that: it asks for them where they are.
/// let miss = SourceMiss::at(4096..8192);
/// let SourceMiss { needed } = miss;
/// let header = format!("Range: bytes={}-{}", needed.start, needed.end - 1);
/// assert_eq!(header, "Range: bytes=4096-8191");
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SourceMiss {
    /// The bytes the engine asked for and did not get.
    pub needed: Range<u64>,
}

impl SourceMiss {
    /// A miss naming `range`.
    #[must_use]
    pub fn at(range: Range<u64>) -> SourceMiss {
        SourceMiss { needed: range }
    }
}

impl fmt::Display for SourceMiss {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "bytes {}..{} are not available",
            self.needed.start, self.needed.end
        )
    }
}

impl std::error::Error for SourceMiss {}

/// The first range that one read wanted and did not get, noted by every
/// window that is asked for on its behalf ([`Backing::view`]).
///
/// A read that has it set read less than there is, so that nothing it found
/// may be kept: the bytes are only not here yet.
pub(crate) type Missed = OnceCell<SourceMiss>;

/// How many ranges a document's source has not supplied so far, on every
/// thread, counted where they are asked for.
///
/// For whoever keeps something made of a document past the call that made it:
/// where the count has moved since the first read for it, some of what was
/// read may have been null for want of its bytes, and what was made of it is
/// that call's answer and no other's. It is the same handle however often it is
/// copied, and stays at zero for a document whose bytes are all in hand.
///
/// **Plumbing, not the surface**: those that keep something are this crate and
/// the facade.
#[doc(hidden)]
#[derive(Clone, Debug, Default)]
pub struct Misses(Option<Arc<Missing>>);

/// What [`Misses`] is a handle of.
#[derive(Debug, Default)]
struct Missing {
    count: AtomicU64,
    /// The last of them.
    last: Mutex<Option<SourceMiss>>,
}

impl Misses {
    /// The count now, to be held against a later one.
    #[must_use]
    pub fn so_far(&self) -> u64 {
        let missing = self.0.as_ref();
        missing.map_or(0, |missing| missing.count.load(Ordering::Acquire))
    }

    /// What is read of the document from here on.
    #[must_use]
    pub fn from_now(&self) -> ReadSince {
        ReadSince {
            misses: self.clone(),
            before: self.so_far(),
        }
    }

    /// One more range that did not come.
    fn count(&self, miss: &SourceMiss) {
        if let Some(missing) = &self.0 {
            *missing.last.lock_safe() = Some(miss.clone());
            // After the range, which whoever sees the count move finds.
            missing.count.fetch_add(1, Ordering::Release);
        }
    }
}

/// What has been read of a document since [`Misses::from_now`]: what a reader
/// asks before it keeps or warns of what it found.
#[doc(hidden)]
#[derive(Clone, Debug, Default)]
pub struct ReadSince {
    misses: Misses,
    before: u64,
}

impl ReadSince {
    /// Whether every range asked for since then, on whatever thread, has come.
    #[must_use]
    pub fn is_whole(&self) -> bool {
        self.misses.so_far() == self.before
    }

    /// The last range asked for since then that has not come, where one has not.
    #[must_use]
    pub fn missed(&self) -> Option<SourceMiss> {
        if self.is_whole() {
            return None;
        }
        self.misses.0.as_ref()?.last.lock_safe().clone()
    }
}

/// A document's bytes, as ranges a host can answer.
///
/// Not an I/O trait: it performs no transport, blocks on nothing, and on wasm
/// is backed by memory the host has already fetched.
///
/// A document whose bytes are fetched as they are needed, by whatever a program has for that:
///
/// ```
/// # use std::ops::Range;
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{pages, ByteSource, CosDocument, DocumentBuilder, SourceMiss};
/// # let mut builder = DocumentBuilder::new();
/// # for _ in 0..3 {
/// #     builder.add_page(200.0, 100.0, |_| {});
/// # }
/// # let file = builder.finish();
/// struct Fetched<F> {
///     len: u64,
///     fetch: F,
/// }
///
/// impl<F: Fn(Range<u64>) -> Option<Vec<u8>> + Send + Sync> ByteSource for Fetched<F> {
///     fn len(&self) -> u64 {
///         self.len
///     }
///
///     fn read(&self, range: Range<u64>) -> Result<Arc<[u8]>, SourceMiss> {
///         let inside = range.start.min(self.len)..range.end.min(self.len);
///         let bytes = (self.fetch)(inside).ok_or(SourceMiss { needed: range })?;
///         Ok(bytes.into())
///     }
/// }
///
/// let len = file.len() as u64;
/// let fetch = move |range: Range<u64>| {
///     file.get(range.start as usize..range.end as usize).map(<[u8]>::to_vec)
/// };
/// let document = CosDocument::open_source(Arc::new(Fetched { len, fetch }))?;
/// assert_eq!(pages::count(&document), 3);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub trait ByteSource: Send + Sync {
    /// How many bytes the whole document has.
    ///
    /// Fixed for the life of the source. Every offset in a PDF is measured
    /// against the end of the file, so a length that moved would move the
    /// document under the reader.
    fn len(&self) -> u64;

    /// Whether the document has no bytes at all.
    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The bytes at the start of `range`, or a miss naming what was wanted.
    ///
    /// A source may return **fewer** bytes than asked for, exactly as a
    /// POSIX read may, and callers loop until they have the range or miss. It
    /// must never return zero bytes for a non-empty range that lies inside
    /// [`ByteSource::len`], because a caller looping on that would not
    /// terminate. A range past the end is clamped, and one entirely past the
    /// end is empty rather than a miss: end of file is a fact about the
    /// document, not a failure to fetch.
    fn read(&self, range: Range<u64>) -> Result<Arc<[u8]>, SourceMiss>;
}

impl<T: ByteSource + ?Sized> ByteSource for Arc<T> {
    fn len(&self) -> u64 {
        (**self).len()
    }

    fn read(&self, range: Range<u64>) -> Result<Arc<[u8]>, SourceMiss> {
        (**self).read(range)
    }
}

/// The degenerate source: bytes already in memory.
///
/// This is today's contract, which is why `Document::open(bytes)` keeps its
/// exact signature. It never misses and never returns a short read.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{ByteSource, CosDocument, DocumentBuilder, SliceSource};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let file = builder.finish();
/// let source = SliceSource::new(file.clone());
/// assert_eq!(source.len(), file.len() as u64);
/// assert_eq!(source.read(0..5)?[..], *b"%PDF-");
/// // A read past the end has what there is, and the bytes are one copy, however many hold them.
/// assert_eq!(source.read(source.len() - 2..source.len() + 100)?.len(), 2);
/// let bytes = source.bytes();
/// let document = CosDocument::open_source(Arc::new(source))?;
/// assert!(document.is_streamed());
/// assert_eq!(document.bytes(), &bytes[..]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug)]
pub struct SliceSource {
    bytes: Arc<[u8]>,
}

impl SliceSource {
    /// A source over `bytes`.
    #[must_use]
    pub fn new(bytes: impl Into<Arc<[u8]>>) -> SliceSource {
        SliceSource {
            bytes: bytes.into(),
        }
    }

    /// The bytes behind it, shared rather than copied.
    #[must_use]
    pub fn bytes(&self) -> Arc<[u8]> {
        Arc::clone(&self.bytes)
    }
}

impl ByteSource for SliceSource {
    fn len(&self) -> u64 {
        self.bytes.len() as u64
    }

    fn read(&self, range: Range<u64>) -> Result<Arc<[u8]>, SourceMiss> {
        Ok(Arc::from(clamped(&self.bytes, &range)))
    }
}

/// The first `len` bytes of a source ([`Backing::front`]).
struct Front {
    source: Arc<dyn ByteSource>,
    len: u64,
}

impl ByteSource for Front {
    fn len(&self) -> u64 {
        self.len
    }

    fn read(&self, range: Range<u64>) -> Result<Arc<[u8]>, SourceMiss> {
        let end = range.end.min(self.len);
        self.source.read(range.start.min(end)..end)
    }
}

/// The bytes of `range` inside `buf`, clamped to it.
fn clamped<'a>(buf: &'a [u8], range: &Range<u64>) -> &'a [u8] {
    let start = usize::try_from(range.start)
        .unwrap_or(usize::MAX)
        .min(buf.len());
    let end = usize::try_from(range.end)
        .unwrap_or(usize::MAX)
        .min(buf.len())
        .max(start);
    buf.get(start..end).unwrap_or(&[])
}

/// A source that records what was asked of the one underneath it.
///
/// The instrument the byte budgets are measured with. It changes no value it
/// passes through — ruling 4 would not survive a counter that did — so a
/// document opened over one is the same document, byte for byte, as the same
/// document opened over the source it wraps.
///
/// What it takes to show the first page of a long document over a slow link:
///
/// ```
/// # use std::sync::Arc;
/// # use std::time::Duration;
/// # use tinker_pdf_cos::{
/// #     pages, CosDocument, CountingSource, DocumentBuilder, DocumentEditor, SliceSource,
/// #     WriteOptions,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # for _ in 0..200 {
/// #     builder.add_page(200.0, 100.0, |page| page.raw(&b"0 0 m 100 50 l S\n".repeat(20)));
/// # }
/// # let editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # let file = editor.save(&WriteOptions { linearize: true, ..WriteOptions::default() });
/// # let len = file.len() as u64;
/// // `file` was written for its first page to come first.
/// let source = Arc::new(CountingSource::new(SliceSource::new(file)));
/// let document = CosDocument::open_source(source.clone())?;
/// let page = pages::at(&document, 0).ok_or("no page")?;
/// pages::content_bytes(&document, &page);
/// assert!(source.bytes_read() * 5 < len);
/// assert!(!source.touched(&(len - 1000..len)), "nothing of its end was asked for");
///
/// // A tenth of a second to each request, and ten million bits a second.
/// let took = source.link_time(Duration::from_millis(100), 10_000_000);
/// assert!(took > Duration::from_millis(100) * source.reads() as u32);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub struct CountingSource<S> {
    inner: S,
    reads: Mutex<Vec<Range<u64>>>,
}

impl<S: ByteSource> CountingSource<S> {
    /// Wraps `inner`, counting from zero.
    pub fn new(inner: S) -> CountingSource<S> {
        CountingSource {
            inner,
            reads: Mutex::new(Vec::new()),
        }
    }

    /// Every range asked for, in the order it was asked for.
    ///
    /// The order is a diagnostic and never an input: two runs that fetch the
    /// same bytes in a different order produce the same document.
    ///
    /// ```
    /// # use tinker_pdf_cos::{ByteSource, CountingSource, SliceSource};
    /// let source = CountingSource::new(SliceSource::new(vec![0; 100]));
    /// source.read(0..10)?;
    /// source.reset(); // what comes now is what is counted
    /// source.read(40..60)?;
    /// source.read(90..100)?;
    /// assert_eq!(source.ranges(), [40..60, 90..100]);
    /// assert_eq!((source.reads(), source.bytes_read()), (2, 30));
    /// assert_eq!(source.touching(&(50..95)), [40..60, 90..100]);
    /// # Ok::<(), tinker_pdf_cos::SourceMiss>(())
    /// ```
    #[must_use]
    pub fn ranges(&self) -> Vec<Range<u64>> {
        self.reads.lock_safe().clone()
    }

    /// How many reads reached the source underneath.
    #[must_use]
    pub fn reads(&self) -> usize {
        self.reads.lock_safe().len()
    }

    /// How many bytes were asked for in total, counting a byte twice when it
    /// was fetched twice.
    ///
    /// The gross figure on purpose: a chunk cache that re-fetched what it
    /// already held would be invisible in a de-duplicated one, and the cache
    /// is the thing being measured.
    #[must_use]
    pub fn bytes_read(&self) -> u64 {
        self.reads
            .lock_safe()
            .iter()
            .map(|r| r.end.saturating_sub(r.start))
            .sum()
    }

    /// Whether any read overlapped `range`.
    ///
    /// What "not one read touches the tail" is asserted with.
    #[must_use]
    pub fn touched(&self, range: &Range<u64>) -> bool {
        self.reads
            .lock_safe()
            .iter()
            .any(|read| read.start < range.end && range.start < read.end)
    }

    /// The reads that overlapped `range`, for a failure message that says
    /// which ones did.
    #[must_use]
    pub fn touching(&self, range: &Range<u64>) -> Vec<Range<u64>> {
        self.reads
            .lock_safe()
            .iter()
            .filter(|read| read.start < range.end && range.start < read.end)
            .cloned()
            .collect()
    }

    /// What the reads counted so far cost over a link of `latency` a request
    /// and `bits_per_second` of bandwidth: the reads times the latency, and
    /// the bytes, gross as [`CountingSource::bytes_read`] counts them, over the
    /// bandwidth.
    ///
    /// A model and never a wait: the trait is synchronous, so each read is a
    /// round trip that ends before the next begins, and nothing sleeps. At 10
    /// Mbit/s a byte is exactly 800 ns. A bandwidth of zero answers
    /// `Duration::MAX`, as a link that carries nothing never delivers.
    #[must_use]
    pub fn link_time(&self, latency: Duration, bits_per_second: u64) -> Duration {
        if bits_per_second == 0 {
            return Duration::MAX;
        }
        let reads = u32::try_from(self.reads()).unwrap_or(u32::MAX);
        let nanos = u128::from(self.bytes_read()) * 8 * 1_000_000_000 / u128::from(bits_per_second);
        let transfer = Duration::from_nanos(u64::try_from(nanos).unwrap_or(u64::MAX));
        latency.saturating_mul(reads).saturating_add(transfer)
    }

    /// Forgets what has been counted so far, so a measurement can start at a
    /// point other than `open`.
    pub fn reset(&self) {
        self.reads.lock_safe().clear();
    }
}

impl<S: ByteSource> ByteSource for CountingSource<S> {
    fn len(&self) -> u64 {
        self.inner.len()
    }

    fn read(&self, range: Range<u64>) -> Result<Arc<[u8]>, SourceMiss> {
        let got = self.inner.read(range.clone())?;
        // What arrived rather than what was asked for: a short read costs the
        // bytes it delivered, and a budget measured on the request would flatter
        // a source that answers in slices.
        let start = range.start.min(self.inner.len());
        let end = start.saturating_add(got.len() as u64);
        self.reads.lock_safe().push(start..end);
        Ok(got)
    }
}

/// The most hostile source that still conforms.
///
/// It never serves a range whole when it can serve it in pieces: every read
/// of more than one byte comes back as exactly one byte, so a caller that
/// forgot to loop stalls immediately and a caller that assumed it got what it
/// asked for reads the wrong bytes. Nothing is reordered and nothing is
/// withheld, because a source that lied about the bytes would be testing the
/// wrong thing — what is being tested is that arrival is not an input.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     pages, ByteSource, CosDocument, DocumentBuilder, ShreddedSource, SliceSource,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| page.raw(b"0 0 100 50 re f"));
/// # let file = builder.finish();
/// let shredded = ShreddedSource::new(SliceSource::new(file.clone()));
/// assert_eq!(shredded.read(0..1000)?.len(), 1, "a byte at a time, whatever is asked for");
/// // A document is the same however its bytes come.
/// let document = CosDocument::open_source(Arc::new(shredded))?;
/// let content = |document: &CosDocument| {
///     pages::at(document, 0).map(|page| pages::content_bytes(document, &page))
/// };
/// assert_eq!(content(&document), content(&CosDocument::open(file)?));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub struct ShreddedSource<S> {
    inner: S,
}

impl<S: ByteSource> ShreddedSource<S> {
    /// Wraps `inner`, splitting every read it passes on.
    pub fn new(inner: S) -> ShreddedSource<S> {
        ShreddedSource { inner }
    }
}

impl<S: ByteSource> ByteSource for ShreddedSource<S> {
    fn len(&self) -> u64 {
        self.inner.len()
    }

    fn read(&self, range: Range<u64>) -> Result<Arc<[u8]>, SourceMiss> {
        let end = range.end.min(range.start.saturating_add(1));
        self.inner.read(range.start..end)
    }
}

/// How many bytes one cached chunk holds.
///
/// Fixed and aligned, so the byte counter measures policy rather than luck:
/// the same document over the same source fetches the same chunks in the same
/// order whatever order its objects are read in. One page, which is also
/// [`crate::limits::MAX_HEADER_SCAN`] -- the head window is exactly one chunk,
/// and a budget that had to explain a granularity nothing else uses would be a
/// budget nobody could check.
///
/// ```
/// # use std::ops::Range;
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{CosDocument, CountingSource, DocumentBuilder, SliceSource, CHUNK_SIZE};
/// # let mut builder = DocumentBuilder::new();
/// # for _ in 0..200 {
/// #     builder.add_page(200.0, 100.0, |_| {});
/// # }
/// # let source = Arc::new(CountingSource::new(SliceSource::new(builder.finish())));
/// // A host that fetches more than it is asked for fetches whole chunks,
/// let widened = |range: Range<u64>| {
///     range.start / CHUNK_SIZE * CHUNK_SIZE..range.end.next_multiple_of(CHUNK_SIZE)
/// };
/// assert_eq!(widened(5000..9000), 4096..12288);
/// // since what is read of a document is asked for by them.
/// CosDocument::open_source(source.clone())?;
/// assert!(source.ranges().iter().all(|range| range.start % CHUNK_SIZE == 0));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub const CHUNK_SIZE: u64 = 4096;

/// Where a document's bytes live: all of them, a cache over a source, or the
/// segments of a document and the updates appended to it.
///
/// The whole-buffer arm is today's contract and costs nothing new. The chunked
/// arm fetches fixed aligned chunks, each fetched once and kept, so repeated
/// small reads coalesce, and the chunks a read lacks in a row are fetched with
/// one read; until something needs every byte: then it holds the whole
/// document once, in place of its chunks, and cuts every later read from it.
/// The segmented arm holds every byte as it was handed in, an original and
/// each section appended to it, and joins them only for an operation that
/// needs every byte. Which arm a document has changes which ranges are fetched
/// or copied and never a value, which is the invariant the determinism suite
/// runs over a shredded source to prove, and `reopen.rs` over segments.
pub(crate) enum Backing {
    /// Every byte, in hand.
    Whole(Arc<[u8]>),
    /// A chunk cache over a source that may not have them all yet.
    Chunked(ChunkCache),
    /// Every byte, in hand as segments.
    Segments(Segments),
}

/// A document's bytes as segments, all in hand: an original, then each
/// update appended to it, in order, each shared as it was handed in.
///
/// A read inside one segment is that segment's bytes, borrowed as a buffer's
/// read borrows the buffer ([`Bytes::Segmented`]); a read across a seam
/// gathers its own range and nothing more; and an operation that needs every
/// byte joins the segments once and keeps the join, as a chunk cache keeps its
/// whole. One segment is its own whole and is never copied.
pub(crate) struct Segments {
    /// Each segment, with the offset in the document it starts at. None is
    /// empty, so each byte of the document is in exactly one.
    parts: Vec<(u64, Arc<[u8]>)>,
    /// How many bytes they hold together.
    len: u64,
    /// The segments joined, once something has needed every byte.
    whole: OnceLock<Arc<[u8]>>,
    /// What joining has cost, for the guard.
    #[cfg(test)]
    pub(crate) copied: SeamCopies,
}

/// The bytes a segmented backing copied to put segments together, counted
/// for `opening_over_two_segments_copies_neither`.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct SeamCopies {
    /// Bytes gathered into a read that crossed a seam.
    pub(crate) gathered: std::sync::atomic::AtomicU64,
    /// Bytes copied into the whole document.
    pub(crate) joined: std::sync::atomic::AtomicU64,
}

impl Segments {
    fn new(parts: Vec<Arc<[u8]>>) -> Segments {
        let mut at = 0u64;
        let parts = parts
            .into_iter()
            .filter(|part| !part.is_empty())
            .map(|part| {
                let start = at;
                at = at.saturating_add(part.len() as u64);
                (start, part)
            })
            .collect();
        Segments {
            parts,
            len: at,
            whole: OnceLock::new(),
            #[cfg(test)]
            copied: SeamCopies::default(),
        }
    }

    /// The segment holding byte `at`, with its start: the last one for an
    /// offset at or past the end, and none for a document with no bytes.
    fn holding(&self, at: u64) -> Option<(u64, &Arc<[u8]>)> {
        let index = self.parts.partition_point(|(start, _)| *start <= at);
        self.parts
            .get(index.checked_sub(1)?)
            .map(|(start, part)| (*start, part))
    }

    /// The bytes of `start..end`, which lies inside the document, copied out:
    /// from the one segment that holds them, or gathered across the seams
    /// between the ones that do.
    fn copy(&self, start: u64, end: u64) -> Vec<u8> {
        let mut out = Vec::with_capacity(usize::try_from(end.saturating_sub(start)).unwrap_or(0));
        let mut at = start;
        let mut pieces = 0u32;
        while at < end {
            let Some((first, part)) = self.holding(at) else {
                break;
            };
            let from = usize::try_from(at - first).unwrap_or(usize::MAX);
            let to = usize::try_from(end.saturating_sub(first))
                .unwrap_or(usize::MAX)
                .min(part.len());
            let Some(bytes) = part.get(from..to).filter(|bytes| !bytes.is_empty()) else {
                break;
            };
            out.extend_from_slice(bytes);
            at = first.saturating_add(to as u64);
            pieces += 1;
        }
        #[cfg(test)]
        if pieces > 1 {
            self.copied
                .gathered
                .fetch_add(out.len() as u64, Ordering::Relaxed);
        }
        let _ = pieces;
        out
    }

    /// Every byte: the one segment, or the segments joined once.
    fn materialise(&self) -> Arc<[u8]> {
        let whole = self.whole.get_or_init(|| match self.parts.as_slice() {
            [] => Arc::from(&[][..]),
            [(_, only)] => Arc::clone(only),
            parts => {
                let mut joined = Vec::with_capacity(usize::try_from(self.len).unwrap_or(0));
                for (_, part) in parts {
                    joined.extend_from_slice(part);
                }
                #[cfg(test)]
                self.copied
                    .joined
                    .fetch_add(joined.len() as u64, Ordering::Relaxed);
                Arc::from(joined)
            }
        });
        Arc::clone(whole)
    }
}

/// Fixed-granularity chunks over a [`ByteSource`].
pub(crate) struct ChunkCache {
    source: Arc<dyn ByteSource>,
    len: u64,
    /// Chunk index to its bytes. Only complete chunks are published: a
    /// half-filled chunk cached after a miss would answer later reads with the
    /// bytes that happened to arrive first, which is the miss's answer baked
    /// in forever. Empty once `whole` is set, which holds them all.
    chunks: RwLock<BTreeMap<u64, Arc<[u8]>>>,
    /// The whole document, once something has needed all of it; every read
    /// after that is cut from it.
    whole: OnceLock<Arc<[u8]>>,
    /// Whether that has happened, readable without materialising it.
    fetched_whole: AtomicBool,
    /// The ranges the source has not supplied.
    misses: Misses,
}

impl Backing {
    /// Bytes already in hand.
    pub(crate) fn whole_buffer(bytes: Arc<[u8]>) -> Backing {
        Backing::Whole(bytes)
    }

    /// A chunk cache over `source`.
    pub(crate) fn chunked(source: Arc<dyn ByteSource>) -> Backing {
        let len = source.len();
        Backing::Chunked(ChunkCache {
            source,
            len,
            chunks: RwLock::new(BTreeMap::new()),
            whole: OnceLock::new(),
            fetched_whole: AtomicBool::new(false),
            misses: Misses(Some(Arc::default())),
        })
    }

    /// Segments in hand, in document order: an original and the updates
    /// appended to it, each kept as it is.
    pub(crate) fn segments(parts: Vec<Arc<[u8]>>) -> Backing {
        Backing::Segments(Segments::new(parts))
    }

    /// The same bytes for the document opened over them again: those in hand
    /// shared, those among them that a source has given, and the rest asked of it.
    pub(crate) fn again(&self) -> Backing {
        match self {
            Backing::Whole(bytes) => Backing::whole_buffer(Arc::clone(bytes)),
            Backing::Chunked(cache) => Backing::Chunked(cache.again()),
            Backing::Segments(_) => Backing::segments(self.parts().unwrap_or_default()),
        }
    }

    /// The bytes as segments, for a document over these bytes and an update
    /// appended to them: the buffer, or each segment, shared; `None` for a
    /// chunk cache, whose bytes are not all in hand.
    pub(crate) fn parts(&self) -> Option<Vec<Arc<[u8]>>> {
        match self {
            Backing::Whole(bytes) => Some(vec![Arc::clone(bytes)]),
            Backing::Chunked(_) => None,
            Backing::Segments(segments) => Some(
                segments
                    .parts
                    .iter()
                    .map(|(_, part)| Arc::clone(part))
                    .collect(),
            ),
        }
    }

    /// The document's first `end` bytes as a backing of their own: cut from
    /// the bytes in hand, a buffer or a segment that lies inside them whole
    /// being shared, and read from the source as they are needed where they
    /// are not all in hand.
    pub(crate) fn front(&self, end: u64) -> Backing {
        let cut = |bytes: &Arc<[u8]>, end: u64| match end < bytes.len() as u64 {
            true => Arc::from(clamped(bytes, &(0..end))),
            false => Arc::clone(bytes),
        };
        match self {
            Backing::Whole(bytes) => Backing::Whole(cut(bytes, end)),
            Backing::Chunked(cache) => match cache.whole.get() {
                Some(bytes) => Backing::Whole(cut(bytes, end)),
                None => Backing::chunked(Arc::new(Front {
                    source: Arc::clone(&cache.source),
                    len: end.min(cache.len),
                })),
            },
            Backing::Segments(segments) => Backing::segments(
                segments
                    .parts
                    .iter()
                    .take_while(|(start, _)| *start < end)
                    .map(|(start, part)| cut(part, end - start))
                    .collect(),
            ),
        }
    }

    /// How many bytes the document has.
    pub(crate) fn len(&self) -> u64 {
        match self {
            Backing::Whole(bytes) => bytes.len() as u64,
            Backing::Chunked(cache) => cache.len,
            Backing::Segments(segments) => segments.len,
        }
    }

    /// Whether reads have to be fetched.
    pub(crate) fn is_streamed(&self) -> bool {
        matches!(self, Backing::Chunked(_))
    }

    /// Whether everything has been fetched, which is what a whole-file
    /// operation on a streamed document has to declare (ruling 10).
    pub(crate) fn whole_fetched(&self) -> bool {
        match self {
            Backing::Whole(_) | Backing::Segments(_) => true,
            Backing::Chunked(cache) => cache.fetched_whole.load(Ordering::Acquire),
        }
    }

    /// The count of the ranges that did not come, of which bytes in hand have none.
    pub(crate) fn misses(&self) -> Misses {
        match self {
            Backing::Whole(_) | Backing::Segments(_) => Misses::default(),
            Backing::Chunked(cache) => cache.misses.clone(),
        }
    }

    /// The bytes of `range`, clamped to the document.
    pub(crate) fn window(&self, range: Range<u64>) -> Result<Arc<[u8]>, SourceMiss> {
        match self {
            Backing::Whole(bytes) => Ok(Arc::from(clamped(bytes, &range))),
            Backing::Chunked(cache) => cache.window(range),
            Backing::Segments(segments) => {
                let start = range.start.min(segments.len);
                let end = range.end.min(segments.len).max(start);
                Ok(Arc::from(segments.copy(start, end)))
            }
        }
    }

    /// Fetches what is not in hand of `range`, clamped to the document, with
    /// the reads that a window of it takes ([`Backing::window`]).
    fn hold(&self, range: Range<u64>) -> Result<(), SourceMiss> {
        match self {
            Backing::Whole(_) | Backing::Segments(_) => Ok(()),
            Backing::Chunked(cache) if cache.whole.get().is_some() => Ok(()),
            Backing::Chunked(cache) => cache.over(&range).map(drop),
        }
    }

    /// Every byte, fetching whatever is missing.
    pub(crate) fn materialise(&self) -> Result<Arc<[u8]>, SourceMiss> {
        match self {
            Backing::Whole(bytes) => Ok(Arc::clone(bytes)),
            Backing::Chunked(cache) => cache.materialise(),
            Backing::Segments(segments) => Ok(segments.materialise()),
        }
    }

    /// The bytes of `range`, clamped to the document, read for the caller
    /// alone and kept by nothing.
    ///
    /// Straight from the source on the chunked arm: no chunk is published and
    /// none is consulted, so a pass that touches every object's header, which
    /// is what the windowed verdict is, leaves the cache holding what it held
    /// before. What it read is the caller's, and gone when the caller drops
    /// it. Once the whole document is held, it is cut from that instead.
    pub(crate) fn read_transient(&self, range: Range<u64>) -> Result<Vec<u8>, SourceMiss> {
        match self {
            Backing::Whole(bytes) => Ok(clamped(bytes, &range).to_vec()),
            Backing::Chunked(cache) => {
                if let Some(whole) = cache.whole.get() {
                    return Ok(clamped(whole, &range).to_vec());
                }
                let start = range.start.min(cache.len);
                let end = range.end.min(cache.len).max(start);
                let mut bytes = Vec::new();
                let read = cache.gather(start, end, &mut bytes);
                read.inspect_err(|miss| cache.misses.count(miss))?;
                Ok(bytes)
            }
            Backing::Segments(segments) => {
                let start = range.start.min(segments.len);
                let end = range.end.min(segments.len).max(start);
                Ok(segments.copy(start, end))
            }
        }
    }

    /// How many bytes this backing holds: the buffer, or every cached chunk
    /// and the whole document, which are never both held once a fetch of the
    /// whole has finished.
    ///
    /// The instrument for "kept by nothing", which a byte counter over the
    /// source cannot see: a read that went to the source and was then cached
    /// costs the same transport as one that was dropped.
    #[cfg(test)]
    pub(crate) fn retained(&self) -> u64 {
        match self {
            Backing::Whole(bytes) => bytes.len() as u64,
            Backing::Chunked(cache) => {
                let chunks: u64 = cache
                    .chunks
                    .read_lock()
                    .values()
                    .map(|chunk| chunk.len() as u64)
                    .sum();
                let whole = cache.whole.get().map_or(0, |bytes| bytes.len() as u64);
                chunks.saturating_add(whole)
            }
            Backing::Segments(segments) => {
                let joined = match segments.parts.as_slice() {
                    [] | [_] => 0,
                    _ => segments.whole.get().map_or(0, |bytes| bytes.len() as u64),
                };
                segments.len.saturating_add(joined)
            }
        }
    }

    /// The segments, for the guard to read what joining them cost.
    #[cfg(test)]
    pub(crate) fn segmented(&self) -> Option<&Segments> {
        match self {
            Backing::Segments(segments) => Some(segments),
            _ => None,
        }
    }

    /// This backing as bytes a windowed reader can walk, which notes in
    /// `missed` the first window that it does not get.
    ///
    /// The whole-buffer arm borrows rather than copies, which is what keeps a
    /// document opened from bytes at exactly the cost it always had; the
    /// segmented arm borrows each segment the same way.
    pub(crate) fn view<'a>(&'a self, missed: &'a Missed) -> Bytes<'a> {
        match self {
            Backing::Whole(bytes) => Bytes::Whole(bytes),
            Backing::Chunked(_) => Bytes::Streamed(self, missed),
            Backing::Segments(segments) => Bytes::Segmented(segments),
        }
    }

    /// Every byte as a slice, or nothing when a range is still absent.
    ///
    /// The shape `CosDocument::bytes` needs, which cannot return a result
    /// without changing a signature ruling 12's parity tests compare. A caller
    /// that needs to tell an empty document from bytes that were never fetched
    /// asks [`Backing::whole_fetched`]. Segments are joined for it, once.
    pub(crate) fn whole(&self) -> &[u8] {
        match self {
            Backing::Whole(bytes) => bytes,
            Backing::Chunked(cache) => cache.whole_slice(),
            Backing::Segments(segments) => {
                segments.materialise();
                segments.whole.get().map_or(&[], |bytes| bytes)
            }
        }
    }
}

impl ChunkCache {
    /// A cache of its own over the same source, which has what this one has: what
    /// a document was opened from it is opened from again, and nothing of that is
    /// asked of a source that may not answer a second time.
    fn again(&self) -> ChunkCache {
        // Before the whole is looked at, which empties them once it is there.
        let chunks = self.chunks.read_lock().clone();
        let whole = self.whole.clone();
        let is_whole = whole.get().is_some();
        ChunkCache {
            source: Arc::clone(&self.source),
            len: self.len,
            chunks: RwLock::new(if is_whole { BTreeMap::new() } else { chunks }),
            whole,
            fetched_whole: AtomicBool::new(is_whole),
            misses: Misses(Some(Arc::default())),
        }
    }

    /// The chunks `first..past`, which the cache did not hold, fetched as one
    /// range: one read, when the source answers it whole.
    ///
    /// Only whole chunks are published. A miss part-way through keeps the
    /// chunks that arrived whole before it and drops the part-filled one, as
    /// fetching them one at a time would.
    fn run(&self, first: u64, past: u64) -> Result<Vec<Arc<[u8]>>, SourceMiss> {
        let start = first.saturating_mul(CHUNK_SIZE).min(self.len);
        let end = past.saturating_mul(CHUNK_SIZE).min(self.len);
        let mut bytes = Vec::new();
        let fetched = self.gather(start, end, &mut bytes);
        if fetched.is_err() {
            // Nothing is cached until it is complete: the chunk the miss
            // stopped in is dropped.
            let whole = bytes.len() - bytes.len() % CHUNK_SIZE as usize;
            bytes.truncate(whole);
        }
        let chunks: Vec<Arc<[u8]>> = bytes.chunks(CHUNK_SIZE as usize).map(Arc::from).collect();
        let chunks = self.publish(first, chunks);
        fetched.map(|()| chunks)
    }

    /// Publishes `chunks`, consecutive from `first`, and hands back the ones
    /// to read.
    fn publish(&self, first: u64, chunks: Vec<Arc<[u8]>>) -> Vec<Arc<[u8]>> {
        let mut cached = self.chunks.write_lock();
        // A fetch of the whole that finished while these chunks were read
        // holds their bytes already, and emptied the map under this lock after
        // setting the whole: the chunks are the caller's alone, never
        // published beside it.
        if self.whole.get().is_some() {
            return chunks;
        }
        // Another thread may have fetched the same chunk meanwhile. Both read
        // the same bytes, so whichever is already there wins and this one is
        // dropped, exactly as the slot store resolves the same race.
        (first..)
            .zip(chunks)
            .map(|(index, chunk)| Arc::clone(cached.entry(index).or_insert(chunk)))
            .collect()
    }

    /// Every byte of the document, read from the source as one range, so that
    /// the bytes are held once.
    ///
    /// An answer of the whole length is kept as it is: a source that reads a
    /// file into one allocation costs no second one. A short answer is the
    /// start of a buffer of the document's length, filled in place as the
    /// rest arrives, so a source that answers a piece at a time is never
    /// joined from a copy either. The buffer's length is the host's claim, as
    /// a window's is.
    fn read_whole(&self) -> Result<Arc<[u8]>, SourceMiss> {
        let whole = 0..self.len;
        let len = usize::try_from(self.len).map_err(|_| SourceMiss::at(whole.clone()))?;
        let first = self.source.read(whole.clone())?;
        if first.len() == len {
            return Ok(first);
        }
        if first.len() > len {
            return Ok(Arc::from(&first[..len]));
        }
        if first.is_empty() {
            // As `gather` reads it: a conforming source never answers nothing
            // for a range inside its length (ruling 1).
            return Err(SourceMiss::at(whole));
        }
        let mut buffer: Arc<[u8]> = std::iter::repeat_n(0, len).collect();
        let Some(bytes) = Arc::get_mut(&mut buffer) else {
            // A buffer made here is held by nothing else.
            return Err(SourceMiss::at(whole));
        };
        bytes[..first.len()].copy_from_slice(&first);
        let mut at = first.len();
        while at < len {
            let got = self.source.read(at as u64..self.len)?;
            if got.is_empty() {
                return Err(SourceMiss::at(at as u64..self.len));
            }
            let took = got.len().min(len - at);
            bytes[at..at + took].copy_from_slice(&got[..took]);
            at += took;
        }
        Ok(buffer)
    }

    /// The bytes of `start..end`, which lies inside the document, asked of the
    /// source until it has answered all of them, onto `bytes`.
    ///
    /// The loop is the whole point of a source being allowed to answer short:
    /// bytes are gathered until the range is whole, so a source that answers
    /// one byte at a time yields the same bytes as one that answers all of
    /// them. On a miss, `bytes` ends with what arrived before it.
    fn gather(&self, start: u64, end: u64, bytes: &mut Vec<u8>) -> Result<(), SourceMiss> {
        // The length is the host's claim, so what is reserved ahead of the
        // bytes is bounded and the rest grows as they arrive (ruling 1).
        const RESERVE: usize = 1 << 20;
        let want = usize::try_from(end.saturating_sub(start)).unwrap_or(usize::MAX);
        bytes.reserve(want.min(RESERVE));
        let mut at = start;
        while at < end {
            let got = self.source.read(at..end)?;
            if got.is_empty() {
                // A conforming source never does this for a non-empty range
                // inside its length. Treating it as a miss rather than looping
                // forever is ruling 1: a hostile host is untrusted input too.
                return Err(SourceMiss::at(at..end));
            }
            // An answer longer than the range is cut to it.
            let took = got
                .len()
                .min(usize::try_from(end - at).unwrap_or(usize::MAX));
            bytes.extend_from_slice(&got[..took]);
            at = at.saturating_add(took as u64);
        }
        Ok(())
    }

    fn window(&self, range: Range<u64>) -> Result<Arc<[u8]>, SourceMiss> {
        let start = range.start.min(self.len);
        let end = range.end.min(self.len).max(start);
        if let Some(whole) = self.whole.get() {
            return Ok(Arc::from(clamped(whole, &(start..end))));
        }
        let chunks = self.over(&range)?;
        let first = start / CHUNK_SIZE;
        let mut out = Vec::with_capacity((end - start) as usize);
        for (index, chunk) in (first..).zip(&chunks) {
            let base = index.saturating_mul(CHUNK_SIZE);
            let from = start.saturating_sub(base).min(chunk.len() as u64);
            let to = end.saturating_sub(base).min(chunk.len() as u64);
            out.extend_from_slice(chunk.get(from as usize..to as usize).unwrap_or(&[]));
        }
        Ok(Arc::from(out))
    }

    /// The chunks that `range` lies over, clamped to the document.
    fn over(&self, range: &Range<u64>) -> Result<Vec<Arc<[u8]>>, SourceMiss> {
        let start = range.start.min(self.len);
        let end = range.end.min(self.len);
        if start >= end {
            return Ok(Vec::new());
        }
        let first = start / CHUNK_SIZE;
        let last = (end - 1) / CHUNK_SIZE;
        let held: Vec<Option<Arc<[u8]>>> = {
            let cached = self.chunks.read_lock();
            (first..=last)
                .map(|index| cached.get(&index).cloned())
                .collect()
        };
        // The chunks the cache holds, and each run of those it does not,
        // fetched with one read.
        let mut chunks = Vec::with_capacity(held.len());
        let mut slots = held.into_iter().peekable();
        let mut index = first;
        while let Some(slot) = slots.next() {
            if let Some(chunk) = slot {
                chunks.push(chunk);
                index += 1;
                continue;
            }
            let mut past = index + 1;
            while slots.next_if(Option::is_none).is_some() {
                past += 1;
            }
            let run = self.run(index, past);
            chunks.extend(run.inspect_err(|miss| self.misses.count(miss))?);
            index = past;
        }
        Ok(chunks)
    }

    /// Every byte, held once: read whole from the source, set in place of
    /// the chunks, which are dropped.
    fn materialise(&self) -> Result<Arc<[u8]>, SourceMiss> {
        if let Some(whole) = self.whole.get() {
            return Ok(Arc::clone(whole));
        }
        let read = self.read_whole();
        let all = read.inspect_err(|miss| self.misses.count(miss))?;
        // The bytes are set before the flag, so a reader that sees the flag
        // finds them. Another thread's whole, set first, is kept.
        let _ = self.whole.set(Arc::clone(&all));
        self.fetched_whole.store(true, Ordering::Release);
        // Emptied after the whole is set and under the lock a chunk is
        // published under, so a chunk gathered meanwhile is not published
        // beside it (`publish`).
        self.chunks.write_lock().clear();
        Ok(self.whole.get().map_or(all, Arc::clone))
    }

    fn whole_slice(&self) -> &[u8] {
        if self.materialise().is_err() {
            // Ruling 2: an absent range degrades to nothing rather than to
            // wrong bytes. The caller sees an empty document, and
            // `whole_fetched` says which of the two it is.
            return &[];
        }
        self.whole.get().map_or(&[], |bytes| bytes)
    }
}

/// Where the walker's bytes come from.
///
/// One walker, two suppliers. The whole-buffer arm hands back the whole
/// buffer for every window, so a document opened from bytes takes exactly the
/// path it always took at exactly the cost it always had; the streamed arm
/// fetches a window per section and grows it until the section parses. A
/// second walk written for streaming would be a second reading of 7.5.4 and
/// 7.5.8, and the two would disagree in private.
pub(crate) enum Bytes<'a> {
    /// Every byte, in hand.
    Whole(&'a [u8]),
    /// A chunk cache, which pays for what the walk asks for, and where the
    /// first window it does not have is noted.
    Streamed(&'a Backing, &'a Missed),
    /// Every byte, in hand as segments: a window inside one is that segment,
    /// borrowed whole as the whole-buffer arm borrows the buffer, and one
    /// across a seam is gathered.
    Segmented(&'a Segments),
}

/// Bytes covering part of a document, and the offset they start at.
pub(crate) struct Window<'a> {
    base: u64,
    held: Held<'a>,
}

enum Held<'a> {
    Borrowed(&'a [u8]),
    Owned(Arc<[u8]>),
}

impl Window<'_> {
    pub(crate) fn bytes(&self) -> &[u8] {
        match &self.held {
            Held::Borrowed(bytes) => bytes,
            Held::Owned(bytes) => bytes,
        }
    }

    /// A document offset as an offset into this window, when it lies inside.
    pub(crate) fn local(&self, at: u64) -> Option<u64> {
        let local = at.checked_sub(self.base)?;
        (local <= self.bytes().len() as u64).then_some(local)
    }

    /// A window offset back as a document offset.
    pub(crate) fn abs(&self, local: u64) -> u64 {
        self.base.saturating_add(local)
    }

    /// Where a document offset is in this window's bytes: their end for one
    /// that is past it, and their start for one that is before that.
    pub(crate) fn place(&self, at: u64) -> usize {
        let place = usize::try_from(at.saturating_sub(self.base)).unwrap_or(usize::MAX);
        place.min(self.bytes().len())
    }

    /// The document offset just past the last byte this window holds.
    pub(crate) fn end(&self) -> u64 {
        self.base.saturating_add(self.bytes().len() as u64)
    }
}

impl Bytes<'_> {
    pub(crate) fn len(&self) -> u64 {
        match self {
            Bytes::Whole(buf) => buf.len() as u64,
            Bytes::Streamed(backing, _) => backing.len(),
            Bytes::Segmented(segments) => segments.len,
        }
    }

    /// A window of at least `want` bytes from `at`, or `None` when the bytes
    /// are not available, which the walk's owner then has noted.
    ///
    /// The whole-buffer arm ignores `want` and hands back everything, which is
    /// what keeps that path free of any new cost or any new behaviour. The
    /// segmented arm hands back the segment holding `at`, whole, when it holds
    /// the `want` bytes from there — so a read that ends inside a segment sees
    /// what it would in the joined bytes, with nothing copied — and gathers
    /// `want` bytes from `at` across the seams when it does not, so a read
    /// that grows its window past a segment's end reaches the bytes after it.
    pub(crate) fn window(&self, at: u64, want: u64) -> Option<Window<'_>> {
        match self {
            Bytes::Whole(buf) => Some(Window {
                base: 0,
                held: Held::Borrowed(buf),
            }),
            Bytes::Streamed(backing, missed) => {
                let end = at.saturating_add(want).min(backing.len());
                match backing.window(at..end) {
                    Ok(bytes) => {
                        count::copied(bytes.len() as u64);
                        Some(Window {
                            base: at,
                            held: Held::Owned(bytes),
                        })
                    }
                    Err(miss) => {
                        // The first one stays: it is what the read waits for.
                        let _ = missed.set(miss);
                        None
                    }
                }
            }
            Bytes::Segmented(segments) => {
                let Some((start, part)) = segments.holding(at) else {
                    return Some(Window {
                        base: 0,
                        held: Held::Borrowed(&[]),
                    });
                };
                let end = at.saturating_add(want).min(segments.len);
                if end <= start.saturating_add(part.len() as u64) {
                    return Some(Window {
                        base: start,
                        held: Held::Borrowed(part),
                    });
                }
                count::copied(end.saturating_sub(at));
                Some(Window {
                    base: at,
                    held: Held::Owned(Arc::from(segments.copy(at, end))),
                })
            }
        }
    }
}

impl Bytes<'_> {
    /// Whether something was asked for that is not here.
    pub(crate) fn is_missed(&self) -> bool {
        matches!(self, Bytes::Streamed(_, missed) if missed.get().is_some())
    }

    /// Where the window ends that [`Bytes::window`] hands back for these.
    pub(crate) fn reach(&self, at: u64, want: u64) -> u64 {
        let end = at.saturating_add(want).min(self.len());
        match self {
            Bytes::Whole(_) => self.len(),
            Bytes::Streamed(..) => end,
            Bytes::Segmented(segments) => {
                let held = segments.holding(at);
                let held = held.map_or(0, |(start, part)| start + part.len() as u64);
                held.max(end)
            }
        }
    }

    /// Fetches the bytes `range` as a window of them would ([`Bytes::window`]),
    /// and puts none together; `None` when they are not available, which the
    /// walk's owner then has noted.
    pub(crate) fn hold(&self, range: Range<u64>) -> Option<()> {
        let Bytes::Streamed(backing, missed) = self else {
            return Some(());
        };
        backing
            .hold(range)
            .map_err(|miss| {
                let _ = missed.set(miss);
            })
            .ok()
    }
}

/// The bytes of a view for a look at the headers in them
/// ([`crate::headers::Headers`]): a window of it, and the next where a look
/// goes past its end.
///
/// A window of a buffer is the buffer and one of a segment the segment, with
/// nothing copied; one of a source is twice as long as the one before it, as
/// every window that turns out too short is.
pub(crate) struct Viewed<'v, 'b> {
    view: &'v Bytes<'b>,
    window: Option<Window<'v>>,
    want: u64,
}

impl<'v, 'b> Viewed<'v, 'b> {
    pub(crate) fn of(view: &'v Bytes<'b>) -> Viewed<'v, 'b> {
        Viewed {
            view,
            window: None,
            want: match view {
                Bytes::Whole(_) | Bytes::Segmented(_) => 1,
                Bytes::Streamed(..) => crate::limits::OBJECT_WINDOW,
            },
        }
    }

    fn held(&self, at: u64) -> Option<u8> {
        let window = self.window.as_ref()?;
        let local = usize::try_from(window.local(at)?).ok()?;
        window.bytes().get(local).copied()
    }
}

impl ByteAt for Viewed<'_, '_> {
    /// Bytes that are not here, which the view has noted.
    type Missing = Further;

    fn byte(&mut self, at: u64) -> Result<Option<u8>, Further> {
        if let Some(byte) = self.held(at) {
            return Ok(Some(byte));
        }
        if at >= self.view.len() {
            return Ok(None);
        }
        self.window = Some(self.view.window(at, self.want).ok_or(Further)?);
        if matches!(self.view, Bytes::Streamed(..)) {
            self.want = self.want.saturating_mul(2);
        }
        Ok(self.held(at))
    }
}

#[cfg(test)]
mod tests {
    /// **The link model charges a latency a read and the bandwidth a byte**,
    /// held to figures worked by hand: two reads of 1 000 and 4 096 bytes at
    /// 50 ms and 10 Mbit/s are 100 ms and 5 096 x 800 ns, and at 1 Mbit/s a
    /// byte is 8 us; no reads cost nothing, and no bandwidth never delivers.
    #[test]
    fn the_link_model_charges_latency_per_read_and_bandwidth_per_byte() {
        let source = CountingSource::new(SliceSource::new(vec![7u8; 10_000]));
        let latency = Duration::from_millis(50);
        assert_eq!(source.link_time(latency, 10_000_000), Duration::ZERO);

        source.read(0..1_000).expect("the first range");
        source.read(1_000..5_096).expect("the second range");
        assert_eq!((source.reads(), source.bytes_read()), (2, 5_096));
        assert_eq!(
            source.link_time(latency, 10_000_000),
            Duration::from_millis(100) + Duration::from_nanos(5_096 * 800)
        );
        assert_eq!(
            source.link_time(latency, 1_000_000),
            Duration::from_millis(100) + Duration::from_micros(5_096 * 8)
        );
        assert_eq!(
            source.link_time(Duration::ZERO, 10_000_000),
            Duration::from_nanos(4_076_800)
        );
        assert_eq!(source.link_time(latency, 0), Duration::MAX);
    }

    use super::*;
    use crate::headers::Headers;

    /// A source that answers nothing, for the miss path.
    struct Absent {
        len: u64,
    }

    impl ByteSource for Absent {
        fn len(&self) -> u64 {
            self.len
        }

        fn read(&self, range: Range<u64>) -> Result<Arc<[u8]>, SourceMiss> {
            Err(SourceMiss::at(range))
        }
    }

    #[test]
    fn a_slice_source_answers_every_range_in_full() {
        let source = SliceSource::new(&b"0123456789"[..]);
        assert_eq!(source.len(), 10);
        assert!(!source.is_empty());
        assert_eq!(&*source.read(0..10).expect("in bounds"), b"0123456789");
        assert_eq!(&*source.read(3..6).expect("in bounds"), b"345");
        assert_eq!(&*source.read(0..0).expect("empty"), b"");
    }

    /// End of file is a fact about the document, not a failure to fetch, so a
    /// range past the end clamps rather than missing. A reader looking for
    /// `startxref` in the last 64 KB of a 300-byte file asks for exactly that.
    #[test]
    fn a_range_past_the_end_clamps_rather_than_missing() {
        let source = SliceSource::new(&b"abc"[..]);
        assert_eq!(&*source.read(1..99).expect("clamped"), b"bc");
        assert_eq!(&*source.read(99..200).expect("clamped"), b"");
        // An inverted range is not a range a reader should produce, and it
        // must still not panic (ruling 1). Built rather than written, because
        // a literal inverted range is a lint.
        let inverted = Range {
            start: 2u64,
            end: 1u64,
        };
        assert_eq!(&*source.read(inverted).expect("inverted"), b"");
    }

    #[test]
    fn a_miss_names_the_range_it_wanted() {
        let source = Absent { len: 100 };
        let miss = source.read(10..20).expect_err("it answers nothing");
        assert_eq!(miss.needed, 10..20);
        assert_eq!(miss.to_string(), "bytes 10..20 are not available");
    }

    /// The counter measures what arrived, not what was asked for.
    #[test]
    fn the_counter_charges_a_short_read_for_what_it_delivered() {
        let counted = CountingSource::new(ShreddedSource::new(SliceSource::new(&b"abcdef"[..])));
        assert_eq!(&*counted.read(0..6).expect("one byte"), b"a");
        assert_eq!(counted.reads(), 1);
        assert_eq!(counted.bytes_read(), 1, "one byte arrived, not six");
        assert_eq!(counted.ranges(), vec![0..1]);
    }

    #[test]
    fn the_counter_says_which_reads_touched_a_range() {
        let counted = CountingSource::new(SliceSource::new(&b"0123456789"[..]));
        let _ = counted.read(0..4);
        let _ = counted.read(8..10);
        assert!(counted.touched(&(9..10)));
        assert_eq!(counted.touching(&(9..10)), vec![8..10]);
        assert!(!counted.touched(&(4..8)), "nothing read the middle");
        assert!(!counted.touched(&(4..4)), "an empty range touches nothing");
        assert_eq!(counted.bytes_read(), 6);
        counted.reset();
        assert_eq!(counted.reads(), 0);
        assert_eq!(counted.bytes_read(), 0);
    }

    /// The shredder never serves a range whole when it can serve it in
    /// pieces, and never serves nothing for a range that has bytes in it —
    /// which is the property that keeps a looping caller terminating.
    #[test]
    fn the_shredder_answers_one_byte_at_a_time_and_never_none() {
        let source = ShreddedSource::new(SliceSource::new(&b"abcdef"[..]));
        let mut at = 0u64;
        let mut seen = Vec::new();
        while at < source.len() {
            let got = source.read(at..source.len()).expect("in bounds");
            assert_eq!(got.len(), 1, "every read of a longer range is one byte");
            seen.extend_from_slice(&got);
            at += got.len() as u64;
        }
        assert_eq!(seen, b"abcdef");
    }

    /// A miss passes through the instruments unchanged: neither of them may
    /// turn an absent range into bytes.
    #[test]
    fn a_miss_survives_both_wrappers() {
        let counted = CountingSource::new(ShreddedSource::new(Absent { len: 50 }));
        let miss = counted.read(4..40).expect_err("nothing is available");
        assert_eq!(miss.needed, 4..5, "shredded to one byte, and still absent");
        assert_eq!(counted.bytes_read(), 0, "a miss delivers nothing");
    }

    /// The trait is object-safe and shareable, which is what a host holding
    /// one behind an `Arc` needs.
    #[test]
    fn a_source_is_shareable_behind_a_trait_object() {
        let source: Arc<dyn ByteSource> = Arc::new(SliceSource::new(&b"shared"[..]));
        let clone = Arc::clone(&source);
        assert_eq!(&*clone.read(0..6).expect("in bounds"), b"shared");
        assert_eq!(source.len(), 6);
    }

    /// `len` bytes no two neighbours of which are alike.
    fn file(len: usize) -> Arc<[u8]> {
        (0..len).map(|at| (at % 251) as u8).collect()
    }

    /// A source over `bytes` that answers at most `piece` bytes a read, and
    /// a read of every byte with `bytes` itself rather than a copy.
    struct Pieces {
        bytes: Arc<[u8]>,
        piece: usize,
    }

    impl ByteSource for Pieces {
        fn len(&self) -> u64 {
            self.bytes.len() as u64
        }

        fn read(&self, range: Range<u64>) -> Result<Arc<[u8]>, SourceMiss> {
            if range == (0..self.len()) && self.piece >= self.bytes.len() {
                return Ok(Arc::clone(&self.bytes));
            }
            let start = range.start.min(self.len());
            let end = range.end.min(start.saturating_add(self.piece as u64));
            Ok(Arc::from(clamped(&self.bytes, &(start..end))))
        }
    }

    /// The exit: a fetch of the whole over a 1 MiB source, after the reads an
    /// open makes have cached chunks at both ends, holds 1 MiB, the chunks
    /// gone; and a read after it is cut from the whole, publishing nothing.
    #[test]
    fn a_whole_file_fetch_holds_the_file_once() {
        const MIB: u64 = 1 << 20;
        let bytes = file(MIB as usize);
        let backing = Backing::chunked(Arc::new(SliceSource::new(Arc::clone(&bytes))));
        backing.window(0..100).expect("the head");
        backing.window(MIB - 100..MIB).expect("the tail");
        assert_eq!(backing.retained(), 2 * CHUNK_SIZE, "two chunks before");

        let whole = backing.materialise().expect("every byte");
        assert_eq!(&*whole, &*bytes);
        assert!(backing.whole_fetched());
        assert_eq!(backing.retained(), MIB, "the file once, its chunks dropped");

        let window = backing.window(5_000..6_000).expect("a window");
        assert_eq!(&*window, &bytes[5_000..6_000]);
        assert_eq!(backing.retained(), MIB, "a later read publishes nothing");
        assert!(Arc::ptr_eq(&backing.materialise().expect("again"), &whole));
    }

    /// A source that answers a read of every byte in one allocation hands
    /// the backing its buffer: the bytes are held once in the process.
    #[test]
    fn an_answer_of_the_whole_length_is_the_buffer_itself() {
        let bytes = file(50_000);
        let backing = Backing::chunked(Arc::new(Pieces {
            bytes: Arc::clone(&bytes),
            piece: usize::MAX,
        }));
        let whole = backing.materialise().expect("every byte");
        assert!(Arc::ptr_eq(&whole, &bytes), "the source's own allocation");
    }

    /// A source that answers a piece at a time fills one buffer of the
    /// document's length, as one that answers a byte at a time does: the same
    /// bytes, held once.
    #[test]
    fn a_short_answer_fills_the_buffer_in_place() {
        let bytes = file(50_000);
        let pieces = Backing::chunked(Arc::new(Pieces {
            bytes: Arc::clone(&bytes),
            piece: 7_000,
        }));
        assert_eq!(&*pieces.materialise().expect("every byte"), &*bytes);
        assert_eq!(pieces.retained(), bytes.len() as u64);

        let small = file(3_000);
        let shredded = Backing::chunked(Arc::new(ShreddedSource::new(SliceSource::new(
            Arc::clone(&small),
        ))));
        assert_eq!(&*shredded.materialise().expect("every byte"), &*small);
        assert_eq!(shredded.retained(), small.len() as u64);

        let absent = Backing::chunked(Arc::new(Absent { len: 10 }));
        assert_eq!(
            absent.materialise().expect_err("nothing arrives").needed,
            0..10
        );
        assert!(!absent.whole_fetched());
    }

    /// A source that, asked for the first chunk past the head, has the
    /// backing it feeds fetch the whole before it answers: a chunk in flight
    /// when the chunk map is emptied.
    struct Racing {
        bytes: Arc<[u8]>,
        backing: OnceLock<std::sync::Weak<Backing>>,
        raced: AtomicBool,
    }

    impl ByteSource for Racing {
        fn len(&self) -> u64 {
            self.bytes.len() as u64
        }

        fn read(&self, range: Range<u64>) -> Result<Arc<[u8]>, SourceMiss> {
            if range.start >= CHUNK_SIZE && !self.raced.swap(true, Ordering::SeqCst) {
                if let Some(backing) = self.backing.get().and_then(std::sync::Weak::upgrade) {
                    backing.materialise()?;
                }
            }
            Ok(Arc::from(clamped(&self.bytes, &range)))
        }
    }

    /// A chunk read while a fetch of the whole finishes answers its reader
    /// and is not published beside the whole: the file stays held once.
    #[test]
    fn a_chunk_in_flight_when_the_whole_arrives_is_not_published() {
        let bytes = file(20_000);
        let source = Arc::new(Racing {
            bytes: Arc::clone(&bytes),
            backing: OnceLock::new(),
            raced: AtomicBool::new(false),
        });
        let backing = Arc::new(Backing::chunked(source.clone()));
        source
            .backing
            .set(Arc::downgrade(&backing))
            .expect("set once");
        let window = backing
            .window(CHUNK_SIZE + 10..CHUNK_SIZE + 20)
            .expect("the window");
        assert_eq!(&*window, &bytes[4_106..4_116]);
        assert!(source.raced.load(Ordering::SeqCst), "the race was run");
        assert!(backing.whole_fetched());
        assert_eq!(backing.retained(), bytes.len() as u64, "no chunk beside it");
    }

    /// Once the whole is held, a window and a transient read are cut from it
    /// and the source is not asked again.
    #[test]
    fn reads_after_a_whole_fetch_do_not_reach_the_source() {
        let bytes = file(30_000);
        let source = Arc::new(CountingSource::new(SliceSource::new(Arc::clone(&bytes))));
        let backing = Backing::chunked(source.clone());
        backing.materialise().expect("every byte");
        let reads = source.reads();
        assert_eq!(
            &*backing.window(9_000..9_500).expect("a window"),
            &bytes[9_000..9_500]
        );
        assert_eq!(
            backing.read_transient(100..200).expect("a transient read"),
            &bytes[100..200]
        );
        assert_eq!(source.reads(), reads, "the source was not asked again");
    }

    /// A chunk cache over `bytes`, and the counter that sees its every read.
    fn counted(bytes: &Arc<[u8]>) -> (Arc<CountingSource<SliceSource>>, Backing) {
        let source = Arc::new(CountingSource::new(SliceSource::new(Arc::clone(bytes))));
        let backing = Backing::chunked(source.clone());
        (source, backing)
    }

    /// The exit: a window over chunks the cache does not hold is one read,
    /// from its first chunk's start to its last chunk's end and no further,
    /// and each chunk is published whole.
    #[test]
    fn a_window_over_missing_chunks_is_one_read() {
        const C: u64 = CHUNK_SIZE;
        let bytes = file(10 * C as usize + 500);
        let (source, backing) = counted(&bytes);
        let window = backing.window(100..3 * C + 100).expect("four chunks");
        assert_eq!(&*window, &bytes[100..3 * C as usize + 100]);
        assert_eq!(source.ranges(), vec![0..4 * C], "one read of the four");
        assert_eq!(backing.retained(), 4 * C, "each chunk published");

        backing.window(C..2 * C).expect("a cached chunk");
        assert_eq!(source.reads(), 1, "what the cache holds is not read again");

        // The document's last chunk is short, and the run ends with it.
        let len = bytes.len() as u64;
        let tail = backing.window(9 * C + 10..len).expect("the last two");
        assert_eq!(&*tail, &bytes[9 * C as usize + 10..]);
        assert_eq!(source.ranges(), vec![0..4 * C, 9 * C..len]);
        assert_eq!(backing.retained(), 5 * C + 500);
    }

    /// A chunk the cache holds splits the missing chunks around it into two
    /// runs, each one read.
    #[test]
    fn a_cached_chunk_splits_a_window_into_two_reads() {
        const C: u64 = CHUNK_SIZE;
        let bytes = file(6 * C as usize);
        let (source, backing) = counted(&bytes);
        backing.window(2 * C + 5..2 * C + 6).expect("chunk 2");
        source.reset();

        let window = backing.window(0..5 * C).expect("chunks 0 to 4");
        assert_eq!(&*window, &bytes[..5 * C as usize]);
        assert_eq!(
            source.ranges(),
            vec![0..2 * C, 3 * C..5 * C],
            "the runs either side of the cached chunk"
        );
        assert_eq!(backing.retained(), 5 * C);
    }

    /// A source that answers short is asked again from where it stopped,
    /// across the run's chunk boundaries as within one chunk.
    #[test]
    fn a_short_reading_source_still_fills_a_coalesced_run() {
        const C: u64 = CHUNK_SIZE;
        let bytes = file(4 * C as usize);
        let source = Arc::new(CountingSource::new(Pieces {
            bytes: Arc::clone(&bytes),
            piece: 1_000,
        }));
        let backing = Backing::chunked(source.clone());
        let window = backing.window(10..3 * C - 10).expect("three chunks");
        assert_eq!(&*window, &bytes[10..3 * C as usize - 10]);
        // 12,288 bytes in answers of at most 1,000 are thirteen reads, where
        // the three chunks read one at a time are fifteen.
        assert_eq!(source.reads(), 13);
        assert_eq!(source.bytes_read(), 3 * C);
        assert_eq!(backing.retained(), 3 * C, "three whole chunks");

        let small = file(2 * C as usize + 7);
        let shredded = Backing::chunked(Arc::new(ShreddedSource::new(SliceSource::new(
            Arc::clone(&small),
        ))));
        let all = 0..small.len() as u64;
        assert_eq!(&*shredded.window(all).expect("a byte at a time"), &*small);
        assert_eq!(shredded.retained(), small.len() as u64);
    }

    /// A source with the bytes before `upto` and none from there on, as a
    /// host has that has fetched a prefix; `upto` moves as more arrives.
    struct Prefix {
        bytes: Arc<[u8]>,
        upto: std::sync::atomic::AtomicU64,
    }

    impl ByteSource for Prefix {
        fn len(&self) -> u64 {
            self.bytes.len() as u64
        }

        fn read(&self, range: Range<u64>) -> Result<Arc<[u8]>, SourceMiss> {
            let upto = self.upto.load(Ordering::SeqCst);
            if range.start >= upto && range.start < self.len() {
                return Err(SourceMiss::at(range));
            }
            let end = range.end.min(upto);
            Ok(Arc::from(clamped(&self.bytes, &(range.start..end))))
        }
    }

    /// A miss part-way through a run keeps the chunks that arrived whole
    /// before it, drops the one it stopped in, and names the rest of the run;
    /// the retry reads from the dropped chunk's start.
    #[test]
    fn a_miss_inside_a_run_publishes_only_whole_chunks() {
        const C: u64 = CHUNK_SIZE;
        let bytes = file(5 * C as usize);
        let prefix = Arc::new(Prefix {
            bytes: Arc::clone(&bytes),
            upto: std::sync::atomic::AtomicU64::new(2 * C + 100),
        });
        let source = Arc::new(CountingSource::new(Arc::clone(&prefix)));
        let backing = Backing::chunked(source.clone());

        let miss = backing.window(0..4 * C).expect_err("chunk 2 stops short");
        assert_eq!(miss.needed, 2 * C + 100..4 * C, "the rest of the run");
        assert_eq!(backing.retained(), 2 * C, "chunks 0 and 1, and none of 2");

        prefix.upto.store(bytes.len() as u64, Ordering::SeqCst);
        source.reset();
        let window = backing.window(0..4 * C).expect("every byte has arrived");
        assert_eq!(&*window, &bytes[..4 * C as usize]);
        assert_eq!(
            source.ranges(),
            vec![2 * C..4 * C],
            "from the dropped chunk's start"
        );
        assert_eq!(backing.retained(), 4 * C);
    }

    // ---- segments --------------------------------------------------------

    /// **A segmented backing reads as the joined bytes.** Over segments cut
    /// every way — not at all, after one byte, a run of one-byte segments, one
    /// large, empty ones between, every few bytes — every window, transient
    /// read and walker's window, at every offset up to past the end and at
    /// every length, inside one segment or across one seam or several, holds
    /// what the joined bytes hold there; every header lexed across a seam is
    /// the joined bytes' header; and the whole is the joined bytes.
    #[test]
    fn windows_over_segments_are_the_joined_bytes() {
        let text: Vec<u8> =
            b"%PDF-1.7\n1 0 obj\n<< /A 1 >>\nendobj\n12 0 obj\n42\nendobj\n%%EOF\n".repeat(3);
        let cuts: [Vec<usize>; 6] = [
            vec![],
            vec![1],
            vec![5, 6, 7],
            vec![40],
            vec![17, 17, 30, 31, 95],
            (1..text.len()).step_by(9).collect(),
        ];
        let whole = Backing::whole_buffer(Arc::from(text.as_slice()));
        let len = text.len() as u64;
        for cut in cuts {
            let mut parts: Vec<Arc<[u8]>> = Vec::new();
            let mut from = 0usize;
            for &to in &cut {
                parts.push(Arc::from(&text[from..to]));
                parts.push(Arc::from(&[][..]));
                from = to;
            }
            parts.push(Arc::from(&text[from..]));
            let segmented = Backing::segments(parts);
            assert_eq!(segmented.len(), len, "{cut:?}");
            assert!(!segmented.is_streamed() && segmented.whole_fetched());

            for start in 0..=len + 2 {
                for width in [0u64, 1, 2, 3, 8, 13, 40, 200] {
                    let range = start..start + width;
                    assert_eq!(
                        segmented.window(range.clone()).ok().as_deref(),
                        whole.window(range.clone()).ok().as_deref(),
                        "the window {range:?} over {cut:?}"
                    );
                    assert_eq!(
                        segmented.read_transient(range.clone()).ok(),
                        whole.read_transient(range.clone()).ok(),
                        "the transient read {range:?} over {cut:?}"
                    );
                    let missed = Missed::new();
                    let view = segmented.view(&missed);
                    let window = view.window(start, width).expect("every byte is in hand");
                    match window.local(start) {
                        Some(local) => {
                            let held = window.bytes().get(local as usize..).unwrap_or_default();
                            let want = (width as usize).min(text.len() - start as usize);
                            assert!(
                                held.len() >= want,
                                "the walker's window {range:?} over {cut:?} holds {} of {want}",
                                held.len()
                            );
                            assert_eq!(
                                held,
                                &text[start as usize..start as usize + held.len()],
                                "the walker's window {range:?} over {cut:?}"
                            );
                        }
                        None => assert!(start > len, "{range:?} over {cut:?}"),
                    }
                }
                let missed = Missed::new();
                let view = segmented.view(&missed);
                assert_eq!(
                    Headers::default().at(&mut Viewed::of(&view), start),
                    Ok(crate::xref::object_header_at(&text, start)),
                    "the header at {start} over {cut:?}"
                );
            }
            assert_eq!(
                segmented.materialise().ok().as_deref(),
                Some(text.as_slice())
            );
            assert_eq!(segmented.whole(), text.as_slice());
        }

        let none = Backing::segments(vec![Arc::from(&[][..]), Arc::from(&[][..])]);
        assert_eq!(none.len(), 0);
        assert_eq!(none.window(0..10).ok().as_deref(), Some(&[][..]));
        assert_eq!(none.whole(), &[][..]);
        assert!(none
            .view(&Missed::new())
            .window(0, 4)
            .is_some_and(|w| w.bytes().is_empty()));
    }

    /// **Opening over two segments copies neither.** A document opened over
    /// an original and the update appended to it, and read whole — every
    /// object, every stream raw and decoded, every page's content — joins no
    /// byte of the two before a whole-file read and gathers only the reads
    /// that straddle the seam: the tail `startxref` is looked for in, and the
    /// search past the original's trailer for its `%%EOF`, each at most a
    /// window, together a sliver of the original. The document at its first
    /// revision is the original, shared. A whole-file read then joins them
    /// once, to the joined bytes, and a second joins nothing more.
    #[test]
    fn opening_over_two_segments_copies_neither() {
        use crate::write::{WriteMode, WriteOptions};

        let mut builder = crate::DocumentBuilder::new();
        builder.add_base_font(b"F0", b"Helvetica");
        for i in 0..300 {
            builder.add_page(200.0, 100.0, |page| {
                page.text(b"F0", 12.0, 10.0, 50.0, &format!("page {i}"));
            });
        }
        let original: Arc<[u8]> = builder.finish().into();
        crate::written_support::authored("three hundred pages", Arc::clone(&original));
        let base = Arc::new(crate::CosDocument::open(Arc::clone(&original)).expect("it opens"));
        let mut editor = crate::DocumentEditor::new(Arc::clone(&base));
        assert!(editor.rotate_page(7, 90));
        let update: Arc<[u8]> = editor
            .save_update(&WriteOptions {
                mode: WriteMode::Incremental,
                ..WriteOptions::default()
            })
            .into();
        let joined = [&original[..], &update[..]].concat();
        crate::written_support::authored("three hundred pages and an update", joined.clone());

        let doc = crate::CosDocument::open_appended(Arc::clone(&original), Arc::clone(&update))
            .expect("it opens over two segments");
        let Some(segments) = doc.buffer.segmented() else {
            panic!("a segmented backing");
        };
        for (num, _) in doc.xref().iter() {
            let r = crate::ObjRef::new(num, 0);
            let object = doc.get(r).expect("it loads");
            if object.as_stream().is_some() {
                let _ = doc.stream_raw(r);
                let _ = doc.stream_decoded(r);
            }
        }
        let pages = crate::pages::collect(&doc);
        assert_eq!(pages.len(), 300);
        for page in &pages {
            assert!(!crate::pages::content_bytes(&doc, page).is_empty());
        }
        assert_eq!(pages[7].rotation, 90, "the update is read");

        let first = doc.at_revision(1).expect("the original opens");
        let Some(parts) = first.buffer.parts() else {
            panic!("bytes in hand");
        };
        assert!(matches!(&parts[..], [part] if Arc::ptr_eq(part, &original)));

        let gathered = segments.copied.gathered.load(Ordering::Relaxed);
        assert_eq!(
            segments.copied.joined.load(Ordering::Relaxed),
            0,
            "nothing is joined before a whole-file read"
        );
        assert!(
            gathered <= crate::limits::STARTXREF_SCAN as u64 + crate::limits::XREF_SECTION_WINDOW,
            "only the reads across the seam are gathered: {gathered} bytes"
        );
        assert!(
            gathered * 8 < original.len() as u64,
            "a sliver of the original: {gathered} of {} bytes",
            original.len()
        );

        assert!(
            doc.bytes() == joined.as_slice(),
            "a whole-file read is the joined bytes"
        );
        assert_eq!(
            segments.copied.joined.load(Ordering::Relaxed),
            joined.len() as u64,
            "joined once"
        );
        let _ = doc.bytes();
        assert_eq!(
            segments.copied.joined.load(Ordering::Relaxed),
            joined.len() as u64,
            "and not again"
        );
        assert_eq!(doc.buffer.retained(), 2 * joined.len() as u64);
    }
}
