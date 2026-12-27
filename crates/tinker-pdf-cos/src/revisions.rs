//! A document's revisions, read out of its bytes.
//!
//! A file saved incrementally keeps everything it was: each save appends the
//! objects it changed, a cross-reference section placing them and a trailer,
//! and ends with `%%EOF` (7.5.6). So every revision is the file's own bytes
//! from its first to where that save ended, and the sections, each naming the
//! one before it by `/Prev`, say how many there are and where they end
//! ([`CosDocument::revisions`]).

use core::fmt;
use core::ops::Range;
use std::sync::Arc;

use crate::compare::{present, ByNumber, Difference};
use crate::doc::{CosDocument, OpenError};
use crate::edit::DocumentEditor;
use crate::limits;
use crate::name::Name;
use crate::object::{ObjRef, Object};
use crate::repair::{find_from, rfind_from};
use crate::source::SourceMiss;
use crate::xref::XrefTable;

/// Why a revision could not be handed back.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, RevisionError};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let document = CosDocument::open(builder.finish())?;
/// // A file that nothing was appended to is one revision, and there was none before it.
/// assert_eq!(document.revision_count(), 1);
/// assert_eq!(document.revision_bytes(0), Err(RevisionError::NoSuchRevision));
/// assert_eq!(document.revision_bytes(1), Ok(document.bytes()));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum RevisionError {
    /// The file has no revision of that number: they are numbered from 1 to
    /// [`CosDocument::revision_count`].
    ///
    /// Remedy: ask for one from 1 to `Document::revision_count`.
    NoSuchRevision,
    /// A streamed document's source could not supply the bytes it takes: the
    /// range is named, to be fetched before the call is made again.
    SourceUnavailable(SourceMiss),
    /// The revision's bytes hold not one indirect object, so there is no
    /// document to open.
    ///
    /// Remedy: ask for a later revision: this one is no document by itself.
    NoObjects,
    /// The document is encrypted and no password has opened it, or a revision
    /// states another encryption than the document's, which its password did
    /// not open: what its strings and streams say cannot be compared.
    ///
    /// Remedy: authenticate the document with the owner's password. A revision
    /// that was encrypted in another way is opened by itself, from
    /// `Document::revision_bytes`.
    Locked,
}

impl fmt::Display for RevisionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RevisionError::NoSuchRevision => f.write_str("the file has no such revision"),
            RevisionError::SourceUnavailable(miss) => write!(f, "{miss}"),
            RevisionError::NoObjects => f.write_str("the revision holds no indirect objects"),
            RevisionError::Locked => {
                f.write_str("the revision is encrypted, and no password has opened it")
            }
        }
    }
}

impl std::error::Error for RevisionError {}

impl From<SourceMiss> for RevisionError {
    fn from(miss: SourceMiss) -> RevisionError {
        RevisionError::SourceUnavailable(miss)
    }
}

impl From<OpenError> for RevisionError {
    fn from(error: OpenError) -> RevisionError {
        match error {
            OpenError::NoObjects => RevisionError::NoObjects,
            OpenError::SourceUnavailable(miss) => RevisionError::SourceUnavailable(miss),
        }
    }
}

/// What two revisions of a file do not have alike, as
/// [`CosDocument::revision_changes`] finds it.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     CosDocument, DocumentBuilder, DocumentEditor, RevisionChanges, WriteMode, WriteOptions,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # editor.set_info(b"Title", "Report");
/// # let options = WriteOptions { mode: WriteMode::Incremental, ..WriteOptions::default() };
/// # let document = CosDocument::open(editor.save(&options))?;
/// // The document was given a title: an object, and the trailer's reference to it.
/// let changes: RevisionChanges = document.revision_changes(1, 2)?;
/// assert_eq!((changes.objects.len(), changes.trailer.len()), (1, 1));
/// assert!(!changes.is_unchanged());
/// assert!(document.revision_changes(2, 2)?.is_unchanged());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RevisionChanges {
    /// Every object that is not the same in both, by ascending number.
    pub objects: Vec<ObjectChange>,
    /// The cross-reference and object streams that either has and the other
    /// has not, or not there, by ascending number. They are how a save stored
    /// the objects (7.5.7, 7.5.8) and not what any of them says, so
    /// [`RevisionChanges::objects`] is without them.
    pub storage: Vec<ObjRef>,
    /// Where the two trailers part, by path from them, up to
    /// [`limits::MAX_OBJECT_DIFFERENCES`], but for what a save says there of
    /// itself: `/Size`, `/Prev`, `/XRefStm`, `/ID`, and how a cross-reference
    /// stream is stored.
    pub trailer: Vec<Difference>,
    /// Whether everything was compared and told of. Where
    /// [`limits::MAX_MOVED_COMPARED`] ended that first, a reference that moved
    /// is taken to name something else, so an object listed as changed may be
    /// the same, and where in it is told as the whole of it. None that changed
    /// is left out either way.
    pub exact: bool,
}

