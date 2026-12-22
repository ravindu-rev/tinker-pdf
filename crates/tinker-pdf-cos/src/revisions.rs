//! A document's revisions, read out of its bytes.
//!
//! A file saved incrementally keeps everything it was: each save appends the
//! objects it changed, a cross-reference section placing them and a trailer,
//! and ends with `%%EOF` (7.5.6). So every revision is the file's own bytes
//! from its first to where that save ended, and the sections, each naming the
//! one before it by `/Prev`, say how many there are and where they end
//! ([`CosDocument::revisions`]).

use core::ops::Range;

use crate::doc::CosDocument;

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
    /// revision before it ends; `None` where the file has no such revision.
    ///
    /// They are what its save wrote, up to its `%%EOF` and the end of the line
    /// that is on (7.5.5), where [`Revision::byte_range`] ends at the marker.
    /// Whatever follows the newest revision's is no revision's: a reader passes
    /// it over, and so does this.
    ///
    /// [`Revision::byte_range`]: crate::Revision::byte_range
    #[must_use]
    pub fn revision_range(&self, number: u32) -> Option<Range<u64>> {
        let end = self.revision_end(number)?;
        let start = match number {
            1 => 0,
            _ => self.revision_end(number - 1)?,
        };
        Some(start..end)
    }

    /// Just past revision `number`: past its `%%EOF`, and the end-of-line
    /// marker where one ends that line.
    ///
    /// A file with none, updated, was given one by the update, which starts a
    /// line of its own (7.5.6). The bytes cannot say which of the two wrote it,
    /// and it is counted to the line it ends.
    pub(crate) fn revision_end(&self, number: u32) -> Option<u64> {
        let from_newest = self.revision_count().checked_sub(number)?;
        let revision = self.revisions().get(usize::try_from(from_newest).ok()?)?;
        let end = revision.byte_range.end;
        let after = self.bytes_at(end..end.saturating_add(2));
        let marker = match after.as_deref() {
            Some([b'\r', b'\n', ..]) => 2,
            Some([b'\r' | b'\n', ..]) => 1,
            _ => 0,
        };
        Some(end.saturating_add(marker))
    }
}
