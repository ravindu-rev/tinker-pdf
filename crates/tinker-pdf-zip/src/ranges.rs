//! Where an archive's bytes are, which may be somewhere else.
//!
//! What says what a ZIP holds is at its end, and where each entry is, so an archive that
//! is asked for by ranges gives a page of a book for the directory and that page's entries
//! ([`Archive::open_ranges`]). It is the archive that its bytes all together are: the same
//! entries, the same warnings and the same refusals, by the same functions over a window
//! of it. What only all of the bytes can answer is asked of all of them.
//!
//! [`Archive::open_ranges`]: crate::Archive::open_ranges

use std::borrow::Cow;
use std::fmt;
use std::ops::Range;
use std::sync::Arc;

use crate::local::{LOCAL_FIXED, LOCAL_SIG};
use crate::{le, Entry};

#[cfg(test)]
mod tests;

/// Where the bytes of an archive are read from, a range at a time.
///
/// A range that is not to be had now is answered with `None`, and what needed it reads as
/// though the archive ended there. Whoever has the ranges knows that one was asked for and
/// did not come, and asks for whatever it was again when it has.
pub trait Ranges: Send + Sync {
    /// How many bytes the archive has.
    fn len(&self) -> u64;

    /// Whether it has none.
    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Every byte of `range`, which is one inside the archive.
    fn read(&self, range: Range<u64>) -> Option<Arc<[u8]>>;
}

/// How much of the front of an archive is read when it is opened: the header of its first
/// entry, which some formats are told by ([`Archive::local_extra`]).
///
/// [`Archive::local_extra`]: crate::Archive::local_extra
const FRONT: u64 = 256;

/// The most that may lie between an entry and the next one, its name and its extra area
/// among it, for it to be read at once.
const SLACK: u64 = 4096;

/// The longest data descriptor (4.3.9): its signature, its checksum and two sizes of eight
/// bytes each.
const DESCRIPTOR: u64 = 24;

/// An archive's bytes.
#[derive(Clone)]
pub(crate) enum Bytes<'a> {
    /// All of them, lent to it or its own.
    Here(Cow<'a, [u8]>),
    /// What a source has of them.
    Apart(Apart),
}

/// An archive that is read by ranges.
#[derive(Clone)]
pub(crate) struct Apart {
    source: Arc<dyn Ranges>,
    /// Its first bytes.
    front: Arc<[u8]>,
    /// Where each entry begins, and the directory, from the first on.
    starts: Arc<[u64]>,
}

impl fmt::Debug for Bytes<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Bytes::Here(bytes) => f.debug_tuple("Here").field(bytes).finish(),
            Bytes::Apart(apart) => {
                let mut out = f.debug_struct("Apart");
                out.field("len", &apart.source.len())
                    .finish_non_exhaustive()
            }
        }
    }
}

impl<'a> Bytes<'a> {
    /// The bytes that `source` has, or `None` where it has not got the first of them now.
    pub(crate) fn apart(source: Arc<dyn Ranges>) -> Option<Bytes<'a>> {
        let front = source.read(0..source.len().min(FRONT))?;
        Some(Bytes::Apart(Apart {
            source,
            front,
            starts: Arc::from([]),
        }))
    }

    pub(crate) fn len(&self) -> u64 {
        match self {
            Bytes::Here(bytes) => bytes.len() as u64,
            Bytes::Apart(apart) => apart.source.len(),
        }
    }

    /// `range` of them, or `None` where the archive has not got all of it, or its source has
    /// not now.
    pub(crate) fn window(&self, range: Range<u64>) -> Option<Cow<'_, [u8]>> {
        if range.start > range.end || range.end > self.len() {
            return None;
        }
        match self {
            Bytes::Here(bytes) => {
                let start = usize::try_from(range.start).ok()?;
                let end = usize::try_from(range.end).ok()?;
                bytes.get(start..end).map(Cow::Borrowed)
            }
            Bytes::Apart(apart) => Some(Cow::Owned(apart.source.read(range)?.to_vec())),
        }
    }

    /// The first bytes, as many of them as are kept.
    pub(crate) fn front(&self) -> &[u8] {
        match self {
            Bytes::Here(bytes) => bytes,
            Bytes::Apart(apart) => &apart.front,
        }
    }

    /// Takes down where the entries of an archive that is read by ranges begin, and the
    /// directory after them, by which each is read to where the next thing is.
    pub(crate) fn listed(&mut self, entries: &[Entry], directory: u64) {
        if let Bytes::Apart(apart) = self {
            let mut starts: Vec<u64> = entries.iter().map(|entry| entry.header_offset).collect();
            starts.push(directory);
            starts.sort_unstable();
            apart.starts = Arc::from(starts);
        }
    }

    /// The bytes that an entry is read from, and where its header is in them.
    pub(crate) fn of_entry(&self, entry: &Entry) -> Result<(Span<'_, 'a>, usize), Short> {
        match self {
            Bytes::Here(bytes) => {
                let at = le::offset(entry.header_offset, bytes.len()).ok_or(Short::Lost)?;
                Ok((Span::Here(bytes), at))
            }
            Bytes::Apart(apart) => Ok((Span::Fetched(apart.of_entry(entry)?), 0)),
        }
    }

    /// The bytes that an entry begins with, and where its header is in them: all of an
    /// archive that is here, and of one that is not no more than its header and a little of
    /// its data.
    pub(crate) fn front_of(&self, entry: &Entry) -> Result<(Cow<'_, [u8]>, usize), Short> {
        match self {
            Bytes::Here(bytes) => {
                let at = le::offset(entry.header_offset, bytes.len()).ok_or(Short::Lost)?;
                Ok((Cow::Borrowed(&bytes[..]), at))
            }
            Bytes::Apart(apart) => {
                let start = entry.header_offset;
                let most = start.saturating_add(LOCAL_FIXED as u64 + SLACK);
                let end = apart.after(start).min(most);
                if start > end {
                    return Err(Short::Lost);
                }
                let bytes = apart.source.read(start..end).ok_or(Short::Missing)?;
                Ok((Cow::Owned(bytes.to_vec()), 0))
            }
        }
    }

    /// Has all of an archive that was read by ranges, and whether it is here now.
    pub(crate) fn gather(&mut self) -> bool {
        if let Bytes::Apart(apart) = self {
            let Some(all) = apart.source.read(0..apart.source.len()) else {
                return false;
            };
            *self = Bytes::Here(Cow::Owned(all.to_vec()));
        }
        true
    }
}

