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

use crate::doc::{CosDocument, OpenError};
use crate::limits;
use crate::repair::{find_from, rfind_from};
use crate::source::SourceMiss;

/// Why a revision could not be handed back.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum RevisionError {
    /// The file has no revision of that number: they are numbered from 1 to
    /// [`CosDocument::revision_count`].
    NoSuchRevision,
    /// A streamed document's source could not supply the bytes it takes: the
    /// range is named, to be fetched before the call is made again.
    SourceUnavailable(SourceMiss),
    /// The revision's bytes hold not one indirect object, so there is no
    /// document to open.
    NoObjects,
}

impl fmt::Display for RevisionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RevisionError::NoSuchRevision => f.write_str("the file has no such revision"),
            RevisionError::SourceUnavailable(miss) => write!(f, "{miss}"),
            RevisionError::NoObjects => f.write_str("the revision holds no indirect objects"),
        }
    }
}

impl std::error::Error for RevisionError {}

impl From<OpenError> for RevisionError {
    fn from(error: OpenError) -> RevisionError {
        match error {
            OpenError::NoObjects => RevisionError::NoObjects,
            OpenError::SourceUnavailable(miss) => RevisionError::SourceUnavailable(miss),
        }
    }
}

impl CosDocument {
    /// How many revisions the file holds: the one it was first written as, and
    /// one for every update appended to it (7.5.6).
    ///
    /// They are numbered from 1, the file as it was first written, up to this,
    /// the file as it is; [`CosDocument::revisions`] lists them the other way,
    /// from the newest. A chain of sections that cannot be followed ends the
    /// count where it breaks, and a document no section of which could be read
    /// is one revision, each with the warning that says so.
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
    /// # Errors
    /// [`RevisionError::NoSuchRevision`]; [`RevisionError::NoObjects`] where
    /// that is what [`CosDocument::open`] makes of the bytes; and
    /// [`RevisionError::SourceUnavailable`] on a streamed document.
    pub fn at_revision(&self, number: u32) -> Result<CosDocument, RevisionError> {
        let end = self.revision_end(number)?;
        let revision = CosDocument::open_backing(self.buffer.front(end), None)?;
        if revision.encrypt_params() == self.encrypt_params() {
            revision.inherit_security(self);
        }
        Ok(revision)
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