impl RevisionChanges {
    /// Whether the two revisions say the same: no object and nothing of the
    /// trailer changed, however the file stores them.
    #[must_use]
    pub fn is_unchanged(&self) -> bool {
        self.objects.is_empty() && self.trailer.is_empty()
    }
}

/// An object that is not the same in two revisions of a file.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     CosDocument, DocumentBuilder, DocumentEditor, ObjectChange, WriteMode, WriteOptions,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # for _ in 0..3 {
/// #     builder.add_page(200.0, 100.0, |_| {});
/// # }
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # editor.rotate_page(1, 90);
/// # let options = WriteOptions { mode: WriteMode::Incremental, ..WriteOptions::default() };
/// # let document = CosDocument::open(editor.save(&options))?;
/// // Which pages the last save changed, of a document that a page was turned in.
/// let objects: Vec<ObjectChange> = document.revision_changes(1, 2)?.objects;
/// let pages = tinker_pdf_cos::pages::collect(&document);
/// let is_changed = |page| objects.iter().any(|change| change.object == page);
/// let changed = pages.iter().filter(|page| is_changed(page.reference));
/// assert!(changed.map(|page| page.index).eq([1]));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObjectChange {
    /// The object, as the later of the two that has it numbers it.
    pub object: ObjRef,
    /// What became of it.
    pub kind: ObjectChangeKind,
}

/// What became of an object from one revision of a file to another.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     CosDocument, DocumentBuilder, DocumentEditor, ObjectChangeKind, WriteMode, WriteOptions,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # editor.append_content(0, b"0 0 100 50 re f");
/// # let options = WriteOptions { mode: WriteMode::Incremental, ..WriteOptions::default() };
/// # let document = CosDocument::open(editor.save(&options))?;
/// let changes = document.revision_changes(1, 2)?;
/// let count = |is: fn(&ObjectChangeKind) -> bool| {
///     changes.objects.iter().filter(|change| is(&change.kind)).count()
/// };
/// // Something was drawn on the page: more content, which the page lists beside its own.
/// assert!(count(|kind| *kind == ObjectChangeKind::Added) > 0);
/// assert_eq!(count(|kind| matches!(kind, ObjectChangeKind::Changed(_))), 1);
/// assert_eq!(count(|kind| *kind == ObjectChangeKind::Removed), 0);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ObjectChangeKind {
    /// It is in the second revision and not in the first.
    Added,
    /// It is in the first and not in the second, which freed it or has null
    /// there.
    Removed,
    /// It is in both and its value parts at these places, by their paths from
    /// it, up to [`limits::MAX_OBJECT_DIFFERENCES`]: the first revision on the
    /// left of each, the second on the right.
    Changed(Vec<Difference>),
}

/// What a trailer says of the save that wrote it, and not of the document: its
/// file's size, the sections before it and the file's identifiers (7.5.5,
/// 14.4), and as a cross-reference stream's dictionary its own storage
/// (7.5.8.2).
const OF_THE_SAVE: [Name; 10] = [
    Name::SIZE,
    Name::PREV,
    Name::XREF_STM,
    Name::ID,
    Name::TYPE,
    Name::W,
    Name::INDEX,
    Name::LENGTH,
    Name::FILTER,
    Name::DECODE_PARMS,
];