/// Why there are no bytes to read an entry from.
pub(crate) enum Short {
    /// The archive has not got the place that its header is to be at.
    Lost,
    /// They are not to be had now.
    Missing,
    /// It is not between where it begins and where the next one does, so that what it is
    /// can only be said by all of the archive.
    Irregular,
}

impl Apart {
    /// Where what is after a place in the archive begins: an entry, the directory, or, after
    /// the last of them, nothing.
    fn after(&self, start: u64) -> u64 {
        let len = self.source.len();
        let next = self.starts.partition_point(|at| *at <= start);
        self.starts.get(next).map_or(len, |next| (*next).min(len))
    }

    /// An entry's bytes, from its header to the end of its data and of the descriptor that
    /// may follow that.
    ///
    /// Where the next one begins is where an entry ends, so that one read has all of it;
    /// and where something else lies between the two, its header is read and then what that
    /// says is left. An entry that would go on into the next is not read by itself: so
    /// what is asked for of an archive is each part of it once, and all of it once at
    /// most, whatever its directory says.
    fn of_entry(&self, entry: &Entry) -> Result<Fetched, Short> {
        let (start, len) = (entry.header_offset, self.source.len());
        if start > len {
            return Err(Short::Lost);
        }
        let after = if entry.streamed { DESCRIPTOR } else { 0 };
        let next = self.after(start);
        let fixed = LOCAL_FIXED as u64;
        let least = start
            .saturating_add(fixed)
            .saturating_add(entry.compressed_size);
        let gap = next.checked_sub(least).ok_or(Short::Irregular)?;
        let first = match gap {
            0..=SLACK => next,
            _ => start + fixed + SLACK,
        };
        let first = first.saturating_add(after).min(len);
        let read = |range| self.source.read(range).ok_or(Short::Missing);
        let mut bytes = read(start..first)?.to_vec();
        let mut end = first;
        // What its header says of its name and its extra area, for the lengths that the
        // directory has of the two may be others (4.4.11). What is no header is none
        // however much there is of it.
        if bytes.starts_with(&LOCAL_SIG) {
            let length = |at| u64::from(le::u16le(&bytes, at).unwrap_or(0));
            let data = least + length(26) + length(28);
            if data > next {
                return Err(Short::Irregular);
            }
            end = data.saturating_add(after).min(len).max(first);
        }
        if end > first {
            bytes.extend_from_slice(&read(first..end)?);
        }
        Ok(Fetched {
            bytes,
            is_to_the_end: end >= len,
        })
    }
}

/// What one entry is read from.
pub(crate) enum Span<'s, 'a> {
    /// All of an archive.
    Here(&'s Cow<'a, [u8]>),
    /// What was read of one for the entry.
    Fetched(Fetched),
}

pub(crate) struct Fetched {
    bytes: Vec<u8>,
    /// Whether nothing of the archive is after it.
    is_to_the_end: bool,
}

impl<'a> Span<'_, 'a> {
    pub(crate) fn bytes(&self) -> &[u8] {
        match self {
            Span::Here(bytes) => bytes,
            Span::Fetched(fetched) => &fetched.bytes,
        }
    }

    /// Whether the archive goes on where this ends.
    pub(crate) fn is_cut(&self) -> bool {
        matches!(self, Span::Fetched(fetched) if !fetched.is_to_the_end)
    }

    /// `range` of it: lent where the archive was lent its bytes, and else the entry's own.
    pub(crate) fn part(self, range: Range<usize>) -> Option<Cow<'a, [u8]>> {
        match self {
            Span::Here(Cow::Borrowed(bytes)) => bytes.get(range).map(Cow::Borrowed),
            Span::Here(Cow::Owned(bytes)) => bytes.get(range).map(|part| Cow::Owned(part.to_vec())),
            Span::Fetched(Fetched { mut bytes, .. }) => {
                if range.start > range.end || range.end > bytes.len() {
                    return None;
                }
                bytes.truncate(range.end);
                bytes.drain(..range.start);
                Some(Cow::Owned(bytes))
            }
        }
    }
}