impl CosDocument {
    /// How many revisions the file holds: the one it was first written as, and
    /// one for every update appended to it (7.5.6).
    ///
    /// They are numbered from 1, the file as it was first written, up to this,
    /// the file as it is; [`CosDocument::revisions`] lists them the other way,
    /// from the newest. A chain of sections that cannot be followed ends the
    /// count where it breaks, and a document no section of which could be read
    /// is one revision, each with the warning that says so.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     CosDocument, DocumentBuilder, DocumentEditor, WriteMode, WriteOptions,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let original = builder.finish();
    /// let update = WriteOptions { mode: WriteMode::Incremental, ..WriteOptions::default() };
    /// let mut file = original.clone();
    /// for _ in 0..2 {
    ///     let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(file)?));
    ///     editor.rotate_page(0, 90);
    ///     file = editor.save(&update);
    /// }
    /// let document = CosDocument::open(file)?;
    /// assert_eq!(document.revision_count(), 3);
    /// // The first is the file as it was, and the second begins where that ends.
    /// assert_eq!(document.revision_bytes(1)?, original);
    /// assert_eq!(document.revision_range(2)?.start, original.len() as u64);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn revision_count(&self) -> u32 {
        u32::try_from(self.revisions().len()).unwrap_or(u32::MAX)
    }

    /// The bytes revision `number` added to the file, which start where the
    /// revision before it ends.
    ///
    /// They are what its save wrote, up to its `%%EOF` and the end of the line
    /// that is on (7.5.5), where [`Revision::byte_range`] ends at the marker.
    /// Whatever follows the newest revision's is no revision's: a reader passes
    /// it over, and so does this.
    ///
    /// [`Revision::byte_range`]: crate::Revision::byte_range
    ///
    /// # Errors
    /// [`RevisionError::NoSuchRevision`], and
    /// [`RevisionError::SourceUnavailable`] on a streamed document, of whose
    /// bytes it reads the ones the lines end in.
    pub fn revision_range(&self, number: u32) -> Result<Range<u64>, RevisionError> {
        let end = self.revision_end(number)?;
        let start = match number {
            1 => 0,
            _ => self.revision_end(number - 1)?,
        };
        Ok(start..end)
    }

    /// The file as revision `number` left it: its bytes from the first to the
    /// last that revision wrote ([`CosDocument::revision_range`]).
    ///
    /// The bytes are the document's own, so a streamed document is fetched
    /// whole for them and one opened in segments joined, as
    /// [`CosDocument::bytes`] does.
    ///
    /// # Errors
    /// [`RevisionError::NoSuchRevision`], and
    /// [`RevisionError::SourceUnavailable`] on a streamed document whose bytes
    /// cannot all be fetched.
    pub fn revision_bytes(&self, number: u32) -> Result<&[u8], RevisionError> {
        let end = self.revision_end(number)?;
        self.fetched_whole()
            .map_err(RevisionError::SourceUnavailable)?;
        let bytes = self.bytes();
        let front = usize::try_from(end).ok().and_then(|end| bytes.get(..end));
        Ok(front.unwrap_or(bytes))
    }

    /// The document as revision `number` left it: what
    /// [`CosDocument::open`] makes of [`CosDocument::revision_bytes`].
    ///
    /// It is a document of its own, over a copy of those bytes; over the
    /// segments themselves where this one was opened in segments; and over the
    /// source, read as it is needed, where this one is streamed. Where both
    /// state one encryption (7.6), which an update does not change, it is
    /// unlocked as far as this one is.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     pages, CosDocument, DocumentBuilder, DocumentEditor, WriteMode, WriteOptions,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// # editor.delete_page(1);
    /// # let update = WriteOptions { mode: WriteMode::Incremental, ..WriteOptions::default() };
    /// # let document = CosDocument::open(editor.save(&update))?;
    /// // The last save took a page out of the document.
    /// let before = document.at_revision(1)?;
    /// assert_eq!((pages::count(&before), pages::count(&document)), (2, 1));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    /// [`RevisionError::NoSuchRevision`]; [`RevisionError::NoObjects`] where
    /// that is what [`CosDocument::open`] makes of the bytes; and
    /// [`RevisionError::SourceUnavailable`] on a streamed document.
    pub fn at_revision(&self, number: u32) -> Result<CosDocument, RevisionError> {
        let end = self.revision_end(number)?;
        Ok(self.front(end)?)
    }

    /// The document the first `end` bytes of this one are, unlocked as far as this one is
    /// where both state one encryption.
    pub(crate) fn front(&self, end: u64) -> Result<CosDocument, OpenError> {
        let front = CosDocument::open_backing(self.buffer.front(end), None, self.limits().clone())?;
        if front.encrypt_params() == self.encrypt_params() {
            front.inherit_security(self);
        }
        Ok(front)
    }

    /// The document rolled back to revision `number`: an editor over what
    /// [`CosDocument::at_revision`] opens, with every later save undone.
    ///
    /// What those saves appended is left out, and that is the change the editor
    /// begins with. An incremental save with nothing edited writes
    /// [`CosDocument::revision_bytes`] and not a byte more, so a signature over
    /// the whole of that revision covers the whole of the file again; and what
    /// is edited is appended to them, as though no later save had been made.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     CosDocument, DocumentBuilder, DocumentEditor, WriteMode, WriteOptions,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let original = builder.finish();
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(original.clone())?));
    /// # editor.delete_page(1);
    /// # let update = WriteOptions { mode: WriteMode::Incremental, ..WriteOptions::default() };
    /// # let document = CosDocument::open(editor.save(&update))?;
    /// // The save that took a page out of the document is undone.
    /// let editor = document.roll_back(1)?;
    /// assert_eq!(editor.page_count(), 2);
    /// assert!(editor.is_dirty());
    /// assert_eq!(editor.save(&update), original);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    /// Those of [`CosDocument::at_revision`]. A streamed document is fetched
    /// whole, since the bytes are what a save writes.
    pub fn roll_back(&self, number: u32) -> Result<DocumentEditor, RevisionError> {
        let end = self.revision_end(number)?;
        self.hold_whole()?;
        let left_out = self.buffer.len().saturating_sub(end);
        let revision = Arc::new(self.at_revision(number)?);
        Ok(DocumentEditor::rolled_back(revision, left_out))
    }

    /// What changed from revision `from` to revision `to`, by value: every
    /// object one has and the other has not, and every one whose value is not
    /// the same in both.
    ///
    /// Values are compared as [`CosDocument::difference`] compares them, by
    /// what they mean, so an object a save wrote again as it was is not listed,
    /// however it is spelled, stored or compressed now. An object is its
    /// number: a value that refers to one number in both is the same, and what
    /// became of the object there is that object's own change. One that refers
    /// to another number than it did is the same where what it names is, all
    /// that leads to compared in turn.
    ///
    /// Either revision may be the earlier. Every object of both is read, and a
    /// stream's data where it is not the bytes it was, so a streamed document
    /// is fetched whole.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     CosDocument, DocumentBuilder, DocumentEditor, ObjectChangeKind, WriteMode,
    /// #     WriteOptions,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// # editor.rotate_page(0, 90);
    /// # let options = WriteOptions { mode: WriteMode::Incremental, ..WriteOptions::default() };
    /// # let document = CosDocument::open(editor.save(&options))?;
    /// // The page was turned, and that is all the last save did.
    /// let changes = document.revision_changes(1, 2)?;
    /// let [page] = &changes.objects[..] else { return Err("more than that".into()) };
    /// let ObjectChangeKind::Changed(places) = &page.kind else { return Err("a new one".into()) };
    /// assert_eq!(places.len(), 1);
    /// assert!(changes.trailer.is_empty() && changes.exact);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    /// [`RevisionError::NoSuchRevision`]; [`RevisionError::Locked`] on an
    /// encrypted document no password has opened; [`RevisionError::NoObjects`]
    /// where either is no document; and [`RevisionError::SourceUnavailable`]
    /// on a streamed document whose bytes cannot all be fetched.
    pub fn revision_changes(&self, from: u32, to: u32) -> Result<RevisionChanges, RevisionError> {
        let ends = [self.revision_end(from)?, self.revision_end(to)?];
        let mut changes = RevisionChanges {
            objects: Vec::new(),
            storage: Vec::new(),
            trailer: Vec::new(),
            exact: true,
        };
        if from == to {
            return Ok(changes);
        }
        // Read from bytes in hand, no object of either is null for a miss.
        self.hold_whole()?;
        let opened = |number, end| match end == self.buffer.len() && !self.is_streamed() {
            true => Ok(None),
            false => self.at_revision(number).map(Some),
        };
        let (older, newer) = (opened(from, ends[0])?, opened(to, ends[1])?);
        let older = older.as_ref().unwrap_or(self);
        let newer = newer.as_ref().unwrap_or(self);
        if [older, newer]
            .iter()
            .any(|doc| doc.is_encrypted() && !doc.encrypted())
        {
            return Err(RevisionError::Locked);
        }
        let most = self.limits().model.max_moved_compared;
        let fuel = most.saturating_add(self.buffer.len().saturating_mul(4));
        let mut compared = ByNumber::of(older, newer, fuel);
        let (were, are) = (older.xref(), newer.xref());
        for num in numbers(were, are) {
            let (was, is) = (older.ref_of(num), newer.ref_of(num));
            let (one, other) = (older.holds(was), newer.holds(is));
            let kind = match (&one, &other) {
                (Holds::Value(_), Holds::Value(_)) => {
                    let differences = compared.objects(was, is);
                    (!differences.is_empty()).then_some(ObjectChangeKind::Changed(differences))
                }
                (Holds::Value(one), _) => present(older, one).then_some(ObjectChangeKind::Removed),
                (_, Holds::Value(other)) => {
                    present(newer, other).then_some(ObjectChangeKind::Added)
                }
                _ => None,
            };
            let removed = matches!(kind, Some(ObjectChangeKind::Removed));
            changes.objects.extend(kind.map(|kind| ObjectChange {
                object: if removed { was } else { is },
                kind,
            }));
            let stores = matches!(other, Holds::Storage);
            if (stores || matches!(one, Holds::Storage)) && were.get(num) != are.get(num) {
                changes.storage.push(if stores { is } else { was });
            }
        }
        changes.trailer = compared.trailers(&OF_THE_SAVE);
        changes.exact = compared.exact();
        Ok(changes)
    }

    /// What object `r` is to a comparison of revisions.
    fn holds(&self, r: ObjRef) -> Holds {
        let object = self.get(r).unwrap_or_else(|_| Arc::new(Object::Null));
        let kind = object
            .as_stream()
            .and_then(|stream| stream.dict.get_name(Name::TYPE));
        let stores = [self.names.xref, self.names.obj_stm];
        match &*object {
            Object::Null => Holds::Nothing,
            _ if kind.is_some_and(|kind| stores.contains(&kind)) => Holds::Storage,
            _ => Holds::Value(object),
        }
    }

    /// Just past revision `number`: past its `%%EOF`, and the end-of-line
    /// marker where one ends that line.
    ///
    /// A file with none, updated, was given one by the update, which starts a
    /// line of its own (7.5.6). The bytes cannot say which of the two wrote it,
    /// and it is counted to the line it ends.
    fn revision_end(&self, number: u32) -> Result<u64, RevisionError> {
        let revision = self
            .revision_count()
            .checked_sub(number)
            .and_then(|from_newest| self.revisions().get(usize::try_from(from_newest).ok()?))
            .ok_or(RevisionError::NoSuchRevision)?;
        self.line_end(revision.byte_range.end)
            .map_err(RevisionError::SourceUnavailable)
    }

    /// Past the end-of-line marker at `marker`, just past a revision's
    /// `%%EOF`.
    fn line_end(&self, marker: u64) -> Result<u64, SourceMiss> {
        let marker = match self.first_page_end() {
            // Opened from its head: its one revision is known to be the whole
            // file, and where in the last of its bytes the marker is, is not.
            Some(_) => {
                let tail = marker.saturating_sub(limits::STARTXREF_SCAN_MAX as u64)..marker;
                let bytes = self.buffer.window(tail.clone())?;
                let word = rfind_from(&bytes, b"startxref", 0).unwrap_or(0);
                match find_from(&bytes, b"%%EOF", word) {
                    Some(at) => tail.start + (at + b"%%EOF".len()) as u64,
                    None => marker,
                }
            }
            None => marker,
        };
        let after = self.buffer.window(marker..marker.saturating_add(2))?;
        let line = match &*after {
            [b'\r', b'\n', ..] => 2,
            [b'\r' | b'\n', ..] => 1,
            _ => 0,
        };
        Ok(marker.saturating_add(line))
    }
}

/// What an object number holds in one revision.
enum Holds {
    /// Null: it is free, or no object is there.
    Nothing,
    /// A cross-reference or an object stream (7.5.7, 7.5.8).
    Storage,
    Value(Arc<Object>),
}

/// Every number either table has an entry for, ascending.
fn numbers<'t>(one: &'t XrefTable, other: &'t XrefTable) -> impl Iterator<Item = u32> + 't {
    let mut one = one.iter().map(|(num, _)| num).peekable();
    let mut other = other.iter().map(|(num, _)| num).peekable();
    std::iter::from_fn(move || {
        let next = match (one.peek(), other.peek()) {
            (Some(one), Some(other)) => *one.min(other),
            (Some(num), None) | (None, Some(num)) => *num,
            (None, None) => return None,
        };
        one.next_if_eq(&next);
        other.next_if_eq(&next);
        Some(next)
    })
}
